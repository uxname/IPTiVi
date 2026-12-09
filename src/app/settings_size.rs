//! Settings: interface size, "don't hide the panel", "less motion".

use super::*;
use crate::theme;

/// Name on the button and the multiplier it sets (normal, large, very large).
pub(super) const SIZE_PRESETS: [(&str, f32); 3] = [("Обычный", 1.0), ("Крупный", 1.35), ("Очень крупный", 1.7)];

/// Which preset the saved multiplier is (a value in between counts as the nearest one).
pub(super) fn chosen_preset(user: f32) -> usize {
    let mut best = 0;
    for (i, (_, v)) in SIZE_PRESETS.iter().enumerate() {
        if (user - v).abs() < (user - SIZE_PRESETS[best].1).abs() {
            best = i;
        }
    }
    best
}

impl IptiviApp {
    /// Size of the interface (three big buttons) and the two switches that help to see and to follow the screen.
    pub(super) fn render_size_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let chosen = chosen_preset(self.user_scale());
        let mut buttons = div().flex().flex_wrap().gap_3();
        for (i, (label, value)) in SIZE_PRESETS.into_iter().enumerate() {
            buttons = buttons.child(choice_btn(
                label,
                i == chosen,
                cx.listener(move |this, _, _, cx| this.set_ui_scale(value, cx)),
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .text_color(rgb(theme::TEXT_MUTED))
                            .child("Размер интерфейса"),
                    )
                    .child(buttons)
                    .child(div().text_base().text_color(rgb(HINT)).child("Размер текста и кнопок"))
                    .when(self.scale_was_reduced(), |d| {
                        d.child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::WARN))
                                .child("Окно мало для такого размера: показан меньший."),
                        )
                    }),
            )
            .child(self.switch_row(
                "Не прятать панель управления",
                "Панель с кнопками остаётся на экране и не исчезает сама",
                self.keep_panel,
                cx.listener(|this, _, _, cx| {
                    let on = !this.keep_panel;
                    this.set_keep_panel(on, cx);
                }),
            ))
            .child(self.switch_row(
                "Меньше движения",
                "Не крутить значок загрузки и не двигать длинные названия",
                self.reduce_motion,
                cx.listener(|this, _, _, cx| {
                    let on = !this.reduce_motion;
                    this.set_reduce_motion(on, cx);
                }),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_scale_picks_the_nearest_button() {
        assert_eq!(chosen_preset(1.0), 0);
        assert_eq!(chosen_preset(1.35), 1);
        assert_eq!(chosen_preset(1.7), 2);
        assert_eq!(chosen_preset(1.2), 1);
        assert_eq!(chosen_preset(2.0), 2);
    }
}
