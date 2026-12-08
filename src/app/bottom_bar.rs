use super::*;

impl IptiviApp {
    pub(super) fn render_bottom_bar(
        &self,
        selected: Option<&Channel>,
        now_p: Option<&EpgProgram>,
        pct: u8,
        win_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Unified timeline: shows playback/seek position, buffered region, and hover preview on one bar.
        let now_wall_ts = Self::now_ts();
        let (mut pos_s, mut dur_s, cache_dur) = self
            .mpv
            .as_ref()
            .map(|m| m.playback_progress())
            .unwrap_or((0.0, 0.0, 0.0));
        // Archive: show the position inside the PROGRAMME (not inside the short stream window).
        let archive_shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
        let archive_view = match (&self.archive_ctx, self.archive_start_ts) {
            (Some((_, p)), Some(st)) if self.is_playing_archive => {
                let (ps, pe) = (p.start_ts + archive_shift, p.end_ts + archive_shift);
                Some((ps, pe, st + pos_s as i64))
            }
            _ => None,
        };
        if let Some((ps, pe, wall)) = archive_view {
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
        let can_seek_timeline = is_seekable || live_seek_prog.is_some();
        // Right edge of what may be selected: archive of a programme still on air stops at "now".
        let seek_limit_frac = if is_seekable && self.archive_end_ts > now_wall_ts {
            ((now_wall_ts - archive_ps - 3) as f64 / dur_s).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };

        let (scrubber_frac, buf_frac) = if is_seekable {
            let s = (pos_s / dur_s).clamp(0.0, 1.0) as f32;
            (s, s)
        } else if let Some(p) = now_p {
            let shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
            let p_start = p.start_ts + shift;
            let p_end = p.end_ts + shift;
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
        // Zones of the bar (fractions of the bar): [0, zone_from) the past that cannot be reached,
        // [zone_from, scrubber) reachable past, [scrubber, zone_to] reachable "ahead" (the part
        // of an archive up to "now", or what a pause has stored), the rest is the future.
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
        let wall_clock = Local::now().format("%H:%M").to_string();
        let reserve_badge = self.reserve_badge();
        let (mode_pill_label, mode_pill_bg) = if self.last_reconnecting {
            ("НЕТ СВЯЗИ".to_string(), rgb(0xDC2626))
        } else if self.last_buffering && self.reserve_filling {
            ("КОПИМ".to_string(), rgb(0x0F766E))
        } else if self.last_buffering {
            ("ЖДЁМ...".to_string(), rgb(0xD97706))
        } else if self.is_playing_archive {
            ("АРХИВ".to_string(), rgb(0x059669))
        } else if self.paused {
            ("ПАУЗА".to_string(), rgb(0xD97706))
        } else if let Some(b) = reserve_badge {
            (b, rgb(0x0F766E))
        } else {
            ("ЭФИР".to_string(), rgb(0x0284C7))
        };
        let shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
        let left_time_label = if let Some(w) = archive_wall {
            DateTime::from_timestamp(w, 0)
                .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
                .unwrap_or_default()
        } else if let Some(p) = now_p {
            Self::format_hhmm(p.start_ts + shift)
        } else {
            wall_clock.clone()
        };
        let right_time_label = if is_seekable {
            Self::format_hhmm(archive_ps + dur_s as i64)
        } else if let Some(p) = now_p {
            Self::format_hhmm(p.end_ts + shift)
        } else {
            String::new()
        };
        let hover_label = self.hover_scrubber_frac.and_then(|hf| {
            if is_seekable && hf > seek_limit_frac {
                Some("Ещё не показали".to_string())
            } else if is_seekable {
                let target = archive_ps + (hf as f64 * dur_s) as i64;
                let delta_s = target - archive_wall.unwrap_or(target);
                Some(format!(
                    "{} ({})",
                    Self::format_hhmm(target),
                    format_signed_delta(delta_s)
                ))
            } else if let Some(p) = now_p {
                let p_start = p.start_ts + shift;
                let p_end = p.end_ts + shift;
                let p_dur = (p_end - p_start).max(1);
                let target_ts = p_start + (hf as f64 * p_dur as f64) as i64;
                let delta_s = target_ts - now_wall_ts;
                if !has_arch {
                    // Only what the buffer holds can be reached; the rest of the past has no archive.
                    if hf < zone_from {
                        return Some("Архива нет".to_string());
                    }
                    if hf > zone_to {
                        return Some("Ещё не показали".to_string());
                    }
                } else if delta_s > -5 {
                    return Some("Ещё не показали".to_string());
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
        let behind = self.behind_live_secs();
        let live_state = seek::live_button(selected.is_some(), behind);
        let (back_n, forward_n) = self.current_seek_amounts();
        let (can_back, can_forward) = (back_n.is_some(), forward_n.is_some());
        let _ = has_arch;
        let show_other = self.last_reconnecting || self.slow_wait();
        let layout = BarLayout::for_width(
            win_w / self.ui_k,
            &BarWants {
                fullscreen_chip: self.fullscreen,
                other_chip: show_other,
                prev_chip: self.prev_channel_id.is_some(),
                live: live_state,
                fav_button: selected.is_some(),
                can_back,
                can_forward,
            },
        );
        let compact = !layout.guide_label;
        // Fixed geometry so cursor X maps 1:1 to timeline & floating tooltip
        // Left: px_4 (16) + badge (92) + gap_2 (8) + left_time (72) + gap_2 (8) = 196
        // Right: gap_2 (8) + right_time (122) + px_4 (16) = 146
        // (all of it times the UI scale: rem paddings and u() sizes grow together)
        let k = self.ui_k;
        let bar_left_x = 196.0 * k;
        let scrubber_bar_w = (win_w - bar_left_x - 146.0 * k).max(1.0);
        let hover_tooltip = self.hover_scrubber_frac.zip(hover_label).map(|(hf, lbl)| {
            let raw_x = bar_left_x + hf * scrubber_bar_w - 58.0 * k;
            let clamped_x = raw_x.clamp(12.0, (win_w - 150.0 * k).max(12.0));
            (hf, clamped_x, lbl)
        });

        div()
            .relative()
            .h(px(self.bar_h()))
            .w_full()
            .bg(rgb(0x111620))
            .border_t_1()
            .border_color(rgb(0x1F2735))
            .flex()
            .flex_col()
            .child(
                // Clear unified timeline row: mode badge + start time + bar + end/buffer time
                div()
                    .h(self.u(30.0))
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(self.u(92.0))
                            .h(self.u(22.0))
                            .rounded_full()
                            .bg(mode_pill_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0xFFFFFF))
                            .gap_1()
                            .when(self.last_buffering || self.archive_pending, |d| {
                                d.child(self.spinner("wait-spinner", 14.0, rgb(0xFFFFFF)))
                            })
                            .child(mode_pill_label),
                    )
                    .child(
                        div()
                            .w(self.u(72.0))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xE2E8F0))
                            .child(left_time_label),
                    )
                    .child(
                        div()
                            .id("scrubber-bar")
                            .relative()
                            .flex_1()
                            .h(self.u(22.0))
                            .flex()
                            .items_center()
                            .when(
                                can_seek_timeline
                                    && self.hover_scrubber_frac.is_none_or(|hf| {
                                        hf >= zone_from
                                            && hf
                                                <= if is_seekable {
                                                    seek_limit_frac
                                                } else if has_arch {
                                                    scrubber_frac
                                                } else {
                                                    zone_to
                                                }
                                    }),
                                |d| d.cursor_pointer(),
                            )
                            .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                                let x = f32::from(ev.position.x) - bar_left_x;
                                let frac = (x / scrubber_bar_w).clamp(0.0, 1.0);
                                this.hover_scrubber_frac = Some(frac);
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
                                    let frac = (x / scrubber_bar_w).clamp(0.0, 1.0) as f64;
                                    if is_seekable {
                                        if frac as f32 > seek_limit_frac {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else if let Some(ch) = this.selected_channel() {
                                            let target = archive_ps + (frac * dur_s) as i64;
                                            this.seek_to_wall(&ch, target);
                                        }
                                    } else if live_seek_prog.is_some() && !has_arch {
                                        // No archive: only the stored part (what the buffer holds) can be reached.
                                        let f = frac as f32;
                                        if f < zone_from {
                                            this.show_hint(
                                                "У этого канала нет архива: дальше назад перематывать нельзя",
                                            );
                                        } else if f > zone_to {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else if let Some(m) = &this.mpv {
                                            m.seek_relative(((f - scrubber_frac) as f64 * live_p_dur) as i64);
                                        }
                                    } else if let Some((ref prog, ref ch)) = live_seek_prog {
                                        let shift = (ch.tvg_shift_hours as i64) * 3600;
                                        let p_start = prog.start_ts + shift;
                                        let p_end = prog.end_ts + shift;
                                        let p_dur = (p_end - p_start).max(1);
                                        let offset_s = (frac * p_dur as f64) as i64;
                                        if p_start + offset_s >= this.live_picture_wall(Self::now_ts()) - 5 {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else {
                                            this.start_archive_at(ch, prog, offset_s);
                                        }
                                    } else {
                                        this.show_hint("Нет данных о передаче: перематывать нельзя");
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .relative()
                                    .h(self.u(8.0))
                                    .w_full()
                                    .rounded_full()
                                    // The future: the darkest part of the track.
                                    .bg(rgb(0x182030))
                                    .overflow_hidden()
                                    // The past that cannot be reached: muted red, clearly darker than the blue.
                                    .when(zone_from > 0.0, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(relative(zone_from))
                                                .bg(rgb(0x7F3B46)),
                                        )
                                    })
                                    // Reachable and still ahead of the thumb: dim.
                                    .when(zone_to > scrubber_frac, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(scrubber_frac))
                                                .w(relative(zone_to - scrubber_frac))
                                                .bg(if self.last_buffering {
                                                    rgb(0x92580B)
                                                } else {
                                                    rgb(0x4B6A86)
                                                }),
                                        )
                                    })
                                    // Reachable and behind the thumb: bright.
                                    .when(scrubber_frac > zone_from, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(zone_from))
                                                .w(relative(scrubber_frac - zone_from))
                                                .bg(if self.last_buffering {
                                                    rgb(0xF59E0B)
                                                } else if is_seekable {
                                                    rgb(0x34D399)
                                                } else {
                                                    rgb(0x38BDF8)
                                                }),
                                        )
                                    }),
                            )
                            .child(
                                // Seek/playback thumb right on the shared timeline
                                div()
                                    .absolute()
                                    .top(self.u(4.0))
                                    .left(relative(scrubber_frac.clamp(0.0, 0.99)))
                                    .ml(px(-7.0))
                                    .w(self.u(14.0))
                                    .h(self.u(14.0))
                                    .rounded_full()
                                    .bg(rgb(0xF8FAFC))
                                    .border_2()
                                    .border_color(if self.last_buffering {
                                        rgb(0xF59E0B)
                                    } else if is_seekable {
                                        rgb(0x10B981)
                                    } else {
                                        rgb(0x38BDF8)
                                    }),
                            )
                            .when_some(hover_tooltip.as_ref().map(|(hf, _, _)| *hf), |d, hf| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(self.u(3.0))
                                        .left(relative(hf))
                                        .w(self.u(2.0))
                                        .h(self.u(16.0))
                                        .rounded_full()
                                        .bg(rgb(0xF8FAFC)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w(self.u(122.0))
                            .flex()
                            .justify_end()
                            .whitespace_nowrap()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xCBD5E1))
                            .child(right_time_label),
                    ),
            )
            .child(
                // One row: two short lines on the left, the buttons on the right.
                div()
                    .flex_1()
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(layout.fullscreen_chip, |d| {
                                d.child(self.chip_btn(
                                    "Свернуть окно",
                                    false,
                                    cx.listener(|t, _, window, cx| {
                                        t.fullscreen = !t.fullscreen;
                                        window.toggle_fullscreen();
                                        t.trigger_auto_osd(5);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(layout.other_chip, |d| {
                                d.child(self.chip_btn(
                                    "Другой канал",
                                    true,
                                    cx.listener(|t, _, _, cx| {
                                        t.step_channel(1);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(layout.prev_chip, |d| {
                                d.child(self.chip_btn(
                                    "Прошлый канал",
                                    false,
                                    cx.listener(|t, _, _, cx| {
                                        if let Some(p) = t.prev_channel_id {
                                            t.tune_channel_by_id(p);
                                        }
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(layout.live != LiveButton::Hidden, |d| {
                                d.child(self.live_chip(
                                    layout.live,
                                    layout.live_short,
                                    cx.listener(|t, _, _, cx| {
                                        t.go_live();
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(
                                // Transport: back, play/pause, forward
                                div()
                                    .px_1()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(0x161E2E))
                                    .border_1()
                                    .border_color(rgb(0x232E42))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(layout.can_back, |d| {
                                        let n = back_n.unwrap_or(15);
                                        d.child(self.seek_btn(
                                            icons::REWIND_15,
                                            if !layout.seek_labels {
                                                String::new()
                                            } else {
                                                format!("Назад {n} с")
                                            },
                                            false,
                                            cx.listener(move |t, _, _, cx| {
                                                t.seek_back(n);
                                                cx.notify();
                                            }),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .w(self.u(54.0))
                                            .h(self.u(54.0))
                                            .rounded_full()
                                            .bg(if self.paused { rgb(0xF59E0B) } else { rgb(0x2563EB) })
                                            .hover(|s| s.bg(rgb(0x3B82F6)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|t, _, _, cx| {
                                                    t.toggle_pause();
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                svg()
                                                    .data(if self.paused { icons::PLAY } else { icons::PAUSE })
                                                    .size(self.u(22.0))
                                                    .text_color(rgb(0xFFFFFF)),
                                            ),
                                    )
                                    .when(layout.can_forward, |d| {
                                        let n = forward_n.unwrap_or(15);
                                        d.child(self.seek_btn(
                                            icons::FORWARD_15,
                                            if !layout.seek_labels {
                                                String::new()
                                            } else {
                                                format!("Вперёд {n} с")
                                            },
                                            false,
                                            cx.listener(move |t, _, _, cx| {
                                                t.seek_forward(n);
                                                cx.notify();
                                            }),
                                        ))
                                    }),
                            )
                            .child(self.volume_control(layout.volume_steps, cx))
                            .when(layout.fav_button, |d| {
                                // Star: gold when the channel is in the favourites; the word only in a wide window.
                                let fav = selected.map(|c| c.is_favorite).unwrap_or(false);
                                d.child(
                                    div()
                                        .h(self.u(46.0))
                                        .min_w(self.u(46.0))
                                        .px(self.u(12.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .whitespace_nowrap()
                                        .bg(if fav { rgb(0x92400E) } else { rgb(0x161E2E) })
                                        .hover(|s| s.bg(if fav { rgb(0xB45309) } else { rgb(0x273244) }))
                                        .border_1()
                                        .border_color(if fav { rgb(0xFBBF24) } else { rgb(0x232E42) })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|t, _, _, cx| {
                                                t.toggle_current_favorite();
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .data(if fav { icons::STAR_FULL } else { icons::STAR_OUTLINE })
                                                .size(self.u(22.0))
                                                .text_color(if fav { rgb(0xFBBF24) } else { rgb(0xCBD5E1) }),
                                        )
                                        .when(layout.fav_label, |d| {
                                            d.child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xF8FAFC))
                                                    .child("Избранное"),
                                            )
                                        }),
                                )
                            })
                            .child(
                                // Guide button (only the icon in a narrow window)
                                div()
                                    .h(self.u(46.0))
                                    .px(if compact { self.u(12.0) } else { self.u(16.0) })
                                    .rounded_full()
                                    .bg(if self.active_view == ActiveView::EpgGrid {
                                        rgb(0x2563EB)
                                    } else {
                                        rgb(0x161E2E)
                                    })
                                    .hover(|s| s.bg(rgb(0x233044)))
                                    .border_1()
                                    .border_color(if self.active_view == ActiveView::EpgGrid {
                                        rgb(0x38BDF8)
                                    } else {
                                        rgb(0x232E42)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|t, _, _, cx| {
                                            t.active_view = if t.active_view == ActiveView::EpgGrid {
                                                t.epg_offset_hours = 0;
                                                ActiveView::Player
                                            } else {
                                                t.refresh_epg_window();
                                                ActiveView::EpgGrid
                                            };
                                            cx.notify();
                                        }),
                                    )
                                    .child(svg().data(icons::GUIDE).size(self.u(18.0)).text_color(rgb(0xE2E8F0)))
                                    .when(!compact, |d| {
                                        d.child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child("Программа"),
                                        )
                                    }),
                            )
                            .child(self.svg_circle_btn(
                                icons::FULLSCREEN,
                                46.0,
                                20.0,
                                self.fullscreen,
                                cx.listener(|t, _, w, cx| {
                                    t.fullscreen = !t.fullscreen;
                                    w.toggle_fullscreen();
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .when_some(hover_tooltip, |d, (_, tip_x, lbl)| {
                d.child(
                    div()
                        .absolute()
                        .top(self.u(30.0))
                        .left(px(tip_x))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .bg(rgb(0x0F172A))
                        .border_1()
                        .border_color(rgb(0x38BDF8))
                        .shadow_lg()
                        .whitespace_nowrap()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0xF8FAFC))
                        .child(lbl),
                )
            })
            .when_some(self.reserve_bar_notice(cx), |d, notice| d.child(notice))
    }

    /// Text button of the status row under the timeline.
    fn chip_btn(
        &self,
        label: &'static str,
        accent: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(46.0))
            .px_4()
            .rounded_full()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(if accent { rgb(0x059669) } else { rgb(0x1B2434) })
            .hover(|s| s.bg(if accent { rgb(0x10B981) } else { rgb(0x273244) }))
            .text_color(rgb(0xF8FAFC))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(label)
    }

    /// The live button. It keeps its place: a calm grey "В эфире" while live (not pressable), a bright
    /// "К эфиру" when the viewer is behind the live edge (one press goes back to live).
    fn live_chip(
        &self,
        state: LiveButton,
        short: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let behind = state == LiveButton::Behind;
        let base = div()
            .h(self.u(46.0))
            .min_w(self.u(46.0))
            .px(if short { self.u(12.0) } else { self.u(16.0) })
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(if behind { rgb(0x059669) } else { rgb(0x161E2E) })
            .border_1()
            .border_color(if behind { rgb(0x34D399) } else { rgb(0x232E42) })
            .text_color(if behind { rgb(0xF8FAFC) } else { rgb(0x94A3B8) })
            .child(svg().data(icons::LIVE_DOT).size(self.u(18.0)).text_color(if behind {
                rgb(0xF8FAFC)
            } else {
                rgb(0x34D399)
            }))
            .when(!short, |d| {
                d.child(if behind { "К эфиру" } else { "В эфире" })
            });
        if behind {
            base.hover(|s| s.bg(rgb(0x10B981)))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, handler)
        } else {
            base
        }
    }

    /// Rewind/forward button with a word on it, so nobody has to guess what the arrow does.
    fn seek_btn(
        &self,
        icon_data: &'static [u8],
        label: String,
        dim: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(46.0))
            .min_w(self.u(46.0))
            .px_3()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .bg(rgb(0x1B2434))
            .hover(|s| s.bg(rgb(0x273244)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(
                svg()
                    .data(icon_data)
                    .size(self.u(18.0))
                    .text_color(if dim { rgb(0x64748B) } else { rgb(0xCBD5E1) }),
            )
            .when(!label.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_color(if dim { rgb(0x64748B) } else { rgb(0xE2E8F0) })
                        .child(label),
                )
            })
    }

    fn svg_circle_btn(
        &self,
        icon_data: &'static [u8],
        size_px: f32,
        icon_px: f32,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .w(self.u(size_px))
            .h(self.u(size_px))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2434) })
            .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(icon_px)).text_color(if active {
                rgb(0xFFFFFF)
            } else {
                rgb(0xCBD5E1)
            }))
    }

    pub(super) fn rail_tab(
        &self,
        label: &'static str,
        icon_data: &'static [u8],
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .w_full()
            .py(self.u(if self.last_win_h < 640.0 { 4.0 } else { 10.0 }))
            .rounded_xl()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .cursor_pointer()
            .bg(if active { rgb(0x1E3A8A) } else { rgb(0x0D1119) })
            .hover(|s| s.bg(if active { rgb(0x1E40AF) } else { rgb(0x161D29) }))
            .border_1()
            .border_color(if active { rgb(0x38BDF8) } else { rgb(0x0D1119) })
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(20.0)).text_color(if active {
                rgb(0x38BDF8)
            } else {
                rgb(0x64748B)
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if active { rgb(0xF8FAFC) } else { rgb(0xC0C8D2) })
                    .child(SharedString::from(label)),
            )
    }

    pub(super) fn pill_btn(
        &self,
        label: &'static str,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .px_3()
            .py_1p5()
            .rounded_lg()
            .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2332) })
            .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
            .border_1()
            .border_color(if active { rgb(0x38BDF8) } else { rgb(0x273244) })
            .text_color(if active { rgb(0xFFFFFF) } else { rgb(0xE2E8F0) })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(SharedString::from(label))
    }
}
