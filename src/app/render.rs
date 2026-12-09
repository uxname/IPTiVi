use super::*;

impl Render for IptiviApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.pending_raise) {
            window.activate();
            cx.activate(true);
        }
        self.last_win_w = f32::from(window.viewport_size().width);
        self.last_win_h = f32::from(window.viewport_size().height);
        self.ui_k = scale::ui_k_for(self.last_win_w, self.last_win_h, self.user_scale());
        window.set_rem_size(px(16.0 * self.ui_k));
        self.fullscreen = window.is_fullscreen();
        if self.was_fullscreen && !self.fullscreen {
            self.drawer_open = false;
        }
        self.was_fullscreen = self.fullscreen;
        self.window_active = window.is_window_active();
        self.sync_cursor();
        self.sync_video_bounds(window);
        self.sync_captions(window);

        let selected_id = self.selected_channel_id;
        let selected_channel = selected_id.and_then(|id| self.channels.iter().find(|c| c.id == id));

        let (now_prog, _, prog_pct) = selected_channel
            .map(|ch| self.current_and_next(ch))
            .unwrap_or((None, None, 0));

        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        let (epg_video_w, epg_video_h) = Self::epg_video_size(win_w, win_h, self.sidebar_px(win_w), self.ui_k);

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(crate::theme::BG))
            .text_color(rgb(crate::theme::TEXT))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .when(
                        !self.fullscreen
                            && self.sidebar_visible
                            && !matches!(
                                self.active_view,
                                ActiveView::Home | ActiveView::Phone | ActiveView::Settings
                            ),
                        |root| root.child(self.render_sidebar(win_w, cx)),
                    )
                    .child(match self.active_view {
                        ActiveView::Home => self.render_home(cx),
                        ActiveView::Phone => self.render_phone_setup(cx),
                        ActiveView::Player => self.render_video_stage(selected_channel, cx),
                        ActiveView::EpgGrid => div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(!self.epg_is_expanded(), |d| {
                                // Top row: the video (same box as sync_video_bounds) and the programme card.
                                d.child(
                                    div()
                                        .h(px(epg_video_h))
                                        .w_full()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .child(
                                            div()
                                                .w(px(epg_video_w))
                                                .h_full()
                                                .flex_shrink_0()
                                                .flex()
                                                .child(self.render_video_stage(selected_channel, cx)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .p_3()
                                                .flex()
                                                .child(self.render_epg_card(selected_channel, cx)),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .child(self.render_epg_grid(selected_channel, win_w, cx)),
                            )
                            .into_any_element(),
                        ActiveView::Settings => self.render_settings_view(cx),
                    }),
            )
            .when_some(
                (!matches!(
                    self.active_view,
                    ActiveView::Home | ActiveView::Phone | ActiveView::Settings
                ) && !(self.active_view == ActiveView::EpgGrid && self.epg_is_expanded())
                    && (!self.fullscreen || self.osd_visible))
                    .then(|| {
                        self.render_bottom_bar(selected_channel, now_prog, prog_pct, win_w, cx)
                            .into_any_element()
                    }),
                |root, bar| {
                    let overlay = self.fullscreen;
                    root.child(
                        div()
                            .w_full()
                            .when(overlay, |d| d.absolute().bottom_0().left_0().occlude())
                            .on_mouse_move(cx.listener(move |this, _ev: &gpui::MouseMoveEvent, _, cx| {
                                // Keep the controls while the pointer is on them.
                                if overlay && this.last_osd_mouse_at.elapsed() >= Duration::from_millis(700) {
                                    this.last_osd_mouse_at = std::time::Instant::now();
                                    this.trigger_auto_osd(4);
                                    cx.notify();
                                }
                            }))
                            .child(bar),
                    )
                },
            )
            .children(self.drawer_layers(win_w, cx))
            .when_some(self.undo_bar(cx), |r, b| r.child(b))
            .when_some(self.offline_bar(), |r, b| r.child(b))
            .when(self.intro_visible(), |r| r.child(self.intro_overlay(cx)))
    }
}

impl IptiviApp {
    fn render_video_stage(&self, selected: Option<&Channel>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let info = if let Some(ch) = selected {
            if self.x11_surface.is_some() {
                String::new()
            } else {
                format!("Воспроизведение в окне mpv: {}", ch.name)
            }
        } else {
            "Выберите канал слева или нажмите ⚙ внизу, чтобы добавить список каналов.".to_string()
        };

        div()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(rgb(0x05070A))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    if event.click_count >= 2 {
                        this.fullscreen = !this.fullscreen;
                        window.toggle_fullscreen();
                        this.trigger_auto_osd(5);
                    } else {
                        this.trigger_auto_osd(4);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, _ev: &gpui::MouseMoveEvent, _, cx| {
                if !this.osd_visible || this.last_osd_mouse_at.elapsed() >= Duration::from_millis(700) {
                    this.last_osd_mouse_at = std::time::Instant::now();
                    this.trigger_auto_osd(4);
                    cx.notify();
                }
            }))
            .when(!info.is_empty(), |d| {
                d.child(
                    div()
                        .max_w_full()
                        .px_6()
                        .py_4()
                        .rounded_xl()
                        .bg(rgb(crate::theme::SURFACE))
                        .border_1()
                        .border_color(rgb(crate::theme::LINE_SOFT))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(crate::theme::TEXT))
                                .child("IPTiVi — готов к работе"),
                        )
                        .child(div().text_sm().text_color(rgb(crate::theme::TEXT_MUTED)).child(info)),
                )
            })
            .into_any_element()
    }
}
