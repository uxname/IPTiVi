//! The upper part of the player bar: the one line of words (status pill and "Новости · 22:55–23:55 ·
//! осталось 12 мин") and the timeline with its times of day, zones, thumb and the hover hint.
//! What the zones mean (not by colour alone: by brightness and by hatching):
//! hatched and dim = the past that cannot be reached (no archive), bright = reachable behind the thumb,
//! light grey = reachable ahead of it, plain track = the future.

use super::bar_info::{self, PillInput, Programme};
use super::*;
use crate::theme;
use gpui::pattern_slash;

/// Height of the line of words and of the timeline row (the click zone is not smaller than 44).
pub(super) const INFO_ROW_H: f32 = 28.0;
pub(super) const SCRUB_ROW_H: f32 = 44.0;
/// The two upper rows together.
pub(super) const TOP_ROWS_H: f32 = INFO_ROW_H + SCRUB_ROW_H;
/// Visible thickness of the track, the thumb, and the step of the hatching (all through `u()`).
const TRACK_H: f32 = 8.0;
const THUMB: f32 = 24.0;
const HATCH_STEP: f32 = 6.0;
/// The time of day at each end of the track.
const EDGE_W: f32 = 60.0;

/// Everything the timeline needs, worked out once per frame.
pub(super) struct Timeline {
    pub(super) is_seekable: bool,
    pub(super) can_seek: bool,
    pub(super) has_arch: bool,
    /// Right edge of what may be chosen (a programme still on air stops at "now").
    pub(super) seek_limit_frac: f32,
    pub(super) archive_ps: i64,
    pub(super) dur_s: f64,
    pub(super) scrubber_frac: f32,
    /// [0, zone_from) the past that cannot be reached; [zone_from, scrubber) reachable past;
    /// [scrubber, zone_to] reachable ahead; the rest is the future.
    pub(super) zone_from: f32,
    pub(super) zone_to: f32,
    pub(super) live_p_dur: f64,
    pub(super) live_seek_prog: Option<(EpgProgram, Channel)>,
    pub(super) hover_label: Option<String>,
    pub(super) left_label: String,
    pub(super) right_label: String,
    pub(super) info: String,
    pub(super) pill: Option<bar_info::Pill>,
}

impl IptiviApp {
    /// Left edge of the track and its width, in window pixels (the cursor maps 1:1 to the track).
    pub(super) fn track_geometry(&self, win_w: f32) -> (f32, f32) {
        let k = self.ui_k;
        // row padding 16 + time of day + gap 8 on the left; the same on the right
        let edge = (16.0 + EDGE_W + 8.0) * k;
        (edge, (win_w - 2.0 * edge).max(1.0))
    }

    pub(super) fn timeline(&self, selected: Option<&Channel>, now_p: Option<&EpgProgram>, pct: u8) -> Timeline {
        let now_wall_ts = Self::now_ts();
        let (mut pos_s, mut dur_s, cache_dur) = self
            .mpv
            .as_ref()
            .map(|m| m.playback_progress())
            .unwrap_or((0.0, 0.0, 0.0));
        // Archive: show the position inside the PROGRAMME (not inside the short stream window).
        let shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
        let archive_view = match (&self.archive_ctx, self.archive_start_ts) {
            (Some((_, p)), Some(st)) if self.is_playing_archive => {
                let (ps, pe) = (p.start_ts + shift, p.end_ts + shift);
                Some((ps, pe, st + pos_s as i64, p))
            }
            _ => None,
        };
        if let Some((ps, pe, wall, _)) = archive_view {
            dur_s = (pe - ps).max(1) as f64;
            pos_s = ((wall - ps) as f64).clamp(0.0, dur_s);
        }
        let archive_ps = archive_view.map(|v| v.0).unwrap_or(0);
        let archive_wall = archive_view.map(|v| v.2);
        let is_seekable = archive_view.is_some() && dur_s > 1.0;
        let has_arch = selected.map(|c| c.has_archive()).unwrap_or(false);
        let live_seek_prog = if !is_seekable {
            now_p.cloned().zip(selected.cloned())
        } else {
            None
        };
        let can_seek = is_seekable || live_seek_prog.is_some();
        let seek_limit_frac = if is_seekable && self.archive_end_ts > now_wall_ts {
            ((now_wall_ts - archive_ps - 3) as f64 / dur_s).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };

        let (scrubber_frac, buf_frac) = if is_seekable {
            let s = (pos_s / dur_s).clamp(0.0, 1.0) as f32;
            (s, s)
        } else if let Some(p) = now_p {
            let (p_start, p_end) = (p.start_ts + shift, p.end_ts + shift);
            let p_dur = (p_end - p_start).max(1) as f64;
            let play_ts = if self.paused && cache_dur > 1.0 {
                (now_wall_ts as f64 - cache_dur).max(p_start as f64)
            } else {
                now_wall_ts as f64
            };
            let s = ((play_ts - p_start as f64) / p_dur).clamp(0.0, 1.0) as f32;
            let b = ((play_ts + cache_dur - p_start as f64) / p_dur).clamp(s as f64, 1.0) as f32;
            (s, b)
        } else {
            let s = (pct as f32 / 100.0).clamp(0.0, 1.0);
            (s, s)
        };
        let (zone_from, zone_to, live_p_dur) = if is_seekable {
            (0.0, seek_limit_frac, dur_s)
        } else if let Some(p) = now_p {
            let p_dur = ((p.end_ts - p.start_ts).max(1)) as f64;
            let from = if has_arch {
                0.0
            } else {
                let back = self
                    .mpv
                    .as_ref()
                    .and_then(|m| m.seekable_range())
                    .map_or(0.0, |(st, _)| (pos_s - st).max(0.0));
                (scrubber_frac as f64 - back / p_dur).max(0.0) as f32
            };
            (from, buf_frac.max(scrubber_frac), p_dur)
        } else {
            (0.0, scrubber_frac, 1.0)
        };
        let zone_from = zone_from.min(scrubber_frac);

        let hover_label = self.hover_scrubber_frac.and_then(|hf| {
            const FUTURE: &str = "Это ещё не вышло в эфир";
            if is_seekable && hf > seek_limit_frac {
                Some(FUTURE.to_string())
            } else if is_seekable {
                let target = archive_ps + (hf as f64 * dur_s) as i64;
                let delta_s = target - archive_wall.unwrap_or(target);
                Some(format!(
                    "{} ({})",
                    Self::format_hhmm(target),
                    format_signed_delta(delta_s)
                ))
            } else if let Some(p) = now_p {
                let (p_start, p_end) = (p.start_ts + shift, p.end_ts + shift);
                let p_dur = (p_end - p_start).max(1);
                let target_ts = p_start + (hf as f64 * p_dur as f64) as i64;
                let delta_s = target_ts - now_wall_ts;
                if !has_arch {
                    // Only what the buffer holds can be reached; the rest of the past has no archive.
                    if hf < zone_from {
                        return Some("Архива нет".to_string());
                    }
                    if hf > zone_to {
                        return Some(FUTURE.to_string());
                    }
                } else if delta_s > -5 {
                    return Some(FUTURE.to_string());
                }
                Some(format!(
                    "{} ({})",
                    Self::format_hhmm(target_ts),
                    format_signed_delta(delta_s)
                ))
            } else {
                None
            }
        });

        // Times of day at the ends of the track, and the line of words above it.
        let hhmm = Self::format_hhmm;
        let (left_label, right_label) = match (&archive_view, now_p) {
            (Some((ps, pe, _, _)), _) => (hhmm(*ps), hhmm(*pe)),
            (None, Some(p)) => (hhmm(p.start_ts + shift), hhmm(p.end_ts + shift)),
            _ => (Local::now().format("%H:%M").to_string(), String::new()),
        };
        let programme = match (&archive_view, now_p) {
            (Some((ps, pe, _, p)), _) => Some(Programme {
                title: &p.title,
                start: *ps,
                end: *pe,
                synthetic: p.id == 0,
            }),
            (None, Some(p)) => Some(Programme {
                title: &p.title,
                start: p.start_ts + shift,
                end: p.end_ts + shift,
                synthetic: false,
            }),
            _ => None,
        };
        let info = bar_info::info_line(programme.as_ref(), archive_wall, now_wall_ts, hhmm);
        let pill = bar_info::status_pill(&PillInput {
            reconnecting: self.last_reconnecting,
            buffering: self.last_buffering,
            reserve_filling: self.reserve_filling,
            archive: self.is_playing_archive,
            paused: self.paused,
            reserve_label: self.reserve_badge(),
        });
        Timeline {
            is_seekable,
            can_seek,
            has_arch,
            seek_limit_frac,
            archive_ps,
            dur_s,
            scrubber_frac,
            zone_from,
            zone_to,
            live_p_dur,
            live_seek_prog,
            hover_label,
            left_label,
            right_label,
            info,
            pill,
        }
    }

    /// The line of words: the status pill, then what is on.
    pub(super) fn render_info_row(&self, tl: &Timeline) -> impl IntoElement {
        div()
            .h(self.u(INFO_ROW_H))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .gap_3()
            .when_some(tl.pill.as_ref(), |d, pill| {
                d.child(
                    div()
                        .h(self.u(INFO_ROW_H - 2.0))
                        .px(self.u(12.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(pill.fill))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .whitespace_nowrap()
                        .text_base()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(pill.text))
                        .when(pill.spinner && !self.reduce_motion, |d| {
                            d.child(self.spinner("wait-spinner", 14.0, rgb(pill.text)))
                        })
                        .child(pill.label.clone()),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_base()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(tl.info.clone()),
            )
    }

    /// The reach of a click on the track: archive, buffer, or a start from the programme.
    fn click_timeline(&mut self, frac: f64, tl: &TimelineClick) {
        if tl.is_seekable {
            if frac as f32 > tl.seek_limit_frac {
                self.show_hint("Это ещё не вышло в эфир: вперёд перематывать нельзя");
            } else if let Some(ch) = self.selected_channel() {
                let target = tl.archive_ps + (frac * tl.dur_s) as i64;
                self.seek_to_wall(&ch, target);
            }
        } else if tl.prog.is_some() && !tl.has_arch {
            // No archive: only the stored part (what the buffer holds) can be reached.
            let f = frac as f32;
            if f < tl.zone_from {
                self.show_hint("У этого канала нет архива: дальше назад перематывать нельзя");
            } else if f > tl.zone_to {
                self.show_hint("Это ещё не вышло в эфир: вперёд перематывать нельзя");
            } else if let Some(m) = &self.mpv {
                m.seek_relative(((f - tl.scrubber_frac) as f64 * tl.live_p_dur) as i64);
            }
        } else if let Some((prog, ch)) = &tl.prog {
            let shift = (ch.tvg_shift_hours as i64) * 3600;
            let p_start = prog.start_ts + shift;
            let p_dur = (prog.end_ts + shift - p_start).max(1);
            let offset_s = (frac * p_dur as f64) as i64;
            if p_start + offset_s >= self.live_picture_wall(Self::now_ts()) - 5 {
                self.show_hint("Это ещё не вышло в эфир: вперёд перематывать нельзя");
            } else {
                self.start_archive_at(ch, prog, offset_s);
            }
        } else {
            self.show_hint("Нет данных о передаче: перематывать нельзя");
        }
    }

    /// The timeline: time of day, the track, time of day.
    pub(super) fn render_scrub_row(&self, tl: &Timeline, win_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let (bar_left_x, bar_w) = self.track_geometry(win_w);
        let click = TimelineClick {
            is_seekable: tl.is_seekable,
            seek_limit_frac: tl.seek_limit_frac,
            archive_ps: tl.archive_ps,
            dur_s: tl.dur_s,
            has_arch: tl.has_arch,
            zone_from: tl.zone_from,
            zone_to: tl.zone_to,
            scrubber_frac: tl.scrubber_frac,
            live_p_dur: tl.live_p_dur,
            prog: tl.live_seek_prog.clone(),
        };
        let reachable_end = if tl.is_seekable {
            tl.seek_limit_frac
        } else if tl.has_arch {
            tl.scrubber_frac
        } else {
            tl.zone_to
        };
        let pointer = tl.can_seek
            && self
                .hover_scrubber_frac
                .is_none_or(|hf| hf >= tl.zone_from && hf <= reachable_end);
        let played = if self.last_buffering {
            theme::PAUSE
        } else if tl.is_seekable {
            theme::OK_TEXT
        } else {
            theme::TRACK_PLAYED
        };
        let k = self.ui_k;
        let (zone_from, zone_to, frac) = (tl.zone_from, tl.zone_to, tl.scrubber_frac);
        let time = |t: String, right: bool| {
            let d = div()
                .w(self.u(EDGE_W))
                .flex_shrink_0()
                .flex()
                .whitespace_nowrap()
                .text_base()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme::TEXT_MUTED));
            if right { d.justify_end() } else { d }.child(t)
        };
        div()
            .h(self.u(SCRUB_ROW_H))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .child(time(tl.left_label.clone(), false))
            .child(
                div()
                    .id("scrubber-bar")
                    .relative()
                    .flex_1()
                    .h(self.u(SCRUB_ROW_H))
                    .flex()
                    .items_center()
                    .when(pointer, |d| d.cursor_pointer())
                    .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                        let x = f32::from(ev.position.x) - bar_left_x;
                        this.hover_scrubber_frac = Some((x / bar_w).clamp(0.0, 1.0));
                        cx.notify();
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !*hovered {
                            this.hover_scrubber_frac = None;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            let x = f32::from(ev.position.x) - bar_left_x;
                            this.click_timeline((x / bar_w).clamp(0.0, 1.0) as f64, &click);
                            cx.notify();
                        }),
                    )
                    .child(
                        // The track: the future is the plain colour of the track.
                        div()
                            .relative()
                            .h(self.u(TRACK_H))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(theme::TRACK))
                            .overflow_hidden()
                            // The past that cannot be reached: dim and hatched.
                            .when(zone_from > 0.0, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left_0()
                                        .w(relative(zone_from))
                                        .bg(rgb(theme::RAISED))
                                        .child(div().absolute().size_full().bg(pattern_slash(
                                            rgb(theme::TEXT_DIM),
                                            1.0,
                                            HATCH_STEP * k,
                                        ))),
                                )
                            })
                            // Reachable and ahead of the thumb: light.
                            .when(zone_to > frac, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left(relative(frac))
                                        .w(relative(zone_to - frac))
                                        .bg(rgb(theme::TEXT_DIM)),
                                )
                            })
                            // Reachable and behind the thumb: bright.
                            .when(frac > zone_from, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .left(relative(zone_from))
                                        .w(relative(frac - zone_from))
                                        .bg(rgb(played)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(self.u((SCRUB_ROW_H - THUMB) / 2.0))
                            .left(relative(frac.clamp(0.0, 0.99)))
                            .ml(px(-THUMB / 2.0 * k))
                            .w(self.u(THUMB))
                            .h(self.u(THUMB))
                            .rounded_full()
                            .bg(rgb(theme::TEXT))
                            .border_2()
                            .border_color(rgb(played)),
                    )
                    .when_some(self.hover_scrubber_frac, |d, hf| {
                        d.child(
                            div()
                                .absolute()
                                .top(self.u((SCRUB_ROW_H - THUMB) / 2.0))
                                .left(relative(hf))
                                .w(self.u(2.0))
                                .h(self.u(THUMB))
                                .rounded_full()
                                .bg(rgb(theme::TEXT)),
                        )
                    }),
            )
            .child(time(tl.right_label.clone(), true))
    }

    /// The hint over the track, drawn inside the bar (the video window would hide anything higher).
    pub(super) fn render_hover_hint(&self, tl: &Timeline, win_w: f32) -> Option<gpui::AnyElement> {
        let (hf, lbl) = self.hover_scrubber_frac.zip(tl.hover_label.clone())?;
        let (bar_left_x, bar_w) = self.track_geometry(win_w);
        let x = (bar_left_x + hf * bar_w - 58.0 * self.ui_k).clamp(12.0, (win_w - 250.0 * self.ui_k).max(12.0));
        Some(
            div()
                .absolute()
                .top(self.u(1.0))
                .left(px(x))
                .px_2p5()
                .py_1()
                .rounded_lg()
                .bg(rgb(theme::BG))
                .border_1()
                .border_color(rgb(theme::LINE_CONTROL))
                .whitespace_nowrap()
                .text_base()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(theme::TEXT))
                .child(lbl)
                .into_any_element(),
        )
    }
}

/// What a click on the track needs (copied out of the frame, so the handler owns it).
struct TimelineClick {
    is_seekable: bool,
    seek_limit_frac: f32,
    archive_ps: i64,
    dur_s: f64,
    has_arch: bool,
    zone_from: f32,
    zone_to: f32,
    scrubber_frac: f32,
    live_p_dur: f64,
    prog: Option<(EpgProgram, Channel)>,
}
