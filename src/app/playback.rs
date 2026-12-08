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
        if self.show_osd_on_switch {
            self.trigger_auto_osd(5);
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
            return;
        }
        let elapsed = now - self.pause_started_ts.take().unwrap_or(now);
        let at_wall = self.paused_at_wall.take();
        let (_, _, buffered) = mpv.playback_progress();
        self.paused = mpv.toggle_pause_timeshift();
        self.status_msg = "Воспроизведение".to_string();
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
                    "Пауза была долгой: сохранилось только {} с, потом включится прямой эфир (архива у канала нет)",
                    buffered as i64
                ));
            }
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
            retention_left: match (wall, ch.catchup_days) {
                (Some(w), d) if d > 0 => Some(w - (now - i64::from(d) * 86_400)),
                _ => None,
            },
            buffer_back: range.map(|r| r.0),
            buffer_forward: range.map(|r| r.1),
        };
        seek_amounts(&state, 15)
    }
}
