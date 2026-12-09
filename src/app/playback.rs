use super::*;

impl IptiviApp {
    pub(super) fn tune_channel_by_id(&mut self, channel_id: i64) {
        let Some(ch) = self.channels.iter().find(|c| c.id == channel_id).cloned() else {
            return;
        };
        if self.selected_channel_id != Some(channel_id)
            && let Some(old_id) = self.selected_channel_id
        {
            self.prev_channel_id = Some(old_id);
        }
        // The reserve chosen for one channel ends with it (a re-tune of the same channel keeps it).
        self.reserve_temp =
            crate::reserve::temp_after_tune(self.reserve_temp, self.selected_channel_id == Some(channel_id));
        self.save_resume_now();
        self.cancel_archive_search();
        self.selected_channel_id = Some(channel_id);
        self.paused = false;
        self.pause_started_ts = None;
        self.paused_at_wall = None;
        self.live_mark = None;
        self.is_playing_archive = false;
        self.archive_start_ts = None;
        self.archive_ctx = None;
        self.watch_started = Some(home_view::WatchSession::new(&ch.url, Self::now_ts()));
        self.inspected_epg = None;
        self.last_buffering = false;
        self.last_reconnecting = false;
        self.refresh_channel_epg();
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("last_channel_id", &channel_id.to_string());
        }
        self.reset_reserve_tracking();
        self.sync_reserve_profile();
        if let Some(mpv) = &self.mpv {
            mpv.play_debounced(ch.url.clone());
            self.probe_live_anchor(&ch);
        }
        // A panel that is up (also one held by a pause) goes on for the usual time.
        if self.show_osd_on_switch || self.osd_visible {
            self.trigger_auto_osd(OSD_MIN_SECS);
        }
        if !ch.tvg_logo.is_empty() {
            let cache = Arc::clone(&self.logo_cache);
            let logo_url = ch.tvg_logo.clone();
            std::thread::spawn(move || {
                let _ = cache.fetch_and_cache(&logo_url);
            });
        }
        // The name is already shown in the bar; a stale message must not linger either.
        self.status_msg.clear();
    }

    pub(super) fn step_channel(&mut self, delta: isize) {
        if self.cached_filtered.is_empty() {
            return;
        }
        let cur_idx = self
            .selected_channel_id
            .and_then(|id| self.cached_filtered.iter().position(|&idx| self.channels[idx].id == id))
            .unwrap_or(0);
        let len = self.cached_filtered.len() as isize;
        let next_idx = ((cur_idx as isize + delta).rem_euclid(len)) as usize;
        let next_id = self.channels[self.cached_filtered[next_idx]].id;
        self.tune_channel_by_id(next_id);
    }

    pub(super) fn toggle_pause(&mut self) {
        let Some(mpv) = self.mpv.clone() else {
            return;
        };
        let now = Self::now_ts();
        if !self.paused {
            // From now on the live edge runs away from the picture: the "to live" button needs this.
            self.mark_leaving_live();
            // Remember which moment of the broadcast was on screen: a long pause is continued from it.
            self.pause_started_ts = Some(now);
            self.paused_at_wall = Some(if self.is_playing_archive {
                self.archive_wall_pos().unwrap_or(now)
            } else {
                // The picture on screen is older than the clock by the live latency (and the reserve).
                self.live_picture_wall(now) - self.reserve_lag_secs()
            });
            self.paused = mpv.toggle_pause_timeshift();
            self.status_msg = "Пауза: можно перемотать назад".to_string();
            self.trigger_auto_osd(OSD_MIN_SECS); // held while the pause lasts
            return;
        }
        let elapsed = now - self.pause_started_ts.take().unwrap_or(now);
        let at_wall = self.paused_at_wall.take();
        let (_, _, buffered) = mpv.playback_progress();
        self.paused = mpv.toggle_pause_timeshift();
        self.status_msg = "Воспроизведение".to_string();
        self.trigger_auto_osd(OSD_MIN_SECS); // a pause is over: the panel fades after the usual time
        let (Some(ch), Some(at)) = (self.selected_channel(), at_wall) else {
            return;
        };
        let has_archive = ch.has_archive();
        if self.is_playing_archive {
            // The provider's playlist is a moving window: after a long pause open it again at the same moment.
            if elapsed >= 30 {
                let prog = self.programme_at(&ch, at);
                self.open_archive(&ch, &prog, at);
                self.show_hint("Продолжаем с того места, где вы остановились");
            }
        } else if elapsed >= 15 && (buffered as i64) < elapsed - 2 {
            if has_archive {
                // The live buffer cannot hold such a pause, the archive can.
                // Opened directly: `seek_to_wall` would call this moment "live" (the picture stood still).
                let prog = self.programme_at(&ch, at);
                self.open_archive(&ch, &prog, at);
                self.show_hint("Продолжаем с места паузы, из архива");
            } else {
                self.show_hint(&format!(
                    "Пауза была долгой: сохранилось только {}\u{a0}с, потом включится прямой эфир (архива у канала нет)",
                    buffered as i64
                ));
            }
        }
    }

    /// The rewind buttons promise exact seconds only when the move is made inside the player's own
    /// buffer; a recording (and an archive start) is cut into pieces of about ten seconds.
    pub(super) fn seek_exact(&self) -> bool {
        !self.is_playing_archive && !self.selected_channel_ref().is_some_and(|c| c.has_archive())
    }

    /// A press on a dim rewind button (or the arrow key) says why nothing happens.
    pub(super) fn refuse_seek(&mut self, back: bool) {
        if !back {
            self.show_hint("Вперёд перемотать нельзя");
        } else if self.selected_channel_ref().is_some_and(|c| c.has_archive()) {
            self.show_hint("Дальше назад перемотать нельзя");
        } else {
            self.show_hint("Дальше назад перемотать нельзя: у этого канала нет архива");
        }
    }

    /// How many seconds "back"/"forward" can really move now (None = not possible).
    pub(super) fn current_seek_amounts(&self) -> (Option<i64>, Option<i64>) {
        let Some(ch) = self.selected_channel_ref() else {
            return (None, None);
        };
        let now = Self::now_ts();
        let wall = self.archive_wall_pos();
        let range = self.mpv.as_ref().and_then(|m| {
            let pos = m.playback_progress().0;
            m.seekable_range()
                .map(|(s, e)| ((pos - s).max(0.0), (e - pos).max(0.0)))
        });
        let state = SeekState {
            archive: self.is_playing_archive,
            paused: self.paused,
            has_archive: ch.has_archive(),
            behind_live: wall.map(|w| self.live_picture_wall(now) - w),
            behind_buffer: if self.is_playing_archive {
                None
            } else {
                self.behind_live_secs()
            },
            retention_left: match (wall, ch.catchup_days) {
                (Some(w), d) if d > 0 => Some(w - (now - i64::from(d) * 86_400)),
                _ => None,
            },
            buffer_back: range.map(|r| r.0),
            buffer_forward: range.map(|r| r.1),
        };
        seek_amounts(&state, 15)
    }

    /// The viewer leaves the live edge now (a pause, a rewind in the buffer): remember where the picture is.
    pub(super) fn mark_leaving_live(&mut self) {
        if self.is_playing_archive || self.live_mark.is_some() {
            return;
        }
        if let Some(m) = &self.mpv {
            self.live_mark = Some((m.playback_progress().0, std::time::Instant::now()));
        }
    }

    /// Seconds the live edge is ahead of the picture, from the mark (0 when the viewer is at the edge).
    fn live_mark_lag(&self) -> f64 {
        match (&self.live_mark, &self.mpv) {
            (Some((pos0, t0)), Some(m)) => {
                seek::lag_from_mark(*pos0, t0.elapsed().as_secs_f64(), m.playback_progress().0).max(0.0)
            }
            _ => 0.0,
        }
    }

    /// One answer to "is the viewer behind the live edge, and by how much": a recording, the reserve,
    /// a pause or a rewind in the buffer. `None` = live.
    pub(super) fn behind_live_secs(&self) -> Option<i64> {
        if self.behind_dev_secs.is_some() {
            return self.behind_dev_secs;
        }
        let now = Self::now_ts();
        seek::behind_live(&seek::LagInputs {
            archive: self.is_playing_archive,
            archive_lag: self
                .archive_wall_pos()
                .map(|w| (self.live_picture_wall(now) - w).max(0)),
            reserve_lag: self.reserve_lag_secs(),
            mark_lag: self.live_mark_lag(),
        })
    }

    /// Every tick: forget the mark once the picture has caught up with the edge (so a later rewind is
    /// measured from a fresh mark); true when the live button changed its look.
    pub(super) fn refresh_live_mark(&mut self) -> bool {
        if let (Some((pos0, t0)), Some(m)) = (&self.live_mark, &self.mpv)
            && seek::lag_from_mark(*pos0, t0.elapsed().as_secs_f64(), m.playback_progress().0) <= 0.5
            && !self.paused
        {
            self.live_mark = None;
        }
        let now = seek::live_button(self.selected_channel_id.is_some(), self.behind_live_secs());
        let changed = now != self.live_button_seen;
        self.live_button_seen = now;
        changed
    }

    /// "К эфиру": back to the live picture in one step (key E / End, the button in the bar).
    pub(super) fn go_live(&mut self) {
        let Some(id) = self.selected_channel_id else {
            return;
        };
        if self.behind_live_secs().is_none() {
            self.show_hint("Вы уже смотрите прямой эфир");
            return;
        }
        let reserve = self.reserve_active();
        self.tune_channel_by_id(id);
        if reserve {
            self.show_hint("Запас начнёт копиться заново");
        }
    }
}
