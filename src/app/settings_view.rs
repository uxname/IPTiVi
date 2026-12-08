use super::*;

impl IptiviApp {
    pub(super) fn render_settings_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form_shown = self.sources.is_empty() || self.editing_catalog.is_some() || self.add_form_open;
        let weak = self.hwdec_mode == "no";
        // Many thrown-away frames on the channel now playing: the computer does not keep up.
        let stutters = !weak && self.mpv.as_ref().is_some_and(|m| m.dropped_frames() > 100);
        let shown_groups = self
            .cached_groups
            .iter()
            .filter(|(g, _)| !self.hidden_groups.contains(g))
            .count();
        let auto = self.auto_refresh_hours != 0;
        let auto_text = match self.auto_refresh_hours {
            6 => "Каждые 6 часов".to_string(),
            24 => "Раз в день".to_string(),
            72 => "Раз в 3 дня".to_string(),
            168 => "Раз в неделю".to_string(),
            h => format!("Каждые {h} ч."),
        };

        let viewing = settings_card("Просмотр")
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
                    .child(div().text_lg().text_color(rgb(0xE2E8F0)).child("Режим картинки"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(choice_btn("Обычный", !weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("auto-copy");
                                cx.notify();
                            })))
                            .child(choice_btn("Экономный", weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("no");
                                cx.notify();
                            }))),
                    )
                    .child(div().text_base().text_color(rgb(HINT)).child(
                        "Если картинка тормозит или дёргается — выберите «Экономный». Он бережёт память старого компьютера.",
                    ))
                    .when(stutters, |d| {
                        d.child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xFBBF24))
                                .child("Сейчас картинка подтормаживает. Попробуйте «Экономный»."),
                        )
                    }),
            )
            .when(!self.cached_groups.is_empty(), |d| {
                d.child(self.disclosure_row(
                    "Группы каналов",
                    format!("Показано {shown_groups} из {}. Лишние группы можно спрятать", self.cached_groups.len()),
                    self.settings_groups_open,
                    cx.listener(|this, _, _, cx| {
                        this.settings_groups_open = !this.settings_groups_open;
                        cx.notify();
                    }),
                ))
                .when(self.settings_groups_open, |d| d.child(self.render_groups_list(cx)))
            });

        let refresh = settings_card("Обновление списка каналов")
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
                format!("{auto_text} плеер сам загрузит свежий список каналов и телепрограмму.")
            } else {
                "Список сам не меняется. Чтобы обновить, нажмите «Изменить» у списка, затем «Сохранить и обновить»."
                    .to_string()
            }));

        let keys = settings_card("Помощь")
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
                d.children(
                    [
                        ("↑ ↓", "следующий и предыдущий канал"),
                        ("0–9", "набрать номер канала"),
                        ("←", "назад на 15 секунд (в эфире нужен архив у канала)"),
                        ("→", "вперёд на 15 секунд (только в записи, в будущее нельзя)"),
                        ("Пробел", "пауза; во время паузы можно перемотать назад"),
                        ("E или End", "вернуться к прямому эфиру (если вы позади эфира)"),
                        ("F", "на весь экран и обратно"),
                        ("M", "выключить и включить звук"),
                        (
                            "R",
                            "запас просмотра при плохом интернете: включить или выключить на этом канале",
                        ),
                        ("+ и −", "громче и тише"),
                        ("G", "программа передач"),
                        ("S", "добавить текущий канал в избранное или убрать"),
                        ("L", "найти текущий канал в списке"),
                        ("C", "следующий список каналов"),
                        ("B", "вернуться на прошлый канал"),
                        ("/", "поиск канала"),
                        ("В поле", "← → Home End Delete — править текст в поле"),
                        ("Esc", "закрыть экран или выйти из полного экрана"),
                    ]
                    .into_iter()
                    .map(|(key, what)| {
                        div()
                            .flex()
                            .gap_4()
                            .text_lg()
                            .child(
                                div()
                                    .w(self.u(90.0))
                                    .flex_shrink_0()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xF8FAFC))
                                    .child(key),
                            )
                            .child(div().flex_1().min_w_0().text_color(rgb(HINT)).child(what))
                    }),
                )
            })
            .child(self.report_section(cx));

        let scroller = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .id("settings-scroll")
            .track_scroll(&self.settings_scroll)
            .overflow_y_scroll()
            .bg(rgb(0x0B0E14))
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
            .child(viewing)
            .child(self.render_reserve_card(cx))
            .child(refresh)
            .child(self.render_home_settings(cx))
            .child(keys);
        let close = self.bar_button("Назад", Box::new(|t| t.close_settings()), cx);
        let bar = self.top_bar("Настройки", vec![close], cx);
        let controls = self.scroll_controls(&self.settings_scroll, cx);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0B0E14))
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

    /// A link field with big "paste" and "clear" buttons; the middle mouse button pastes too.
    fn link_field(
        &self,
        label: &'static str,
        which: FocusedInput,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.focused_input == which;
        let (w3, w4) = (which.clone(), which.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_lg().text_color(rgb(0xE2E8F0)).child(label))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
                    .child(
                        self.field_mouse(which.clone(), cx)
                            .flex_1()
                            .min_w(self.u(280.0))
                            .min_h(self.u(56.0))
                            .px_4()
                            .py_3()
                            .rounded_xl()
                            .bg(rgb(0x0B0E14))
                            .border_2()
                            .border_color(if focused { rgb(0x38BDF8) } else { rgb(0x334155) })
                            .text_lg()
                            .overflow_hidden()
                            .cursor_text()
                            .child(self.text_field(&which, placeholder, rgb(0xF8FAFC), rgb(0xA8B5C7))),
                    )
                    .child(big_btn(
                        "Вставить",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.focus_input(w3.clone());
                            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                                this.paste_into_focused(&text);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(big_btn(
                        "Очистить поле",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.focus_input(w4.clone());
                            this.clear_focused();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    /// The card for adding a list by hand or changing one.
    fn render_catalog_form(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let loading = self.import_in_progress.load(Ordering::SeqCst);
        settings_card(if self.editing_catalog.is_some() {
            "Изменить список каналов"
        } else {
            "Ввести ссылку вручную"
        })
        .when(loading || self.settings_notice.is_some(), |d| {
            d.child(if loading {
                self.loading_banner()
            } else {
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(
                        if self.settings_notice.as_deref().is_some_and(|n| {
                            n.starts_with("Готово") || n.starts_with("Добавлено") || n.starts_with("Автообновление")
                        }) {
                            rgb(0x86EFAC)
                        } else {
                            rgb(0xFCA5A5)
                        },
                    )
                    .child(self.settings_notice.clone().unwrap_or_default())
                    .into_any_element()
            })
        })
        .child(self.link_field(
            "Ссылка на список каналов (или путь к файлу)",
            FocusedInput::M3uInput,
            "Нажмите сюда и вставьте ссылку (Ctrl+V)",
            cx,
        ))
        .child(self.link_field(
            "Ссылка на телепрограмму (необязательно)",
            FocusedInput::XmltvInput,
            "Обычно не нужна: программа приходит вместе со списком",
            cx,
        ))
        .child(self.link_field(
            "Название списка (необязательно)",
            FocusedInput::CatalogName,
            "Например: Дом",
            cx,
        ))
        .child(div().flex().child(big_btn(
            if self.xtream_open {
                "Скрыть вход по логину и паролю"
            } else {
                "Провайдер дал логин и пароль?"
            },
            false,
            cx.listener(|this, _, _, cx| {
                this.xtream_open = !this.xtream_open;
                cx.notify();
            }),
        )))
        .when(self.xtream_open, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(0x161D29))
                    .child(
                        div()
                            .text_base()
                            .text_color(rgb(HINT))
                            .child("Заполните, если провайдер дал логин и пароль вместо ссылки:"),
                    )
                    .child(self.link_field(
                        "Адрес сервера",
                        FocusedInput::XtreamServer,
                        "Например: http://tv.example.com:8080",
                        cx,
                    ))
                    .child(self.link_field("Логин", FocusedInput::XtreamUser, "Логин от провайдера", cx))
                    .child(self.link_field("Пароль", FocusedInput::XtreamPass, "Пароль от провайдера", cx))
                    .child(div().flex().child(big_btn(
                        "Войти по логину и паролю",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.apply_xtream_login();
                            cx.notify();
                        }),
                    ))),
            )
        })
        .child(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(big_btn(
                    if self.editing_catalog.is_some() {
                        "Сохранить и обновить"
                    } else {
                        "Добавить и загрузить"
                    },
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.focused_input = FocusedInput::None;
                        this.start_import();
                        cx.notify();
                    }),
                ))
                .when(!self.sources.is_empty(), |d| {
                    d.child(big_btn(
                        "Отмена",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.add_form_open = false;
                            this.cancel_edit_catalog();
                            cx.notify();
                        }),
                    ))
                })
                .when_some(self.editing_catalog, |d, id| {
                    let confirm =
                        matches!(self.pending_delete, Some((pid, until)) if pid == id && until >= Self::now_ts());
                    d.child(
                        big_btn(
                            if confirm {
                                "Нажмите ещё раз, чтобы удалить"
                            } else {
                                "Удалить список"
                            },
                            confirm,
                            cx.listener(move |this, _, _, cx| {
                                this.request_delete_catalog(id);
                                cx.notify();
                            }),
                        )
                        .when(confirm, |b| b.bg(rgb(0xB91C1C)).hover(|s| s.bg(rgb(0xDC2626)))),
                    )
                }),
        )
        .when(!self.status_msg.is_empty(), |d| {
            d.child(div().text_base().text_color(rgb(HINT)).child(self.status_msg.clone()))
        })
        .into_any_element()
    }
}
