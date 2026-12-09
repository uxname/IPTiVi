use super::*;

/// Full screen: the channel list slides over the picture from the left edge.
/// The video window is cut on the left by the same width (`X11VideoSurface::set_bounds`).
impl IptiviApp {
    pub(super) fn drawer_layers(&self, win_w: f32, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        if !self.fullscreen || self.active_view != ActiveView::Player {
            return Vec::new();
        }
        if !self.drawer_open {
            // Mouse to the left part of the screen opens the list (the picture is click-through, so the
            // pointer reaches this strip); other ways in: the "Каналы" button of the bar, the L key.
            return vec![
                div()
                    .id("drawer-edge")
                    .absolute()
                    .top_0()
                    .bottom(px(if self.osd_visible { self.bar_h() } else { 0.0 }))
                    .left_0()
                    .w(self.u(40.0))
                    .on_mouse_move(cx.listener(|this, _ev: &gpui::MouseMoveEvent, _, cx| {
                        this.drawer_open = true;
                        this.drawer_hover = true;
                        cx.notify();
                    }))
                    .into_any_element(),
            ];
        }
        let w = Self::sidebar_width_for_window(win_w, self.ui_k);
        let bar = if self.osd_visible { self.bar_h() } else { 0.0 };
        vec![
            // A click anywhere on the picture closes the list.
            div()
                .id("drawer-backdrop")
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(w))
                .right_0()
                .on_mouse_move(cx.listener(|this, _ev: &gpui::MouseMoveEvent, _, cx| {
                    // Opened by the pointer: closes when the pointer goes back to the picture.
                    if this.drawer_hover {
                        this.drawer_open = false;
                        this.drawer_hover = false;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.drawer_open = false;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            div()
                .absolute()
                .top_0()
                .left_0()
                .bottom(px(bar))
                .w(px(w))
                .occlude()
                .child(self.render_sidebar(win_w, cx))
                .into_any_element(),
        ]
    }
}
