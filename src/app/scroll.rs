use super::*;
use crate::home;
use crate::theme as t;

/// Scrolls by whole rows of `pitch` px and lands exactly on a row top.
fn rows_by(h: &ScrollHandle, dy: f32, pitch: f32) {
    let max = f32::from(h.max_offset().y);
    let off = -f32::from(h.offset().y);
    let rows = (dy.abs() / pitch).floor().max(1.0);
    let target = if dy > 0.0 {
        ((off / pitch).floor() + rows) * pitch
    } else {
        ((off / pitch).ceil() - rows) * pitch
    };
    h.set_offset(gpui::point(px(0.0), px(-target.clamp(0.0, max))));
}

fn scroll_by(h: &ScrollHandle, dy: f32) {
    let max = f32::from(h.max_offset().y);
    let target = (-f32::from(h.offset().y) + dy).clamp(0.0, max);
    h.set_offset(gpui::point(px(0.0), px(-target)));
}

/// Scrolls by about `dy` but stops at the top of a child, so a shelf is never cut through its title.
fn snap_by(h: &ScrollHandle, dy: f32) {
    let top = f32::from(h.bounds().origin.y);
    let tops: Vec<f32> = (0..)
        .map_while(|i| h.bounds_for_item(i))
        .map(|b| f32::from(b.origin.y) - top)
        .collect();
    let off = -f32::from(h.offset().y);
    let max = f32::from(h.max_offset().y);
    let target = home::snap_scroll(&tops, off, dy.abs(), max, dy > 0.0);
    h.set_offset(gpui::point(px(0.0), px(-target)));
}

/// Moves the content so the bar's thumb is centred on the pointer.
fn scroll_to_pointer(h: &ScrollHandle, pointer_y: f32, track_h: f32, thumb_h: f32, above: f32) {
    let max = f32::from(h.max_offset().y);
    let top = f32::from(h.bounds().origin.y) + above;
    let span = (track_h - thumb_h).max(1.0);
    let frac = ((pointer_y - top - thumb_h / 2.0) / span).clamp(0.0, 1.0);
    h.set_offset(gpui::point(px(0.0), px(-frac * max)));
}

impl IptiviApp {
    /// Scroll controls that work with a mouse that only clicks (wheels are often unreliable):
    /// big up/down buttons and a bar that can be clicked and dragged. Put it inside a `relative`
    /// container next to the scrollable element that uses `handle`.
    pub(super) fn scroll_controls(&self, handle: &ScrollHandle, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.scroll_controls_snap(handle, false, cx)
    }

    /// Same, but with `snap` the arrows stop at the tops of the children (whole shelves).
    /// Only the snapping (home) controls grow with the interface scale: other screens reserve a
    /// fixed 52 px for them. shortcut: pass the scale explicitly once those screens scale their margin.
    pub(super) fn scroll_controls_snap(
        &self,
        handle: &ScrollHandle,
        snap: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.scroll_controls_with(handle, snap, 0.0, cx)
    }

    /// For lists of equal rows: the arrows move by whole rows (`pitch` px), so no row is cut in half.
    pub(super) fn scroll_controls_rows(
        &self,
        handle: &ScrollHandle,
        pitch: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.scroll_controls_with(handle, false, pitch, cx)
    }

    fn scroll_controls_with(
        &self,
        handle: &ScrollHandle,
        snap: bool,
        pitch: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let k = self.ui_k;
        let max_y = f32::from(handle.max_offset().y);
        let off_y = -f32::from(handle.offset().y);
        let view_h = f32::from(handle.bounds().size.height);
        if max_y <= 4.0 || view_h <= 0.0 {
            return div().into_any_element();
        }
        let button_h = 44.0 * k;
        // the column gap is `gap_2` (rem), so it follows the interface scale on every screen
        let gap = 8.0 * self.ui_k;
        // The lower button keeps clear of the window edge (a shaky pointer must not slip off the screen).
        let edge = 14.0 * k;
        let track_h = (view_h - 2.0 * button_h - 2.0 * gap - edge).max(40.0);
        let thumb_h = (track_h * view_h / (view_h + max_y)).clamp(36.0, track_h);
        let thumb_top = (off_y / max_y).clamp(0.0, 1.0) * (track_h - thumb_h).max(0.0);
        let page = (view_h * 0.8).max(200.0);

        let arrow = |label: &'static str, dy: f32, can: bool, cx: &mut Context<Self>| {
            let h = handle.clone();
            div()
                .w(px(button_h))
                .h(px(button_h))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_2xl()
                .font_weight(gpui::FontWeight::BOLD)
                // A button that cannot move now stays in its place, quieter (but still 3:1 against the panel).
                .bg(if can { rgb(t::RAISED_HOVER) } else { rgb(t::SURFACE) })
                .text_color(if can { rgb(t::TEXT) } else { rgb(t::DISABLED) })
                .when(can, |d| d.cursor_pointer().hover(|s| s.bg(rgb(t::RAISED))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        if pitch > 0.0 {
                            rows_by(&h, dy, pitch);
                        } else if snap {
                            snap_by(&h, dy);
                        } else {
                            scroll_by(&h, dy);
                        }
                        cx.notify();
                    }),
                )
                .child(label)
        };
        let (h_down, h_move) = (handle.clone(), handle.clone());
        // Track: click anywhere to jump there, press and drag to move (wide for a shaky mouse).
        let track = div()
            .w(px(28.0 * k))
            .h(px(track_h))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .hover(|s| s.bg(rgb(t::RAISED)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    scroll_to_pointer(&h_down, f32::from(ev.position.y), track_h, thumb_h, button_h + gap);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    scroll_to_pointer(&h_move, f32::from(ev.position.y), track_h, thumb_h, button_h + gap);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(14.0 * k))
                    .h_full()
                    .rounded_full()
                    .bg(rgb(t::RAISED))
                    .child(
                        div()
                            .absolute()
                            .top(px(thumb_top))
                            .w_full()
                            .h(px(thumb_h))
                            .rounded_full()
                            .bg(rgb(t::TEXT_DIM)),
                    ),
            );
        div()
            .absolute()
            .top_0()
            .right(px(4.0))
            .h(px(view_h))
            .pb(px(edge))
            .block_mouse_except_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(arrow("▲", -page, off_y > 4.0, cx))
            .child(track)
            .child(arrow("▼", page, off_y < max_y - 4.0, cx))
            .into_any_element()
    }
}
