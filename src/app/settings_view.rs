use super::*;
use crate::theme;

/// Keys and what they do, most used first. No condition in brackets: short and in plain words.
const KEYS_HELP: [(&str, &str); 20] = [
    ("↑ ↓", "канал выше и ниже"),
    ("← →", "на 15 секунд назад или вперёд"),
    ("Пробел", "пауза и продолжение"),
    ("F", "на весь экран и обратно"),
    ("M", "выключить и включить звук"),
    ("Esc", "закрыть экран или выйти из полного экрана"),
    ("+ и −", "громче и тише"),
    ("E или End", "к прямому эфиру"),
    ("Enter", "показать или спрятать панель с названием канала"),
    ("I", "название канала при переключении: показывать или нет"),
    ("0–9", "набрать номер канала, затем Enter"),
    ("Backspace или B", "прошлый канал"),
    ("PageUp PageDown", "канал выше и ниже"),
    ("H", "главная"),
    ("G", "программа передач"),
    ("S", "добавить канал в избранное или убрать"),
    ("L", "найти текущий канал в списке (в полном экране — открыть каналы)"),
    ("C", "следующий список каналов"),
    ("R", "запас просмотра на этом канале: включить или выключить"),
    ("/", "поиск канала"),
];

/// "Каждые 6 часов", "Раз в день": how often the lists refresh by themselves.
fn auto_refresh_text(hours: u32) -> String {
    match hours {
        24 => "Раз в день".to_string(),
        72 => "Раз в 3 дня".to_string(),
        168 => "Раз в неделю".to_string(),
        1 => "Каждый час".to_string(),
        h => format!("Каждые {}", crate::home::duration_words(i64::from(h) * 3600)),
    }
}

impl IptiviApp {
    /// "Просмотр": size, switches, picture mode, hidden groups.
    fn render_viewing_card(&self, cx: &mut Context<Self>) -> gpui::Div {
        let weak = self.hwdec_mode == "no";
        // Many thrown-away frames on the channel now playing: the computer does not keep up.
        let stutters = !weak && self.mpv.as_ref().is_some_and(|m| m.dropped_frames() > 100);
        let slow_hint = self.mpv.as_ref().filter(|_| stutters).map(|m| {
            let (codec, decoder) = m.decode_info();
            crate::player::slow_picture_hint(&codec, &decoder, crate::player::low_memory())
        });
        let shown_groups = self
            .cached_groups
            .iter()
            .filter(|(g, _)| !self.hidden_groups.contains(g))
            .count();
        settings_card("Просмотр")
            .child(self.render_size_settings(cx))
            .child(self.switch_row(
                "Название канала на экране",
                "При переключении канала показывать его название и передачу поверх картинки",
                self.show_osd_on_switch,
                cx.listener(|this, _, _, cx| {
                    this.toggle_osd();
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().text_color(rgb(theme::TEXT_MUTED)).child("Если картинка тормозит"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(choice_btn("Как обычно", !weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("auto-copy");
                                cx.notify();
                            })))
                            .child(choice_btn("Полегче для старого компьютера", weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("no");
                                cx.notify();
                            }))),
                    )
                    .child(div().text_base().text_color(rgb(HINT)).child(
                        "«Полегче для старого компьютера» экономит память: нужно, если её меньше 3 ГБ. Зато видео тогда считает процессор, а не видеокарта, поэтому на обычном компьютере с хорошей видеокартой лучше оставить «Как обычно».",
                    ))
                    .when_some(slow_hint, |d, text| {
                        d.child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::WARN))
                                .child(format!("Сейчас картинка подтормаживает. {text}")),
                        )
                    }),
            )
            .when(!self.cached_groups.is_empty(), |d| {
                d.child(self.disclosure_row(
                    "Группы каналов",
                    format!(
                        "Показано {shown_groups} из {}. Уберите галочку, и группа пропадёт из списка каналов",
                        self.cached_groups.len()
                    ),
                    self.settings_groups_open,
                    cx.listener(|this, _, _, cx| {
                        this.settings_groups_open = !this.settings_groups_open;
                        cx.notify();
                    }),
                ))
                .when(self.settings_groups_open, |d| d.child(self.render_groups_list(cx)))
            })
    }

    /// "Обновление списков": automatic or by hand.
    fn render_refresh_card(&self, cx: &mut Context<Self>) -> gpui::Div {
        let auto = self.auto_refresh_hours != 0;
        settings_card("Обновление списков")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(choice_btn(
                        "Автоматически",
                        auto,
                        cx.listener(|t, _, _, cx| {
                            if t.auto_refresh_hours == 0 {
                                t.set_auto_refresh_hours(24);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(choice_btn(
                        "Вручную",
                        !auto,
                        cx.listener(|t, _, _, cx| {
                            t.set_auto_refresh_hours(0);
                            cx.notify();
                        }),
                    )),
            )
            .child(div().text_base().text_color(rgb(HINT)).child(if auto {
                format!(
                    "{} IPTiVi сам загрузит свежий список каналов и телепрограмму.",
                    auto_refresh_text(self.auto_refresh_hours)
                )
            } else {
                "Список сам не меняется. Чтобы обновить, нажмите «Изменить» у списка, затем «Сохранить и обновить»."
                    .to_string()
            }))
    }

    /// "Помощь": the keys and the report for the developers.
    fn render_help_card(&self, cx: &mut Context<Self>) -> gpui::Div {
        settings_card("Помощь")
            .child(self.disclosure_row(
                "Клавиши",
                "Какие кнопки клавиатуры что делают".to_string(),
                self.settings_keys_open,
                cx.listener(|this, _, _, cx| {
                    this.settings_keys_open = !this.settings_keys_open;
                    cx.notify();
                }),
            ))
            .when(self.settings_keys_open, |d| {
                d.children(KEYS_HELP.into_iter().map(|(key, what)| {
                    div()
                        .flex()
                        .gap_4()
                        .text_lg()
                        .child(
                            div()
                                .w(self.u(200.0))
                                .flex_shrink_0()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::TEXT))
                                .child(key),
                        )
                        .child(div().flex_1().min_w_0().text_color(rgb(HINT)).child(what))
                }))
            })
            .child(self.report_section(cx))
    }

    pub(super) fn render_settings_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form_shown = self.sources.is_empty() || self.editing_catalog.is_some() || self.add_form_open;
        let scroller = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .id("settings-scroll")
            .track_scroll(&self.settings_scroll)
            .overflow_y_scroll()
            .bg(rgb(theme::BG))
            .pl_8()
            .pb_8()
            .pr(self.u(64.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            // Child 0 is the lists card and child 1 the form: `begin_edit_catalog` scrolls to it.
            .child(self.render_catalogs_settings(cx))
            .when(form_shown, |d| d.child(self.render_catalog_form(cx)))
            .child(self.render_viewing_card(cx))
            .child(self.render_reserve_card(cx))
            .child(self.render_refresh_card(cx))
            .child(self.render_home_settings(cx))
            .child(self.render_help_card(cx));
        let back = self.bar_button("‹ Назад", Box::new(|t| t.close_settings()), cx);
        let bar = self.top_bar_back("Настройки", Some(back), Vec::new(), cx);
        let controls = self.scroll_controls(&self.settings_scroll, cx);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::BG))
            .child(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(scroller)
                    .child(controls),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_wording_is_plain_russian() {
        assert_eq!(auto_refresh_text(6), "Каждые 6\u{a0}часов");
        assert_eq!(auto_refresh_text(24), "Раз в день");
        assert_eq!(auto_refresh_text(1), "Каждый час");
        assert_eq!(auto_refresh_text(2), "Каждые 2\u{a0}часа");
    }

    #[test]
    fn keys_help_has_no_duplicates_and_no_field_line() {
        let mut keys: Vec<_> = KEYS_HELP.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), KEYS_HELP.len());
        assert!(KEYS_HELP.iter().all(|(k, _)| *k != "В поле"));
        assert_eq!(KEYS_HELP[0].0, "↑ ↓"); // the most used first
    }
}
