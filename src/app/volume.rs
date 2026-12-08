//! Volume control of the player bar: speaker (sound off/on), "−", ten clickable steps, "+".
//! Everything works by plain clicks: a mouse wheel is not reliable on the target machines.

use super::*;

const STEP: i64 = 5;

impl IptiviApp {
    /// Sets the level (0..=100) and switches the sound on if it was off.
    pub(super) fn set_volume_level(&mut self, level: i64) {
        if self.muted {
            self.toggle_mute();
        }
        self.adjust_volume(level.clamp(0, 100) - self.volume);
    }

    pub(super) fn volume_control(&self, wide: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let muted = self.muted;
        let vol = if muted { 0 } else { self.volume };
        let current = self.volume;
        let round = |label: &'static str, delta: i64, cx: &mut Context<Self>| {
            div()
                .w(self.u(38.0))
                .h(self.u(38.0))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(0xF8FAFC))
                .bg(rgb(0x232E42))
                .hover(|s| s.bg(rgb(0x334155)))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |t, _, _, cx| {
                        t.set_volume_level(current + delta);
                        cx.notify();
                    }),
                )
                .child(label)
        };
        div()
            .h(self.u(46.0))
            .px_1()
            .flex_shrink_0()
            .rounded_full()
            .bg(if muted { rgb(0x4C1D1D) } else { rgb(0x161E2E) })
            .border_1()
            .border_color(rgb(0x232E42))
            .flex()
            .items_center()
            .gap_1()
            .child(
                // Speaker: sound off / on.
                div()
                    .w(self.u(38.0))
                    .h(self.u(38.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|s| s.bg(rgb(0x273244)))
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
                            .size(self.u(20.0))
                            .text_color(if muted { rgb(0xFCA5A5) } else { rgb(0x38BDF8) }),
                    ),
            )
            .child(round("−", -STEP, cx))
            .when(wide, |d| {
                // Ten steps, rising like on a television: a click sets that level.
                d.child(div().flex().items_end().gap(self.u(3.0)).children((1..=10i64).map(|i| {
                    let on = vol >= i * 10 - 4;
                    div()
                        .id(("vol-step", i as usize))
                        .w(self.u(11.0))
                        .h(self.u(12.0 + 2.5 * i as f32))
                        .rounded_sm()
                        .bg(if on { rgb(0x38BDF8) } else { rgb(0x334155) })
                        .hover(|s| s.bg(rgb(0x7DD3FC)))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |t, _, _, cx| {
                                t.set_volume_level(i * 10);
                                cx.notify();
                            }),
                        )
                })))
            })
            .child(
                div()
                    .min_w(self.u(54.0))
                    .flex()
                    .justify_center()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("{vol}%")),
            )
            .child(round("+", STEP, cx))
            .into_any_element()
    }
}
