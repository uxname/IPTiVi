//! Playing recordings ("archive") and every kind of rewind.
//!
//! What was measured on a real provider, and why the code looks like this:
//! - the same archive may work through only one of several address forms; a wrong form silently
//!   returns the LIVE stream, so addresses are probed and the one that really starts at the wanted
//!   moment is used (`catchup::choose_candidate`);
//! - an archive stream is a sliding window of a few segments: the player can only seek inside that
//!   window and clamps to its edge ("jumps to the beginning of the last loaded block"). Therefore
//!   every rewind and every click on the bar is "open the stream at wall-clock time T".

use super::*;
use crate::catchup::{candidate_urls, choose_candidate, live_start_ts, playlist_segment_times, playlist_start_ts};
use std::io::Read;
use std::sync::atomic::Ordering as AtomicOrdering;

/// A background search for a working archive address finished.
pub(super) struct ArchiveReady {
    ch_url: String,
    prog: EpgProgram,
    start_ts: i64,
    /// Time of the first segment of the chosen address (the stream's position 0), when known.
    first_ts: Option<i64>,
    result: Result<String, String>,
}

/// Where a relative rewind starts from. A rewind that is still being opened counts (so quick
/// presses add up: back, forward, back...), otherwise the moment on screen, otherwise "now".
pub(super) fn seek_base(pending: Option<(i64, i64)>, now: i64, on_screen: Option<i64>) -> i64 {
    match pending {
        Some((target, asked)) if now - asked <= 15 => target,
        _ => on_screen.unwrap_or(now),
    }
}

/// When there is no guide the archive still works: time is cut into 30-minute slots.
pub(super) fn synthetic_programme(raw_ts: i64, tvg_id: &str) -> EpgProgram {
    let start = raw_ts.div_euclid(1800) * 1800;
    EpgProgram {
        id: 0,
        channel_tvg_id: tvg_id.to_string(),
        title: "Эфир".to_string(),
        description: String::new(),
        category: String::new(),
        start_ts: start,
        end_ts: start + 1800,
    }
}

/// Fetches the media playlist at `url` (following one level of variants).
fn fetch_media_playlist(agent: &ureq::Agent, url: &str) -> Option<String> {
    let fetch = |u: &str| -> Option<String> {
        let resp = agent.get(u).call().ok()?;
        let mut text = String::new();
        resp.into_body()
            .into_reader()
            .take(256 * 1024)
            .read_to_string(&mut text)
            .ok()?;
        Some(text)
    };
    let mut text = fetch(url)?;
    if text.contains("#EXT-X-STREAM-INF") {
        let variant = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))?
            .to_string();
        let full = if variant.starts_with("http") {
            variant
        } else if variant.starts_with('/') {
            let origin_end = url
                .find("://")
                .map(|i| i + 3)
                .and_then(|i| url[i..].find('/').map(|j| i + j))?;
            format!("{}{}", &url[..origin_end], variant)
        } else {
            format!("{}/{}", url.split('?').next()?.rsplit_once('/')?.0, variant)
        };
        text = fetch(&full)?;
    }
    Some(text)
}

/// Time of the first segment of a playlist.
fn probe_start(agent: &ureq::Agent, url: &str) -> Option<i64> {
    playlist_start_ts(&fetch_media_playlist(agent, url)?)
}

impl IptiviApp {
    /// Wall-clock moment on screen while a recording plays.
    pub(super) fn archive_wall_pos(&self) -> Option<i64> {
        let pos = self.mpv.as_ref().map(|m| m.playback_progress().0)?;
        self.archive_start_ts.map(|st| st + pos as i64)
    }

    pub(super) fn note_archive(&mut self, ch: &Channel, prog: &EpgProgram, start_ts: i64) {
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        self.archive_start_ts = Some(start_ts);
        self.archive_end_ts = prog.end_ts + shift;
        self.archive_ctx = Some((ch.url.clone(), prog.clone()));
    }

    /// The programme on air at `wall` (from the guide, or a 30-minute slot when there is none).
    pub(super) fn programme_at(&self, ch: &Channel, wall: i64) -> EpgProgram {
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let raw = wall - shift;
        self.db
            .lock()
            .ok()
            .and_then(|g| g.get_epg_for_channel(&ch.tvg_id, raw - 1, raw + 1).ok())
            .and_then(|v| v.into_iter().find(|p| p.start_ts <= raw && p.end_ts > raw))
            .unwrap_or_else(|| synthetic_programme(raw, &ch.tvg_id))
    }

    /// Opens the recording of `prog` starting `offset_s` into it. Returns false when the channel has no archive.
    pub(super) fn start_archive_at(&mut self, ch: &Channel, prog: &EpgProgram, offset_s: i64) -> bool {
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let want = prog.start_ts + shift + offset_s.max(0);
        self.open_archive(ch, prog, want)
    }

    /// Same, for places that only know the channel id.
    pub(super) fn start_archive_by_id(&mut self, ch_id: i64, prog: &EpgProgram, offset_s: i64) {
        let Some(ch) = self.channels.iter().find(|c| c.id == ch_id).cloned() else {
            return;
        };
        if self.selected_channel_id != Some(ch_id)
            && let Some(old) = self.selected_channel_id
        {
            self.prev_channel_id = Some(old);
        }
        self.selected_channel_id = Some(ch_id);
        self.start_archive_at(&ch, prog, offset_s);
    }

    /// Go to wall-clock time `wall` on this channel: the live stream when it is "now", else the archive.
    pub(super) fn seek_to_wall(&mut self, ch: &Channel, wall: i64) {
        let now = Self::now_ts();
        // "Live" is what the live picture shows: it is behind the clock by the live latency.
        if wall >= self.live_picture_wall(now) - 8 {
            self.tune_channel_by_id(ch.id);
            self.show_hint("Вы в прямом эфире");
            self.flash_time(3);
            return;
        }
        if ch.catchup_days > 0 && wall < now - (ch.catchup_days as i64) * 86_400 {
            self.show_hint(&format!("Запись хранится {} дн.: дальше назад нельзя", ch.catchup_days));
            return;
        }
        let prog = self.programme_at(ch, wall);
        self.open_archive(ch, &prog, wall);
    }

    /// Forget a running search for an archive address (channel or catalog changed): its answer must not start.
    pub(super) fn cancel_archive_search(&mut self) {
        self.archive_gen.fetch_add(1, AtomicOrdering::SeqCst);
        self.archive_pending = false;
        self.archive_target = None;
        if let Ok(mut g) = self.archive_ready.lock() {
            *g = None;
        }
    }

    /// Starts the background search for a working address and, when found, playback (see `poll_archive_ready`).
    pub(super) fn open_archive(&mut self, ch: &Channel, prog: &EpgProgram, want: i64) -> bool {
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let now = Self::now_ts();
        // A window that starts exactly at the wanted moment and lasts until the end of the
        // programme (at least half an hour): no clamping, even in the last seconds of a programme.
        let left = (prog.end_ts + shift - want).max(1800);
        let window = EpgProgram {
            start_ts: want - shift,
            end_ts: want - shift + left,
            ..prog.clone()
        };
        let candidates = candidate_urls(ch, &window, 0, now);
        if candidates.is_empty() {
            self.show_hint("У этого канала нет архива: назад перемотать нельзя");
            return false;
        }
        let start_ts = want;
        self.selected_channel_id = Some(ch.id);
        self.archive_pending = true;
        self.archive_target = Some((want, now));
        let clock = DateTime::from_timestamp(want, 0)
            .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
            .unwrap_or_default();
        self.show_hint(&format!("Перематываем на {clock}…"));
        self.flash_time(5);
        let generation = self.archive_gen.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        let (gen_now, slot) = (Arc::clone(&self.archive_gen), Arc::clone(&self.archive_ready));
        let (ch_url, prog) = (ch.url.clone(), prog.clone());
        std::thread::spawn(move || {
            // Quick repeated presses: only the last request is worth asking the provider about.
            std::thread::sleep(Duration::from_millis(250));
            if gen_now.load(AtomicOrdering::SeqCst) != generation {
                return;
            }
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .tls_config(crate::net::tls())
                .timeout_connect(Some(Duration::from_secs(6)))
                .timeout_recv_response(Some(Duration::from_secs(8)))
                .timeout_per_read(Some(Duration::from_secs(8)))
                // Whole-request limit: a server that drips a byte every few seconds must not keep a
                // thread and a socket open for ever.
                .timeout_global(Some(Duration::from_secs(15)))
                .max_redirects(3)
                .build()
                .into();
            let probed: Vec<(String, Option<i64>)> = candidates
                .into_iter()
                .map(|u| {
                    let ts = probe_start(&agent, &u);
                    (u, ts)
                })
                .collect();
            let chosen = choose_candidate(&probed, start_ts);
            let first_ts = chosen.and_then(|i| probed[i].1);
            let result = match chosen {
                Some(i) => Ok(probed[i].0.clone()),
                None if !super::habits::reachable(&ch_url) => {
                    Err("Нет интернета: проверьте подключение к сети".to_string())
                }
                None => Err("Провайдер не отдаёт запись на это время".to_string()),
            };
            // A newer request replaces this one (compared under the lock, so a cancel cannot slip in between).
            if let Ok(mut g) = slot.lock()
                && gen_now.load(AtomicOrdering::SeqCst) == generation
            {
                *g = Some(ArchiveReady {
                    ch_url,
                    prog,
                    start_ts,
                    first_ts,
                    result,
                });
            }
        });
        true
    }

    /// Called from the tick: starts playback when the search found an address.
    pub(super) fn poll_archive_ready(&mut self) -> bool {
        let Some(ready) = self.archive_ready.lock().ok().and_then(|mut g| g.take()) else {
            return false;
        };
        self.archive_pending = false;
        self.archive_target = None;
        match ready.result {
            Ok(url) => {
                // The answer of a search for a channel that is no longer open must not start.
                let Some(ch) = self
                    .channels
                    .iter()
                    .find(|c| c.url == ready.ch_url && Some(c.id) == self.selected_channel_id)
                    .cloned()
                else {
                    return true;
                };
                self.save_resume_now();
                if let Some(m) = &self.mpv {
                    m.play_archive(&url);
                }
                self.is_playing_archive = true;
                self.paused = false;
                self.pause_started_ts = None;
                self.paused_at_wall = None;
                self.hint = None;
                self.seek_check = None;
                self.last_buffering = false;
                // Position 0 of the stream is the first segment, which the server may start a few
                // seconds after the moment asked for; the clock must follow the real start.
                let stream_start = ready.first_ts.unwrap_or(ready.start_ts);
                self.note_archive(&ch, &ready.prog, stream_start);
                self.last_archive_wall = stream_start;
                if self.watch_started.is_none() {
                    self.watch_started = Some(home_view::WatchSession::new(&ch.url, Self::now_ts()));
                }
                self.status_msg = format!("Архив: {} ({})", ready.prog.title, Self::format_hhmm(ready.start_ts));
                self.flash_time(3);
                self.trigger_auto_osd(4);
            }
            Err(msg) => self.show_hint(&msg),
        }
        true
    }

    /// Rewind by `secs`. Recording or live with an archive: open the stream at that moment.
    /// Live without an archive: only what is still in the player's buffer can be reached.
    pub(super) fn seek_back(&mut self, secs: i64) {
        let Some(ch) = self.selected_channel() else {
            return;
        };
        let now = Self::now_ts();
        if self.is_playing_archive {
            let on_screen = self.archive_wall_pos().or(Some(self.last_archive_wall));
            let base = seek_base(self.archive_target, now, on_screen);
            self.seek_to_wall(&ch, base - secs);
        } else if ch.has_archive() {
            // Rewind from the picture on screen (paused: from the moment of the pause), not from
            // the clock: live is ~a minute behind it, so counting from the clock would jump FORWARD.
            // With the reserve the picture is as far behind the live edge as the reserve is deep, and the
            // recording on disk reaches back that far: rewind inside it first, ask the archive only beyond.
            let in_reserve_range = self.reserve_active()
                && self
                    .mpv
                    .as_ref()
                    .and_then(|m| m.seekable_range())
                    .is_some_and(|(start, _)| {
                        self.mpv
                            .as_ref()
                            .is_some_and(|m| m.playback_progress().0 - start > secs as f64 + 1.0)
                    });
            if in_reserve_range {
                self.seek_in_buffer(-(secs as f64), true);
                return;
            }
            let on_screen = if self.paused {
                self.paused_at_wall
            } else {
                Some(self.live_picture_wall(now) - self.reserve_lag_secs())
            };
            let base = seek_base(self.archive_target, now, on_screen);
            self.seek_to_wall(&ch, base - secs);
        } else {
            self.seek_in_buffer(-(secs as f64), true);
        }
    }

    /// Forward by `secs`: only inside a recording (up to "now") or the pause buffer.
    pub(super) fn seek_forward(&mut self, secs: i64) {
        let Some(ch) = self.selected_channel() else {
            return;
        };
        if self.is_playing_archive {
            let on_screen = self.archive_wall_pos().or(Some(self.last_archive_wall));
            let base = seek_base(self.archive_target, Self::now_ts(), on_screen);
            self.seek_to_wall(&ch, base + secs);
        } else if self.paused || self.behind_live_secs().is_some() {
            self.seek_in_buffer(secs as f64, false);
        } else {
            self.show_hint("Это прямой эфир: вперёд перематывать нельзя");
        }
    }

    /// Plain seek inside the player's own buffer. When it lands short of the target the viewer is told why.
    fn seek_in_buffer(&mut self, delta: f64, check_landing: bool) {
        let Some(m) = &self.mpv else {
            return;
        };
        let before = m.playback_progress().0;
        // The first step away from the live edge: from now on the "to live" button knows the picture is behind.
        if delta < 0.0 {
            self.mark_leaving_live();
        }
        let Some(m) = &self.mpv else {
            return;
        };
        m.seek_relative(delta as i64);
        self.note_seek();
        if check_landing {
            self.seek_check = Some((before, -delta, std::time::Instant::now()));
        }
        self.flash_time(3);
        self.trigger_auto_osd(4);
    }

    /// "From the beginning of this programme": the one rewind almost everybody wants.
    pub(super) fn restart_programme(&mut self) {
        let Some(ch) = self.selected_channel() else {
            return;
        };
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let prog = if self.is_playing_archive {
            self.archive_ctx.as_ref().map(|(_, p)| p.clone())
        } else {
            self.current_and_next(&ch).0.cloned()
        };
        match prog {
            Some(p) => self.seek_to_wall(&ch, p.start_ts + shift),
            None => {
                // No guide: go back to the start of the current half hour.
                let now = Self::now_ts();
                let slot = synthetic_programme(now - shift, &ch.tvg_id);
                self.seek_to_wall(&ch, slot.start_ts + shift);
            }
        }
    }

    /// Called from the 0.5 s tick: follows the recording across programmes, checks short rewinds, reconnects.
    /// Show the big clock over the video for `secs` seconds.
    pub(super) fn flash_time(&mut self, secs: i64) {
        self.big_time_until = Self::now_ts() + secs;
    }

    /// Keeps the big clock in step with what is being watched, and removes it when time is up.
    fn update_big_time(&mut self) {
        let now = Self::now_ts();
        let Some(m) = self.mpv.clone() else {
            return;
        };
        if now >= self.big_time_until {
            if self.big_time_shown {
                m.hide_big_time();
                self.big_time_shown = false;
            }
            return;
        }
        let wall = if self.archive_pending {
            self.archive_target.map(|t| t.0)
        } else if self.is_playing_archive {
            self.archive_wall_pos()
        } else if self.paused {
            self.paused_at_wall.or(Some(self.live_picture_wall(now)))
        } else {
            Some(self.live_picture_wall(now))
        };
        let Some(w) = wall else {
            return;
        };
        let clock = DateTime::from_timestamp(w, 0)
            .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
            .unwrap_or_default();
        let sub = if self.is_playing_archive || self.archive_pending {
            crate::home::lag_sentence((self.live_picture_wall(now) - w).max(0))
        } else {
            "Прямой эфир".to_string()
        };
        m.show_big_time(&clock, &sub);
        self.big_time_shown = true;
    }

    /// Wall-clock moment of the picture on screen. Live HLS plays ~35-60 s behind the clock, so a
    /// rewind counted from the clock would jump FORWARD of the picture. With the anchor (the
    /// time of the segment where playback started) this is exact; otherwise a typical latency.
    pub(super) fn live_picture_wall(&self, now: i64) -> i64 {
        if !self.is_playing_archive
            && let (Some(anchor), Some(m)) = (self.live_anchor, &self.mpv)
        {
            let wall = anchor + m.playback_progress().0 as i64;
            if wall <= now && now - wall <= 6 * 3600 {
                return wall;
            }
        }
        now - self.live_latency
    }

    /// Finds out (in the background) where in time the live stream started playing.
    pub(super) fn probe_live_anchor(&mut self, ch: &Channel) {
        self.live_anchor = None;
        let generation = self.live_gen.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        if let Ok(mut g) = self.live_anchor_slot.lock() {
            *g = None;
        }
        // Only playlists: a raw stream address would be opened a second time (some providers
        // allow one connection per account).
        if !ch.url.to_ascii_lowercase().contains(".m3u8") {
            return;
        }
        let (gen_now, slot) = (Arc::clone(&self.live_gen), Arc::clone(&self.live_anchor_slot));
        let (url, ch_url) = (ch.url.clone(), ch.url.clone());
        std::thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .tls_config(crate::net::tls())
                .timeout_connect(Some(Duration::from_secs(6)))
                .timeout_recv_response(Some(Duration::from_secs(8)))
                .timeout_per_read(Some(Duration::from_secs(8)))
                // Whole-request limit: a server that drips a byte every few seconds must not keep a
                // thread and a socket open for ever.
                .timeout_global(Some(Duration::from_secs(15)))
                .max_redirects(3)
                .build()
                .into();
            let anchor = fetch_media_playlist(&agent, &url).and_then(|t| live_start_ts(&playlist_segment_times(&t)));
            if let (Some(a), Ok(mut g)) = (anchor, slot.lock())
                && gen_now.load(AtomicOrdering::SeqCst) == generation
            {
                *g = Some((ch_url, a));
            }
        });
    }

    fn poll_live_anchor(&mut self) {
        let Some((url, anchor)) = self.live_anchor_slot.lock().ok().and_then(|mut g| g.take()) else {
            return;
        };
        if !self.is_playing_archive && self.selected_channel().is_some_and(|c| c.url == url) {
            self.live_anchor = Some(anchor);
        }
    }

    pub(super) fn track_archive(&mut self) {
        self.poll_live_anchor();
        self.update_big_time();
        // A rewind in the buffer that stopped short.
        if let Some((before, asked, at)) = self.seek_check
            && at.elapsed() >= Duration::from_millis(900)
        {
            self.seek_check = None;
            let after = self.mpv.as_ref().map(|m| m.playback_progress().0).unwrap_or(before);
            let moved = before + at.elapsed().as_secs_f64() - after;
            if moved < asked - 3.0 {
                self.show_hint(&format!(
                    "Назад получилось только на {} с: у этого канала нет архива, он хранит лишь последние секунды",
                    moved.max(0.0) as i64
                ));
            }
        }
        if !self.is_playing_archive || self.archive_pending {
            return;
        }
        let now = Self::now_ts();
        let Some(ch) = self.selected_channel() else {
            return;
        };
        if let Some(w) = self.archive_wall_pos() {
            self.last_archive_wall = w;
            // The stream just keeps going past the end of a programme: show the next programme's data.
            if w >= self.archive_end_ts && w < now - 8 {
                let next = self.programme_at(&ch, w);
                if let Some(st) = self.archive_start_ts {
                    self.note_archive(&ch, &next, st);
                }
            }
        }
        // Lost stream: open it again at the last known moment.
        let idle = self.mpv.as_ref().map(|m| m.is_idle()).unwrap_or(false);
        if idle && !self.paused && now - self.archive_retry_ts >= 6 {
            self.archive_retry_ts = now;
            let at = self.last_archive_wall;
            self.show_hint("Нет связи, пробуем снова…");
            self.seek_to_wall(&ch, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::synthetic_programme;

    #[test]
    fn slots_are_half_hours_and_contain_the_moment() {
        let t = 1_796_649_647;
        let p = synthetic_programme(t, "x");
        assert_eq!(p.end_ts - p.start_ts, 1800);
        assert!(p.start_ts <= t && t < p.end_ts);
        assert_eq!(p.start_ts % 1800, 0);
        // a moment before the epoch still lands in a valid slot
        let q = synthetic_programme(-5, "x");
        assert!(q.start_ts <= -5 && -5 < q.end_ts);
    }

    #[test]
    fn quick_presses_add_up_from_the_pending_target() {
        use super::seek_base;
        let now = 1_000_000;
        // back 15 s was asked a moment ago (target 985_000 - 15): forward 15 s must start from THAT
        let pending = Some((now - 15_000, now - 2));
        assert_eq!(seek_base(pending, now, Some(now - 14_000)), now - 15_000);
        // an old request that never finished is ignored
        assert_eq!(
            seek_base(Some((now - 15_000, now - 60)), now, Some(now - 14_000)),
            now - 14_000
        );
        // nothing pending: the moment on screen, else "now"
        assert_eq!(seek_base(None, now, Some(now - 500)), now - 500);
        assert_eq!(seek_base(None, now, None), now);
    }
}
