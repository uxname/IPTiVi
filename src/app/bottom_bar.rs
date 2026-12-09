//! The player bar: a line of words, the timeline (`bar_timeline.rs`), and one row of buttons.
//! Buttons are neutral; blue is only for the open guide and the pause button, bright light blue only
//! for "К эфиру". The widths of the parts are budgeted in `bar_layout.rs`.

use super::bar_info::seek_label;
use super::bar_layout::{LIVE_W, SEEK_ICON_W, SEEK_W};
use super::*;
use crate::theme;

impl IptiviApp {
    pub(super) fn render_bottom_bar(
        &self,
        selected: Option<&Channel>,
        now_p: Option<&EpgProgram>,
        pct: u8,
        win_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tl = self.timeline(selected, now_p, pct);
        let live_state = seek::live_button(selected.is_some(), self.behind_live_secs());
        let (back_n, forward_n) = self.current_seek_amounts();
        let layout = BarLayout::for_width(
            win_w / self.ui_k,
            &BarWants {
                fullscreen_chip: self.fullscreen,
                other_chip: self.last_reconnecting || self.slow_wait(),
                prev_chip: self.prev_channel_id.is_some(),
                live: live_state,
                fav_button: selected.is_some(),
            },
        );
        let hint = self.render_hover_hint(&tl, win_w);
        div()
            .id("player-bar")
            .relative()
            .h(px(self.bar_h()))
            .w_full()
            .bg(rgb(theme::SURFACE))
            .border_t_1()
            .border_color(rgb(theme::LINE_SOFT))
            .flex()
            .flex_col()
            // The panel stays while the pointer is on it (see `trigger_auto_osd`).
            .on_hover(cx.listener(|t, hovered: &bool, _, cx| {
                t.bar_hovered = *hovered;
                t.trigger_auto_osd(8);
                cx.notify();
            }))
            .child(self.render_info_row(&tl))
            .child(self.render_scrub_row(&tl, win_w, cx))
            .child(
                // One row of buttons, centred.
                div()
                    .flex_1()
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(
                                layout.fullscreen_chip
                                    || layout.other_chip
                                    || layout.prev_chip
                                    || layout.live != LiveButton::Hidden,
                                |d| d.child(self.render_left_chips(&layout, cx)),
                            )
                            .child(self.render_transport(&layout, back_n, forward_n, cx))
                            .child(self.volume_control(layout.volume, cx))
                            .child(self.render_actions(&layout, selected, cx)),
                    ),
            )
            .when_some(hint, |d, h| d.child(h))
            .when_some(self.reserve_bar_notice(cx), |d, notice| d.child(notice))
    }

    /// Window toggle, other channel, previous channel and the live button, left of the transport.
    fn render_left_chips(&self, layout: &BarLayout, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .when(layout.fullscreen_chip, |d| {
                d.child(self.chip_btn(
                    "Выйти из полного экрана",
                    Some(icons::EXIT_FULLSCREEN),
                    false,
                    cx.listener(|t, _, window, cx| {
                        t.fullscreen = !t.fullscreen;
                        window.toggle_fullscreen();
                        t.trigger_auto_osd(5);
                        cx.notify();
                    }),
                ))
            })
            .when(layout.channels_chip, |d| {
                d.child(self.chip_btn(
                    "Каналы",
                    None,
                    false,
                    cx.listener(|t, _, _, cx| {
                        t.drawer_open = !t.drawer_open;
                        t.drawer_hover = false;
                        t.trigger_auto_osd(5);
                        cx.notify();
                    }),
                ))
            })
            .when(layout.other_chip, |d| {
                d.child(self.chip_btn(
                    "Другой канал",
                    None,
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
                    None,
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
    }

    /// Back, pause, forward in one rounded box. The two rewind slots never disappear: an
    /// unavailable one is dim and says why when pressed, so the pause button does not move.
    fn render_transport(
        &self,
        layout: &BarLayout,
        back_n: Option<i64>,
        forward_n: Option<i64>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let exact = self.seek_exact();
        let wide = layout.seek_labels;
        let back = self.seek_btn(
            icons::REWIND_15,
            if wide {
                seek_label("Назад", back_n, exact)
            } else {
                String::new()
            },
            wide,
            back_n.is_none(),
            cx.listener(move |t, _, _, cx| {
                match back_n {
                    Some(n) => t.seek_back(n),
                    None => t.refuse_seek(true),
                }
                cx.notify();
            }),
        );
        let forward = self.seek_btn(
            icons::FORWARD_15,
            if wide {
                seek_label("Вперёд", forward_n, exact)
            } else {
                String::new()
            },
            wide,
            forward_n.is_none(),
            cx.listener(move |t, _, _, cx| {
                match forward_n {
                    Some(n) => t.seek_forward(n),
                    None => t.refuse_seek(false),
                }
                cx.notify();
            }),
        );
        div()
            .px_1()
            .py_1()
            .rounded_full()
            .bg(rgb(theme::BG))
            .border_1()
            .border_color(rgb(theme::LINE_SOFT))
            .flex()
            .items_center()
            .gap_1()
            .child(back)
            .child(
                div()
                    .w(self.u(54.0))
                    .h(self.u(54.0))
                    .rounded_full()
                    .bg(rgb(theme::ACTION))
                    .hover(|s| s.bg(rgb(theme::ACTION_HOVER)))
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
            .child(forward)
    }

    /// Favourites, the guide and the full-screen button, right of the volume.
    fn render_actions(
        &self,
        layout: &BarLayout,
        selected: Option<&Channel>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let compact = !layout.guide_label;
        let guide_open = self.active_view == ActiveView::EpgGrid;
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .when(layout.fav_button, |d| {
                // Neutral button; the star is amber only when the channel is in the favourites.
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
                        .bg(rgb(theme::RAISED))
                        .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
                        .border_1()
                        .border_color(rgb(theme::LINE_SOFT))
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
                                .text_color(rgb(if fav { theme::FAV } else { theme::TEXT_MUTED })),
                        )
                        .when(layout.fav_label, |d| {
                            d.child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("Избранное"),
                            )
                        }),
                )
            })
            .child(
                // The guide ("Программа" is only the programme guide); blue only while it is open.
                div()
                    .h(self.u(46.0))
                    .px(self.u(if compact { 12.0 } else { 16.0 }))
                    .rounded_full()
                    .bg(rgb(if guide_open { theme::ACTION } else { theme::RAISED }))
                    .hover(|s| {
                        s.bg(rgb(if guide_open {
                            theme::ACTION_HOVER
                        } else {
                            theme::RAISED_HOVER
                        }))
                    })
                    .border_1()
                    .border_color(rgb(if guide_open { theme::ACTION } else { theme::LINE_SOFT }))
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
                                t.open_guide();
                                ActiveView::EpgGrid
                            };
                            cx.notify();
                        }),
                    )
                    .child(
                        svg()
                            .data(icons::GUIDE)
                            .size(self.u(18.0))
                            .text_color(rgb(if guide_open { 0xFFFFFF } else { theme::TEXT_MUTED })),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(if guide_open { 0xFFFFFF } else { theme::TEXT }))
                                .child("Программа"),
                        )
                    }),
            )
            .child(self.svg_circle_btn(
                icons::FULLSCREEN,
                46.0,
                20.0,
                cx.listener(|t, _, w, cx| {
                    t.fullscreen = !t.fullscreen;
                    w.toggle_fullscreen();
                    cx.notify();
                }),
            ))
    }

    /// Text button of the row (optionally with an icon).
    fn chip_btn(
        &self,
        label: &'static str,
        icon: Option<&'static [u8]>,
        accent: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(46.0))
            .px_4()
            .rounded_full()
            .flex()
            .items_center()
            .gap_2()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(rgb(if accent { theme::OK_FILL } else { theme::RAISED }))
            .border_1()
            .border_color(rgb(if accent { theme::OK_FILL } else { theme::LINE_SOFT }))
            .hover(|s| {
                if accent {
                    s.border_color(rgb(theme::OK_TEXT))
                } else {
                    s.bg(rgb(theme::RAISED_HOVER))
                }
            })
            .text_color(rgb(if accent { 0xFFFFFF } else { theme::TEXT }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .when_some(icon, |d, i| {
                d.child(svg().data(i).size(self.u(18.0)).text_color(rgb(theme::TEXT_MUTED)))
            })
            .child(label)
    }

    /// The live button. It keeps its place and its width: a calm grey "В эфире" while live (not
    /// pressable), a bright "К эфиру" when the viewer is behind the live edge (one press goes to live).
    fn live_chip(
        &self,
        state: LiveButton,
        short: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let behind = state == LiveButton::Behind;
        let (fill, text, dot) = if behind {
            (theme::LIVE, theme::BG, theme::BG)
        } else {
            (theme::SURFACE, theme::TEXT_DIM, theme::LIVE)
        };
        let base = div()
            .h(self.u(46.0))
            .w(self.u(if short { 46.0 } else { LIVE_W }))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(rgb(fill))
            .border_1()
            .border_color(rgb(if behind { theme::LIVE } else { theme::LINE_SOFT }))
            .text_color(rgb(text))
            .child(svg().data(icons::LIVE_DOT).size(self.u(18.0)).text_color(rgb(dot)))
            .when(!short, |d| {
                d.child(if behind { "К эфиру" } else { "В эфире" })
            });
        if behind {
            base.hover(|s| s.bg(rgb(theme::TEXT)))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, handler)
        } else {
            base
        }
    }

    /// Rewind/forward button; with words when there is room. `dim`: nothing to rewind now.
    fn seek_btn(
        &self,
        icon_data: &'static [u8],
        label: String,
        wide: bool,
        dim: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let color = if dim { theme::DISABLED } else { theme::TEXT };
        div()
            .h(self.u(46.0))
            .w(self.u(if wide { SEEK_W } else { SEEK_ICON_W }))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .hover(|s| s.bg(rgb(theme::RAISED)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(20.0)).text_color(rgb(color)))
            .when(!label.is_empty(), |d| {
                d.child(
                    div()
                        .text_base()
                        .whitespace_nowrap()
                        .text_color(rgb(color))
                        .child(label),
                )
            })
    }

    fn svg_circle_btn(
        &self,
        icon_data: &'static [u8],
        size_px: f32,
        icon_px: f32,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .w(self.u(size_px))
            .h(self.u(size_px))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(theme::RAISED))
            .border_1()
            .border_color(rgb(theme::LINE_SOFT))
            .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(
                svg()
                    .data(icon_data)
                    .size(self.u(icon_px))
                    .text_color(rgb(theme::TEXT_MUTED)),
            )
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
            .bg(rgb(if active { theme::RAISED } else { theme::SURFACE }))
            .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
            .border_1()
            .border_color(rgb(if active { theme::LIVE } else { theme::SURFACE }))
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(20.0)).text_color(rgb(if active {
                theme::LIVE
            } else {
                theme::TEXT_DIM
            })))
            .child(
                div()
                    .text_sm()
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(rgb(if active { theme::TEXT } else { theme::TEXT_MUTED }))
                    .child(SharedString::from(label)),
            )
    }

    pub(super) fn pill_btn(
        &self,
        label: impl Into<SharedString>,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .px_3()
            .py_1p5()
            .rounded_lg()
            .bg(rgb(if active { theme::ACTION } else { theme::RAISED }))
            .hover(|s| {
                s.bg(rgb(if active {
                    theme::ACTION_HOVER
                } else {
                    theme::RAISED_HOVER
                }))
            })
            .border_1()
            .border_color(rgb(if active { theme::LIVE } else { theme::LINE_SOFT }))
            .text_color(rgb(if active { 0xFFFFFF } else { theme::TEXT }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(label.into())
    }
}
