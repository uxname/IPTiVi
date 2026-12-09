//! Volume control of the player bar: speaker (sound off/on), "−", one slider, "+" and the number.
//! Everything works by plain clicks (a click or a drag on the slider sets the level): a mouse wheel is
//! not reliable on the target machines. The keys are +, − and M.

use super::bar_layout::{VOL_BTN, VOL_TEXT_W, VolumeSize};
use super::*;
use crate::theme;
use std::cell::Cell;
use std::rc::Rc;

const STEP: i64 = 5;
/// Free room at both ends of the slider for the half of the thumb (interface pixels).
const INSET: f32 = 12.0;
const TRACK_H: f32 = 8.0;
const THUMB: f32 = 24.0;

/// Level 0..=100 (in steps of 5) for a pointer at `x` over a slider that starts at `left` and is
/// `width` wide, with `inset` of free room at each end.
fn level_at(x: f32, left: f32, width: f32, inset: f32) -> i64 {
    let frac = ((x - left - inset) / (width - 2.0 * inset).max(1.0)).clamp(0.0, 1.0);
    ((frac * 20.0).round() as i64) * STEP
}

impl IptiviApp {
    /// Sets the level (0..=100) and switches the sound on if it was off.
    pub(super) fn set_volume_level(&mut self, level: i64) {
        if self.muted {
            self.toggle_mute();
        }
        self.adjust_volume(level.clamp(0, 100) - self.volume);
    }

    /// A round 44 px button of the volume box.
    fn volume_round(&self, label: &'static str, delta: i64, current: i64, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(self.u(VOL_BTN))
            .h(self.u(VOL_BTN))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_xl()
            .font_weight(gpui::FontWeight::BOLD)
            .text_color(rgb(theme::TEXT))
            .bg(rgb(theme::RAISED))
            .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |t, _, _, cx| {
                    t.set_volume_level(current + delta);
                    cx.notify();
                }),
            )
            .child(label)
    }

    /// The slider: a track 8 px thick inside a click zone 44 px high.
    fn volume_slider(&self, size: VolumeSize, vol: i64, cx: &mut Context<Self>) -> impl IntoElement {
        let (k, width) = (self.ui_k, size.slider_w());
        let area = Rc::new(Cell::new(gpui::Bounds::<gpui::Pixels>::default()));
        let (on_down, on_move, measured) = (area.clone(), area.clone(), area);
        let apply = move |t: &mut Self, x: gpui::Pixels, area: &Cell<gpui::Bounds<gpui::Pixels>>| {
            let b = area.get();
            t.set_volume_level(level_at(
                f32::from(x),
                f32::from(b.origin.x),
                f32::from(b.size.width),
                INSET * k,
            ));
        };
        let frac = (vol as f32 / 100.0).clamp(0.0, 1.0);
        div()
            .id("vol-slider")
            .relative()
            .flex_shrink_0()
            .w(self.u(width))
            .h(self.u(VOL_BTN))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |t, ev: &gpui::MouseDownEvent, _, cx| {
                    apply(t, ev.position.x, &on_down);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |t, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    apply(t, ev.position.x, &on_move);
                    cx.notify();
                }
            }))
            .child(
                gpui::canvas(move |b, _, _| measured.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                // The track and the thumb live inside the free room at both ends.
                div()
                    .relative()
                    .size_full()
                    .px(self.u(INSET))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(self.u(TRACK_H))
                            .rounded_full()
                            .bg(rgb(theme::TRACK))
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left_0()
                                    .w(relative(frac))
                                    .bg(rgb(theme::TEXT)),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(self.u((VOL_BTN - THUMB) / 2.0))
                            .left(self.u(INSET))
                            .w(self.u(width - 2.0 * INSET))
                            .h(self.u(THUMB))
                            .child(
                                div()
                                    .absolute()
                                    .left(relative(frac))
                                    .ml(px(-THUMB / 2.0 * k))
                                    .w(self.u(THUMB))
                                    .h(self.u(THUMB))
                                    .rounded_full()
                                    .bg(rgb(theme::TEXT))
                                    .border_2()
                                    .border_color(rgb(theme::BG)),
                            ),
                    ),
            )
    }

    pub(super) fn volume_control(&self, size: VolumeSize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = self.muted;
        let vol = if muted { 0 } else { self.volume };
        let current = self.volume;
        div()
            .h(self.u(VOL_BTN + 6.0))
            .px_1()
            .flex_shrink_0()
            .rounded_full()
            .bg(rgb(theme::BG))
            .border_1()
            .border_color(rgb(theme::LINE_SOFT))
            .flex()
            .items_center()
            .gap_1()
            .child(
                // Speaker: sound off / on (orange while it is off: the picture plays without sound).
                div()
                    .w(self.u(VOL_BTN))
                    .h(self.u(VOL_BTN))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(theme::RAISED))
                    .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|t, _, _, cx| {
                            t.toggle_mute();
                            cx.notify();
                        }),
                    )
                    .child(
                        svg()
                            .data(if muted { icons::VOL_MUTE } else { icons::VOL_HIGH })
                            .size(self.u(22.0))
                            .text_color(rgb(if muted { theme::PAUSE } else { theme::TEXT_MUTED })),
                    ),
            )
            .when(size.plus_minus(), |d| {
                d.child(self.volume_round("−", -STEP, current, cx))
            })
            .child(self.volume_slider(size, vol, cx))
            .when(size.plus_minus(), |d| {
                d.child(self.volume_round("+", STEP, current, cx))
            })
            .child(
                div()
                    .w(self.u(VOL_TEXT_W))
                    .flex_shrink_0()
                    .flex()
                    .justify_center()
                    .whitespace_nowrap()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::TEXT))
                    .child(format!("{vol}%")),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::level_at;

    #[test]
    fn the_slider_maps_the_pointer_to_steps_of_five_and_stops_at_the_ends() {
        // a slider at x = 100, 140 wide, 12 free at each end: the track runs 112..228
        assert_eq!(level_at(112.0, 100.0, 140.0, 12.0), 0);
        assert_eq!(level_at(228.0, 100.0, 140.0, 12.0), 100);
        assert_eq!(level_at(170.0, 100.0, 140.0, 12.0), 50);
        assert_eq!(level_at(0.0, 100.0, 140.0, 12.0), 0); // dragged past the end
        assert_eq!(level_at(900.0, 100.0, 140.0, 12.0), 100);
        assert_eq!(level_at(171.0, 100.0, 140.0, 12.0) % 5, 0);
    }
}
