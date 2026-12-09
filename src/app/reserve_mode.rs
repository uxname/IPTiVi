//! Reserve viewing in the app: the choice (saved, or for this channel only), the first fill, the offer to turn
//! it on when the picture keeps freezing, and the words about it. The rules are in `crate::reserve`.

use super::bar_timeline::TOP_ROWS_H;
use super::*;
use crate::player::Profile;
use crate::reserve::{self, Trend};
use crate::theme;

impl IptiviApp {
    fn reserve_now_s(&self) -> f64 {
        self.reserve_epoch.elapsed().as_secs_f64()
    }

    /// Minutes in force now: the choice for this channel, else the saved one.
    pub(super) fn reserve_effective_minutes(&self) -> u32 {
        reserve::effective_minutes(self.reserve_minutes, self.reserve_temp)
    }

    /// What the disk really allows for `minutes` (cut to the free space).
    pub(super) fn reserve_depth(&self, minutes: u32) -> reserve::Depth {
        let mb = self.mpv.as_ref().map_or(256, |m| m.timeshift_max_mb());
        reserve::depth(minutes, crate::player::disk_cap_bytes(mb), reserve::ASSUMED_KBIT)
    }

    /// Seconds stored ahead of the picture (a made-up number in the developer view).
    fn reserve_secs_now(&self) -> f64 {
        match self.reserve_dev_secs {
            Some(s) => s as f64,
            None => self.mpv.as_ref().map_or(0.0, |m| m.reserve_secs()),
        }
    }

    /// The reserve is on for the live channel on screen (not for an archive).
    pub(super) fn reserve_active(&self) -> bool {
        self.reserve_effective_minutes() > 0
            && !self.is_playing_archive
            && self.reserve_depth(self.reserve_effective_minutes()).secs >= 20
    }

    /// Seconds the picture is behind the live edge because of the reserve (0 without it).
    pub(super) fn reserve_lag_secs(&self) -> i64 {
        if self.reserve_active() && !self.reserve_filling {
            self.reserve_secs_now().round() as i64
        } else {
            0
        }
    }

    /// Puts the buffering for live channels in line with the choice. Called before a channel is opened.
    pub(super) fn sync_reserve_profile(&mut self) {
        let minutes = self.reserve_effective_minutes();
        let depth = self.reserve_depth(minutes);
        let profile = if minutes > 0 && depth.secs >= 20 {
            Profile::Reserve { secs: depth.secs }
        } else {
            Profile::Normal
        };
        if let Some(mpv) = &self.mpv {
            mpv.set_profile(profile);
        }
        let filling = matches!(profile, Profile::Reserve { .. }) && !self.is_playing_archive;
        self.reserve_filling = filling;
        self.reserve_fill_since = filling.then(std::time::Instant::now);
        if !filling && let Some(mpv) = &self.mpv {
            mpv.hide_reserve_fill();
        }
    }

    /// Fresh counting for a new stream: no freezes yet, a grace time, no offer.
    pub(super) fn reset_reserve_tracking(&mut self) {
        self.reserve_stalls.clear();
        self.reserve_samples.clear();
        self.reserve_trend = Trend::Flat;
        self.reserve_offer = false;
        self.note_seek();
    }

    /// A seek, a channel change or an archive start: the picture may wait a little, that is no freeze.
    pub(super) fn note_seek(&mut self) {
        self.reserve_grace_until = std::time::Instant::now() + Duration::from_secs_f64(reserve::GRACE_SECS);
    }

    /// The viewer's choice changed: tune the live channel again so that the new buffering starts clean.
    fn apply_reserve_choice(&mut self) {
        self.reserve_offer = false;
        if self.is_playing_archive {
            self.sync_reserve_profile();
        } else if let Some(id) = self.selected_channel_id {
            self.tune_channel_by_id(id);
        } else {
            self.sync_reserve_profile();
        }
    }

    /// Settings: the saved preset.
    pub(super) fn set_reserve_minutes(&mut self, minutes: u32) {
        if !reserve::PRESETS.contains(&minutes) {
            return;
        }
        self.reserve_minutes = minutes;
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("reserve_minutes", &minutes.to_string());
        }
        // A one-channel choice is kept; the new saved value shows when it ends. Without it, apply now.
        if self.reserve_temp.is_none() && self.active_view == ActiveView::Player {
            self.apply_reserve_choice();
        } else if self.reserve_temp.is_none() {
            self.sync_reserve_profile();
        }
    }

    /// Key R, the offer: on for this channel only (the saved value is not touched).
    pub(super) fn reserve_toggle_temp(&mut self) {
        if self.is_playing_archive {
            self.show_hint("Запас нужен для прямого эфира; в архиве он не нужен");
            return;
        }
        if self.reserve_effective_minutes() > 0 {
            self.reserve_temp = Some(0);
            self.show_hint("Запас выключен для этого канала");
            // Off on the fly: what is stored stays in memory and plays out, nothing is cut.
            self.reserve_filling = false;
            self.sync_reserve_profile();
        } else {
            let m = if self.reserve_minutes > 0 {
                self.reserve_minutes
            } else {
                reserve::OFFER_MINUTES
            };
            self.reserve_temp = Some(m);
            let d = self.reserve_depth(m);
            self.show_hint(&format!("Копим запас на {}", reserve::minutes_words(d.secs / 60)));
            self.apply_reserve_choice();
        }
    }

    pub(super) fn reserve_accept_offer(&mut self) {
        self.reserve_temp = Some(reserve::OFFER_MINUTES.max(self.reserve_minutes));
        self.apply_reserve_choice();
    }

    pub(super) fn reserve_decline_offer(&mut self) {
        self.reserve_offer = false;
        if let Some(id) = self.selected_channel_id {
            self.reserve_declined = Some((id, std::time::Instant::now()));
        }
    }

    /// "Start now" (button, Enter): continue with what is stored so far.
    pub(super) fn reserve_start_now(&mut self) {
        if let Some(mpv) = &self.mpv {
            mpv.reserve_start_now();
        }
    }

    /// Every poll (twice a second). Returns true when the screen must be redrawn.
    pub(super) fn poll_reserve(&mut self) -> bool {
        let panel_changed = self.keep_panel_alive();
        let Some(mpv) = self.mpv.clone() else {
            return panel_changed;
        };
        let now = self.reserve_now_s();
        let waiting = self.last_buffering;
        let in_grace = std::time::Instant::now() < self.reserve_grace_until;
        let own_fill = self.reserve_filling;
        let countable = !self.is_playing_archive && !self.paused && !in_grace && !own_fill && !self.last_reconnecting;
        self.reserve_stalls.feed(now, waiting, countable);
        let mut changed = panel_changed;

        let secs = self.reserve_secs_now();
        if self.reserve_active() {
            self.reserve_samples.push_back((now, secs));
            while self.reserve_samples.front().is_some_and(|(t, _)| now - t > 10.0) {
                self.reserve_samples.pop_front();
            }
            let trend = if self.reserve_dev_secs.is_some() {
                self.reserve_trend
            } else {
                reserve::trend(&self.reserve_samples)
            };
            if trend != self.reserve_trend {
                self.reserve_trend = trend;
                changed = true;
            }
            // The clock in the badge and in the captions moves once a second.
            if now as u64 != self.reserve_last_sec {
                self.reserve_last_sec = now as u64;
                changed = true;
            }
        }
        // An archive started while the first fill was still on: the picture of the fill must go.
        if self.reserve_filling && self.is_playing_archive {
            self.reserve_filling = false;
            mpv.hide_reserve_fill();
            changed = true;
        }

        // The first fill is over when the player started to play (it waits until the reserve is full).
        if self.reserve_filling {
            let since = self.reserve_fill_since.map_or(0.0, |t| t.elapsed().as_secs_f64());
            if !self.last_buffering && secs >= 1.0 && since >= 3.0 && self.reserve_dev_secs.is_none() {
                self.reserve_filling = false;
                self.reserve_fill_since = None;
                mpv.reserve_started();
                mpv.hide_reserve_fill();
                self.note_seek();
                changed = true;
            } else {
                let goal = match self.reserve_depth(self.reserve_effective_minutes()).secs {
                    0 => 60,
                    s => s,
                };
                mpv.show_reserve_fill(secs.round() as u64, goal);
                changed = true;
            }
        }

        // Offer the mode when the picture keeps freezing and the reserve is off.
        if !self.reserve_offer
            && self.reserve_effective_minutes() == 0
            && !self.is_playing_archive
            && !self.reserve_filling
            && self.reserve_stalls.uncomfortable(now)
        {
            let quiet = self.reserve_declined.is_some_and(|(id, at)| {
                Some(id) == self.selected_channel_id && at.elapsed().as_secs_f64() < reserve::DECLINE_QUIET_SECS
            });
            if !quiet {
                self.reserve_offer = true;
                self.trigger_auto_osd(30);
                let v = self.reserve_stalls.verdict(now);
                logger::log_info(&format!(
                    "Picture freezes: {} in 3 min, {:.0} s in total, reserve offered",
                    v.count, v.total_secs
                ));
                changed = true;
            }
        }
        // For tuning the limits on real streams: once a minute while there are freezes.
        if self.reserve_last_log.elapsed().as_secs() >= 60 {
            self.reserve_last_log = std::time::Instant::now();
            let v = self.reserve_stalls.verdict(now);
            if v.count > 0 {
                logger::log_info(&format!(
                    "Picture freezes: {} in 3 min, {:.0} s in total",
                    v.count, v.total_secs
                ));
            }
        }
        changed
    }

    /// "Запас копится — подождите около 2 минут" for the bar while the first fill runs.
    fn reserve_fill_text(&self) -> String {
        let secs = self.reserve_secs_now() as u64;
        let goal = self.reserve_depth(self.reserve_effective_minutes()).secs.max(1);
        let left = goal.saturating_sub(secs);
        format!(
            "Запас копится — подождите около {}",
            if left < 60 {
                "минуты".to_string()
            } else {
                reserve::minutes_after_about(left.div_ceil(60))
            }
        )
    }

    /// A button of the notice strip: as high as the buttons of the bar (46), bright when it is the main one.
    fn notice_btn(
        &self,
        label: &'static str,
        main: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .h(self.u(46.0))
            .px_5()
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(rgb(if main { theme::ACTION } else { theme::RAISED }))
            .hover(|s| s.bg(rgb(if main { theme::ACTION_HOVER } else { theme::RAISED_HOVER })))
            .border_1()
            .border_color(rgb(if main { theme::ACTION } else { theme::LINE_CONTROL }))
            .text_color(rgb(if main { 0xFFFFFF } else { theme::TEXT }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(label)
            .into_any_element()
    }

    /// Strip over the two upper rows of the bottom bar: the offer, or the first fill with its two buttons.
    pub(super) fn reserve_bar_notice(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let row = |text: String, a: gpui::AnyElement, b: gpui::AnyElement| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(self.u(TOP_ROWS_H))
                .px_4()
                .bg(rgb(theme::RAISED))
                .border_b_1()
                .border_color(rgb(theme::LINE_SOFT))
                .flex()
                .items_center()
                .gap_4()
                // The buttons stand right after the words, not at the far edge.
                .child(div().min_w_0().text_base().text_color(rgb(theme::TEXT)).child(text))
                .child(a)
                .child(b)
                .into_any_element()
        };
        if self.reserve_filling && self.reserve_active() {
            return Some(row(
                self.reserve_fill_text(),
                self.notice_btn(
                    "Начать сейчас",
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.reserve_start_now();
                        cx.notify();
                    }),
                ),
                self.notice_btn(
                    "Выключить запас",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.reserve_toggle_temp();
                        cx.notify();
                    }),
                ),
            ));
        }
        if self.reserve_offer {
            let minutes = reserve::OFFER_MINUTES.max(self.reserve_minutes);
            return Some(row(
                format!(
                    "Видео подвисает. Накопить запас на {}? Видео остановится, придётся подождать",
                    reserve::minutes_short(u64::from(minutes))
                ),
                self.notice_btn(
                    "Включить",
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.reserve_accept_offer();
                        cx.notify();
                    }),
                ),
                self.notice_btn(
                    "Не сейчас",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.reserve_decline_offer();
                        cx.notify();
                    }),
                ),
            ));
        }
        None
    }

    /// The label of the status pill while the reserve plays: "Запас 2 мин 40 с".
    pub(super) fn reserve_badge(&self) -> Option<String> {
        if !self.reserve_active() || self.reserve_filling || self.paused {
            return None;
        }
        Some(format!(
            "Запас {}",
            reserve::spoken(self.reserve_secs_now().round() as u64)
        ))
    }

    /// The caption line about the reserve ("Запас 2 мин 40 с ↑"); the bool asks for the warning colour.
    pub(super) fn reserve_caption(&self) -> Option<(String, bool)> {
        if !self.reserve_active() || self.reserve_filling {
            return None;
        }
        let secs = self.reserve_secs_now().round() as u64;
        let arrow = match self.reserve_trend {
            Trend::Up => " ↑",
            Trend::Down => " ↓",
            Trend::Flat => "",
        };
        Some((
            format!("Запас {}{arrow}", reserve::spoken(secs)),
            secs < 20 && self.reserve_trend == Trend::Down,
        ))
    }

    /// The settings block: presets, what the disk really allows and the honest sentence about waiting.
    pub(super) fn render_reserve_card(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let current = self.reserve_minutes;
        let mut row = div().flex().flex_wrap().gap_3();
        for (m, label) in
            reserve::PRESETS
                .into_iter()
                .zip(["Выключено", "1\u{a0}мин", "3\u{a0}мин", "10\u{a0}мин", "30\u{a0}мин"])
        {
            row = row.child(choice_btn(
                label,
                m == current,
                cx.listener(move |t, _, _, cx| {
                    t.set_reserve_minutes(m);
                    cx.notify();
                }),
            ));
        }
        let mut card = settings_card("Если интернет плохой").child(row);
        if current == 0 {
            card = card.child(
                div()
                    .text_base()
                    .text_color(rgb(HINT))
                    .child("Если видео часто зависает, IPTiVi предложит накопить запас. Сейчас запас выключен."),
            );
        } else {
            let d = self.reserve_depth(current);
            let mut text = format!(
                "Перед просмотром придётся подождать {}, зато картинка не будет зависать. IPTiVi сначала копит запас, потом показывает передачу с небольшим отставанием от эфира.",
                crate::home::duration_words(i64::from(current) * 60)
            );
            if d.clamped {
                text.push_str(&format!(
                    " На вашем диске хватит места на {} (при потоке 5\u{a0}Мбит/с).",
                    crate::home::duration_words(i64::try_from(d.secs).unwrap_or(0) / 60 * 60)
                ));
            }
            card = card.child(div().text_base().text_color(rgb(HINT)).child(text));
        }
        card.into_any_element()
    }
}
