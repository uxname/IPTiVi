use super::*;
use crate::theme as t;

impl IptiviApp {
    /// Opens the guide on today, scrolled to what is on air now (also after "Вчера" was left open earlier).
    pub(super) fn open_guide(&mut self) {
        self.epg_offset_hours = 0;
        self.refresh_epg_window();
        self.active_view = ActiveView::EpgGrid;
    }

    /// The programme the guide shows in its card: the one clicked, else the one on air.
    fn epg_inspected(&self, ch: &Channel) -> Option<EpgProgram> {
        self.inspected_epg
            .as_ref()
            .filter(|(id, _, _, _)| *id == ch.id)
            .map(|(_, _, p, _)| p.clone())
            .or_else(|| self.current_and_next(ch).0.cloned())
            .or_else(|| self.channel_epg.first().cloned())
    }

    /// Guide card: time, title, description and the "С начала" / "В эфир" buttons.
    pub(super) fn render_epg_card(&self, selected: Option<&Channel>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(ch) = selected else {
            return div().into_any_element();
        };
        let expanded = self.epg_is_expanded();
        let card = div()
            .flex_1()
            .min_w_0()
            .when(!expanded, |d| d.h_full())
            .p_4()
            .rounded_xl()
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(rgb(t::LINE_SOFT))
            .flex()
            .flex_col()
            .gap_1p5()
            .overflow_hidden();
        let Some(prog) = self.epg_inspected(ch) else {
            return card
                .justify_center()
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(CAPTION))
                        .child("Для этого канала нет телепрограммы."),
                )
                .into_any_element();
        };
        let now = Self::now_ts();
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let (p_start, p_end) = (prog.start_ts + shift, prog.end_ts + shift);
        let is_live = p_start <= now && p_end > now;
        let is_past = p_end <= now;
        let ch_id = ch.id;
        let can_restart =
            (is_live && ch.has_archive()) || (is_past && build_catchup_url_at(ch, &prog, 0, now).is_some());
        // "В эфир" only when the live picture of this programme is not what is on screen already.
        let show_live = is_live && (self.selected_channel_id != Some(ch_id) || self.is_playing_archive || self.paused);
        let note = if is_past && !can_restart {
            Some("Архив этой передачи недоступен".to_string())
        } else if is_live && !ch.has_archive() {
            Some("Нет архива: назад перематывать нельзя".to_string())
        } else if p_start > now {
            Some(format!("Начнётся в {}", Self::format_hhmm(p_start)))
        } else {
            None
        };
        let desc = if prog.description.is_empty() {
            "Описания нет.".to_string()
        } else {
            prog.description.clone()
        };
        let prog_restart = prog.clone();
        // Description: as many whole lines as fit (at most 4); a longer text opens in place of the list.
        let k = self.ui_k;
        let win_w = self.last_win_w;
        let sidebar_w = self.sidebar_px(win_w);
        let (video_w, video_h) = Self::epg_video_size(win_w, self.last_win_h, sidebar_w, k);
        let text_w = if expanded {
            win_w - sidebar_w - 64.0 * k - 2.0
        } else {
            win_w - sidebar_w - video_w - 56.0 * k - 2.0
        };
        let has_buttons = can_restart || show_live;
        let desc_total = est_lines(prog.description.chars().count(), 8.8 * k, text_w);
        let desc_lines = if expanded {
            if self.last_win_h >= 700.0 { 4 } else { 2 }
        } else {
            let title_lines = est_lines(prog.title.chars().count(), 12.0 * k, text_w).min(2);
            let used = 35.0 * k
                + title_lines as f32 * 38.0 * k
                + note.as_ref().map_or(0.0, |n| {
                    est_lines(n.chars().count(), 7.7 * k, text_w) as f32 * 23.0 * k + 6.0 * k
                })
                + if has_buttons { 50.0 * k } else { 0.0 };
            let inner_h = video_h - 56.0 * k - 2.0;
            let fit = |h: f32| ((h / (26.0 * k)).floor().max(0.0) as usize).min(4);
            let all = fit(inner_h - used);
            // A longer text also needs the row with "Читать полностью".
            if desc_total > all {
                fit(inner_h - used - 34.0 * k)
            } else {
                all
            }
        };
        let desc_more = desc_total > desc_lines;
        let prog_id = prog.id;
        let desc_open = self.epg_desc_open == Some(prog_id);
        card.child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(t::LIVE))
                        .child(format!("{} – {}", Self::format_hhmm(p_start), Self::format_hhmm(p_end))),
                )
                // Left out when the card is too narrow for it (a big interface scale): it would be cut off.
                .when(text_w >= 230.0 * k, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_base()
                            .text_color(rgb(CAPTION))
                            .child(format!("{}\u{a0}мин", ((p_end - p_start) / 60).max(1))),
                    )
                })
                // The full channel name (the list on the left may cut a long one).
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_base()
                        .text_color(rgb(CAPTION))
                        .child(format!("· {}", ch.name)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .overflow_hidden()
                .line_clamp(2)
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(t::TEXT))
                .child(prog.title.clone()),
        )
        .when(desc_lines > 0, |d| {
            // The box may shrink (never the title, the note or the buttons): a wrong guess of the line count
            // then costs half a line of the description, not the buttons at the bottom.
            d.child(
                div()
                    .min_h_0()
                    .overflow_hidden()
                    .line_clamp(desc_lines)
                    .text_ellipsis()
                    .text_base()
                    .text_color(rgb(CAPTION))
                    .when(desc_more, |d| {
                        d.cursor_pointer().hover(|s| s.text_color(rgb(t::TEXT))).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_epg_description(prog_id);
                                cx.notify();
                            }),
                        )
                    })
                    .child(desc),
            )
        })
        // Its own row under the text: a time row is too narrow for it on a big screen.
        .when(desc_more || desc_open, |d| {
            d.child(
                div().flex_shrink_0().flex().child(
                    div()
                        .ml(self.u(-8.0))
                        .px_2()
                        .py_0p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(t::RAISED_HOVER)))
                        .whitespace_nowrap()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(t::LIVE))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_epg_description(prog_id);
                                cx.notify();
                            }),
                        )
                        .child(if desc_open {
                            "Свернуть описание"
                        } else {
                            "Читать полностью ›"
                        }),
                ),
            )
        })
        // Keeps the note and the buttons at the bottom of the card.
        .when(!expanded, |d| d.child(div().flex_1().min_h_0()))
        .when_some(note, |d, n| {
            d.child(div().flex_shrink_0().text_sm().text_color(rgb(CAPTION)).child(n))
        })
        .when(can_restart || show_live, |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(can_restart, |d| {
                        d.child(self.strip_btn(
                            "С начала",
                            Some(icons::REWIND_15),
                            !show_live,
                            cx.listener(move |this, _, _, cx| {
                                if is_live && !this.is_playing_archive {
                                    // Same as the old "С начала передачи" of the player bar.
                                    this.restart_programme();
                                } else {
                                    this.start_archive_by_id(ch_id, &prog_restart, 0);
                                }
                                this.epg_offset_hours = 0;
                                this.active_view = ActiveView::Player;
                                cx.notify();
                            }),
                        ))
                    })
                    .when(show_live, |d| {
                        d.child(self.strip_btn(
                            "В эфир",
                            Some(icons::PLAY),
                            true,
                            cx.listener(move |this, _, _, cx| {
                                this.tune_channel_by_id(ch_id);
                                this.epg_offset_hours = 0;
                                this.active_view = ActiveView::Player;
                                cx.notify();
                            }),
                        ))
                    }),
            )
        })
        .into_any_element()
    }

    /// Open / close the full description of a programme (it replaces the guide list).
    fn toggle_epg_description(&mut self, prog_id: i64) {
        if self.epg_desc_open == Some(prog_id) {
            self.epg_desc_open = None;
        } else {
            self.epg_desc_open = Some(prog_id);
            self.epg_desc_scroll.set_offset(gpui::Point::default());
        }
    }

    /// Full description of the inspected programme, in place of the guide list; buttons scroll it.
    fn render_epg_description_sheet(&self, prog: &EpgProgram, cx: &mut Context<Self>) -> gpui::AnyElement {
        let prog_id = prog.id;
        div()
            .flex_1()
            .min_h_0()
            .p_4()
            .rounded_xl()
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(rgb(t::LINE_SOFT))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .line_clamp(2)
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(prog.title.clone()),
                    )
                    .child(self.strip_btn(
                        "Свернуть описание",
                        Some(icons::CLOSE),
                        true,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_epg_description(prog_id);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pr(self.u(52.0))
                    .child(
                        div()
                            .id("epg-description-full")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.epg_desc_scroll)
                            .text_lg()
                            .text_color(rgb(t::TEXT_MUTED))
                            .child(prog.description.clone()),
                    )
                    .child(self.scroll_controls(&self.epg_desc_scroll, cx)),
            )
            .into_any_element()
    }

    /// 44 px high button of the guide (days, close, card actions); `active` = blue main action.
    fn strip_btn(
        &self,
        label: impl Into<SharedString>,
        icon_data: Option<&'static [u8]>,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(44.0))
            .flex_shrink_0()
            .px_3()
            .rounded_lg()
            .flex()
            .items_center()
            .gap_2()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(if active { rgb(t::ACTION) } else { rgb(t::RAISED) })
            .hover(|s| {
                s.bg(if active {
                    rgb(t::ACTION_HOVER)
                } else {
                    rgb(t::RAISED_HOVER)
                })
            })
            .border_1()
            .border_color(if active { rgb(t::LIVE) } else { rgb(t::LINE_SOFT) })
            .text_color(if active { rgb(0xFFFFFF) } else { rgb(t::TEXT_MUTED) })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .when_some(icon_data, |d, i| {
                d.child(svg().data(i).size(self.u(18.0)).text_color(if active {
                    rgb(0xFFFFFF)
                } else {
                    rgb(t::TEXT_MUTED)
                }))
            })
            .child(label.into())
    }

    pub(super) fn render_epg_grid(
        &self,
        selected: Option<&Channel>,
        win_w: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let now = Self::now_ts();
        let Some(ch) = selected else {
            return div()
                .flex_1()
                .h_full()
                .bg(rgb(t::BG))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(t::TEXT_MUTED))
                        .child("Выберите канал слева, чтобы посмотреть его телепрограмму."),
                )
                .into_any_element();
        };

        let ch_owned = ch.clone();
        let shift_secs = (ch.tvg_shift_hours as i64) * 3600;
        let expanded = self.epg_is_expanded();
        let inspector_prog = self.epg_inspected(ch);
        let _ = win_w;
        // Room for the row of day tabs, in scale-1 pixels: the date joins the tabs only when it fits.
        let room = (self.last_win_w - self.sidebar_px(self.last_win_w)) / self.ui_k - 32.0;
        let with_date = room >= 1000.0;
        // Rows in a narrow pane: the time takes only its own width and a quiet "Скоро" / "Прошла" is left out.
        let narrow = room < 520.0;
        let today = Local::now().date_naive();

        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t::BG))
            .px_4()
            .pt_1()
            .pb_3()
            .gap_2()
            .child(
                // Day switcher, "whole guide" and close: one row of 44 px buttons (wraps in a narrow window).
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .children([(-2i64, "Позавчера"), (-1, "Вчера"), (0, "Сегодня"), (1, "Завтра")].map(|(off, word)| {
                        self.strip_btn(
                            day_tab_label(word, today + chrono::Duration::days(off), with_date),
                            None,
                            self.epg_offset_hours == off,
                            cx.listener(move |this, _, _, cx| {
                                this.epg_offset_hours = off;
                                this.refresh_channel_epg();
                                cx.notify();
                            }),
                        )
                    }))
                    .child(div().flex_1())
                    // "Во всё окно" and "Закрыть" travel as a pair: if the row wraps, they wrap together
                    // (never "Закрыть" alone on a second line); in a narrow column "Во всё окно" is left out.
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap_2()
                            .when(self.last_win_w >= 1000.0 && room >= 760.0, |d| {
                                d.child(self.strip_btn(
                                    if self.epg_expanded { "Показать видео" } else { "Во всё окно" },
                                    Some(icons::GUIDE),
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.epg_expanded = !this.epg_expanded;
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(self.strip_btn(
                                "Закрыть",
                                Some(icons::CLOSE),
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.epg_offset_hours = 0;
                                    this.epg_desc_open = None;
                                    this.active_view = ActiveView::Player;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            // Without the video the card sits above the list.
            .when(expanded, |d| d.child(div().flex_shrink_0().flex().child(self.render_epg_card(Some(ch), cx))))
            .child(if let Some(p) = inspector_prog.as_ref().filter(|p| self.epg_desc_open == Some(p.id)) {
                self.render_epg_description_sheet(p, cx)
            } else if self.channel_epg.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_base()
                    .text_color(rgb(CAPTION))
                    .child("Для этого канала нет телепрограммы на этот день. Ссылку на телепрограмму можно добавить в настройках.")
                    .into_any_element()
            } else {
                let count = self.channel_epg.len();
                let inspected_id = inspector_prog.as_ref().map(|p| p.id);
                let epg_base = self.epg_scroll_handle.0.borrow().base_handle.clone();
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .pr(self.u(52.0))
                    .child(
                        uniform_list(
                            "channel-epg-scroll",
                            count,
                            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                                range
                                    .map(|i| {
                                        let p = &this.channel_epg[i];
                                        let p_start = p.start_ts + shift_secs;
                                        let p_end = p.end_ts + shift_secs;
                                        let is_live = p_start <= now && p_end > now;
                                        let is_past = p_end <= now;
                                        let is_selected = inspected_id == Some(p.id);
                                        let has_arch = is_past
                                            && build_catchup_url(&ch_owned, p, now).is_some();
                                        let dur_mins = ((p_end - p_start) / 60).max(1);
                                        let time_str = format!(
                                            "{} – {}",
                                            Self::format_hhmm(p_start),
                                            Self::format_hhmm(p_end)
                                        );
                                        let prog_clone = p.clone();
                                        let ch_name_clone = ch_owned.name.clone();
                                        let ch_id = ch_owned.id;
                                        let arch_url_0 = if has_arch {
                                            build_catchup_url(&ch_owned, p, now)
                                        } else {
                                            None
                                        };
                                        let live_pct = if is_live {
                                            let dur = (p_end - p_start).max(1);
                                            let el = (now - p_start).clamp(0, dur);
                                            (el as f32 / dur as f32).clamp(0.03, 1.0)
                                        } else {
                                            0.0
                                        };

                                        div()
                                            .h(this.u(if this.epg_tall_rows() { 76.0 } else { 58.0 }))
                                            .pb_1p5()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .px_3p5()
                                                    .rounded_xl()
                                                    .cursor_pointer()
                                                    .bg(if is_selected {
                                                        rgb(t::RAISED_HOVER)
                                                    } else if is_live {
                                                        rgb(t::RAISED)
                                                    } else {
                                                        rgb(t::SURFACE)
                                                    })
                                                    .hover(|s| s.bg(rgb(t::RAISED_HOVER)))
                                                    .border_1()
                                                    .border_color(if is_selected || is_live {
                                                        rgb(t::LIVE)
                                                    } else {
                                                        rgb(t::LINE_SOFT)
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                                                            this.inspected_epg = Some((
                                                                ch_id,
                                                                ch_name_clone.clone(),
                                                                prog_clone.clone(),
                                                                arch_url_0.clone(),
                                                            ));
                                                            // The first click starts playback (no second click needed).
                                                            let leave = this.epg_is_expanded();
                                                            if arch_url_0.is_some() {
                                                                this.start_archive_by_id(ch_id, &prog_clone, 0);
                                                            } else if is_live {
                                                                this.tune_channel_by_id(ch_id);
                                                            } else if is_past {
                                                                this.show_hint("У этой передачи нет архива");
                                                            } else {
                                                                this.show_hint("Эта передача ещё не началась");
                                                            }
                                                            if leave && (arch_url_0.is_some() || is_live) {
                                                                this.epg_offset_hours = 0;
                                                                this.active_view = ActiveView::Player;
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .when(!narrow, |d| d.w(this.u(150.0)))
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .flex_col()
                                                            .child(
                                                                div()
                                                                    .text_lg()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .whitespace_nowrap()
                                                                    .text_color(if is_live {
                                                                        rgb(t::LIVE)
                                                                    } else {
                                                                        rgb(t::TEXT)
                                                                    })
                                                                    .child(time_str),
                                                            )
                                                            .when(this.epg_tall_rows(), |d| {
                                                                d.child(
                                                                    div()
                                                                        .text_sm()
                                                                        .text_color(rgb(CAPTION))
                                                                        .child(format!("{dur_mins}\u{a0}мин")),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_1()
                                                            .child(
                                                                div()
                                                                    .overflow_hidden()
                                                                    .when(this.epg_tall_rows(), |d| d.line_clamp(2))
                                                                    .when(!this.epg_tall_rows(), |d| d.whitespace_nowrap().text_ellipsis())
                                                                    .text_base()
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .child(p.title.clone()),
                                                            )
                                                            .when(is_live, |d| {
                                                                d.child(
                                                                    div()
                                                                        .h(this.u(4.0))
                                                                        .w_full()
                                                                        .rounded_full()
                                                                        .bg(rgb(t::BG))
                                                                        .child(
                                                                            div()
                                                                                .h_full()
                                                                                .w(relative(live_pct))
                                                                                .rounded_full()
                                                                                .bg(rgb(t::LIVE)),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .when(narrow && !is_live && !has_arch, |d| d.hidden())
                                                            .px_2p5()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .text_base()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .bg(if is_live {
                                                                rgb(t::ACTION)
                                                            } else if has_arch {
                                                                rgb(t::OK_FILL)
                                                            } else {
                                                                rgb(t::RAISED)
                                                            })
                                                            .text_color(if is_live || has_arch {
                                                                rgb(0xFFFFFF)
                                                            } else {
                                                                rgb(t::TEXT_DIM)
                                                            })
                                                            .child(if is_live {
                                                                "В эфире"
                                                            } else if has_arch {
                                                                "Архив"
                                                            } else if is_past {
                                                                "Прошла"
                                                            } else {
                                                                "Скоро"
                                                            }),
                                                    ),
                                            )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.epg_scroll_handle)
                        .size_full(),
                    )
                    .child(self.scroll_controls_rows(&epg_base, self.u(if self.epg_tall_rows() { 76.0 } else { 58.0 }).into(), cx))
                    .child({
                        // At the very end the list is not a whole number of rows from the top: a sliver of the
                        // row above would stick out under the day tabs. Cover it with the background.
                        let row_h = f32::from(self.u(if self.epg_tall_rows() { 76.0 } else { 58.0 }));
                        let (off, max) = (-f32::from(epg_base.offset().y), f32::from(epg_base.max_offset().y));
                        let rem = off % row_h;
                        let sliver = if max > 1.0 && off >= max - 1.0 && rem > 0.5 { row_h - rem } else { 0.0 };
                        div().absolute().top_0().left_0().right(self.u(52.0)).h(px(sliver)).bg(rgb(t::BG))
                    })
                    .into_any_element()
            })
            .into_any_element()
    }
}

/// "Сегодня" or, when there is room, "Сегодня, пт 8": the word and the day of the week with the date.
fn day_tab_label(word: &str, date: chrono::NaiveDate, with_date: bool) -> String {
    use chrono::{Datelike, Weekday};
    if !with_date {
        return word.to_string();
    }
    let day = match date.weekday() {
        Weekday::Mon => "пн",
        Weekday::Tue => "вт",
        Weekday::Wed => "ср",
        Weekday::Thu => "чт",
        Weekday::Fri => "пт",
        Weekday::Sat => "сб",
        Weekday::Sun => "вс",
    };
    format!("{word}, {day}\u{a0}{}", date.day())
}

#[cfg(test)]
mod tests {
    use super::day_tab_label;
    use chrono::NaiveDate;

    #[test]
    fn day_tab_has_the_date_only_when_it_fits() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap(); // a Friday
        assert_eq!(day_tab_label("Сегодня", d, false), "Сегодня");
        assert_eq!(day_tab_label("Сегодня", d, true), "Сегодня, пт\u{a0}4");
    }
}
