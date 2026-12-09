//! Settings: the form for adding a list of channels by hand or changing one.

use super::*;
use crate::theme;

impl IptiviApp {
    /// A link field. The cross inside clears it (44 px to hit); `paste` adds the one "Вставить" button
    /// (the middle mouse button and Ctrl+V paste too).
    fn link_field(
        &self,
        label: &'static str,
        which: FocusedInput,
        placeholder: &'static str,
        paste: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.focused_input == which;
        let has_text = self.field_ref(&which).is_some_and(|s| !s.is_empty());
        let (w_paste, w_clear) = (which.clone(), which.clone());
        let cross = div()
            .w(self.u(44.0))
            .h(self.u(44.0))
            .mr_1()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_2xl()
            .text_color(rgb(theme::TEXT_MUTED))
            .hover(|s| s.bg(rgb(theme::RAISED)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.focus_input(w_clear.clone());
                    this.clear_focused();
                    cx.notify();
                }),
            )
            .child("×");
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_lg().text_color(rgb(theme::TEXT_MUTED)).child(label))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w(self.u(280.0))
                            .min_h(self.u(56.0))
                            .flex()
                            .items_center()
                            .rounded_xl()
                            .bg(rgb(theme::BG))
                            .border_2()
                            .border_color(if focused {
                                rgb(theme::LIVE)
                            } else {
                                rgb(theme::LINE_CONTROL)
                            })
                            .child(
                                self.field_mouse(which.clone(), cx)
                                    .flex_1()
                                    .min_w_0()
                                    .px_4()
                                    .py_3()
                                    .text_lg()
                                    .overflow_hidden()
                                    .cursor_text()
                                    .child(self.text_field(
                                        &which,
                                        placeholder,
                                        rgb(theme::TEXT),
                                        rgb(theme::TEXT_DIM),
                                    )),
                            )
                            .when(has_text, |d| d.child(cross)),
                    )
                    .when(paste, |d| {
                        d.child(big_btn(
                            "Вставить",
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.focus_input(w_paste.clone());
                                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                                    this.paste_into_focused(&text);
                                }
                                cx.notify();
                            }),
                        ))
                    }),
            )
            .into_any_element()
    }

    /// The line above the form: loading, a result, or an error (colour and a plain sentence).
    fn form_notice(&self) -> gpui::AnyElement {
        if self.import_in_progress.load(Ordering::SeqCst) {
            return self.loading_banner();
        }
        let notice = self.settings_notice.clone().unwrap_or_default();
        let good =
            notice.starts_with("Готово") || notice.starts_with("Добавлено") || notice.starts_with("Автообновление");
        div()
            .text_lg()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(if good {
                rgb(theme::OK_TEXT)
            } else {
                rgb(theme::ERROR_TEXT)
            })
            .child(notice)
            .into_any_element()
    }

    /// "Provider gave a login and a password?": a blue text link that unfolds the second way to fill the form.
    fn render_xtream_block(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().child(
                    div()
                        .min_h(self.u(44.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_lg()
                        .text_color(rgb(theme::LIVE))
                        .underline()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.xtream_open = !this.xtream_open;
                                cx.notify();
                            }),
                        )
                        .child(if self.xtream_open {
                            "Скрыть вход по логину и паролю ▲"
                        } else {
                            "Провайдер дал логин и пароль? ▼"
                        }),
                ),
            )
            .when(self.xtream_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_4()
                        .rounded_xl()
                        .bg(rgb(theme::RAISED))
                        .child(
                            div()
                                .text_base()
                                .text_color(rgb(HINT))
                                .child("Заполните, если провайдер дал логин и пароль вместо ссылки:"),
                        )
                        .child(self.link_field(
                            "Ссылка на сервер",
                            FocusedInput::XtreamServer,
                            "Например: http://tv.example.com:8080",
                            false,
                            cx,
                        ))
                        .child(self.link_field("Логин", FocusedInput::XtreamUser, "Логин от провайдера", false, cx))
                        .child(self.link_field("Пароль", FocusedInput::XtreamPass, "Пароль от провайдера", false, cx))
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
            .into_any_element()
    }

    /// The buttons under the form: save, cancel, delete (two presses).
    fn render_form_buttons(&self, cx: &mut Context<Self>) -> gpui::Div {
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
                let confirm = matches!(self.pending_delete, Some((pid, until)) if pid == id && until >= Self::now_ts());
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
                    .when(confirm, |b| {
                        b.bg(rgb(theme::ERROR_FILL)).hover(|s| s.bg(rgb(theme::ERROR_FILL)))
                    }),
                )
            })
    }

    /// The card for adding a list by hand or changing one.
    pub(super) fn render_catalog_form(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let loading = self.import_in_progress.load(Ordering::SeqCst);
        settings_card(if self.editing_catalog.is_some() {
            "Изменить список каналов"
        } else {
            "Ввести ссылку вручную"
        })
        .when(loading || self.settings_notice.is_some(), |d| {
            d.child(self.form_notice())
        })
        .child(self.link_field(
            "Ссылка на список каналов (или путь к файлу)",
            FocusedInput::M3uInput,
            "Нажмите сюда и вставьте ссылку (Ctrl+V)",
            true,
            cx,
        ))
        .child(self.link_field(
            "Ссылка на телепрограмму (необязательно)",
            FocusedInput::XmltvInput,
            "Обычно не нужна: телепрограмма приходит вместе со списком",
            false,
            cx,
        ))
        .child(self.link_field(
            "Название списка (необязательно)",
            FocusedInput::CatalogName,
            "Например: Дом",
            false,
            cx,
        ))
        .child(self.render_xtream_block(cx))
        .child(self.render_form_buttons(cx))
        .when(!self.status_msg.is_empty(), |d| {
            d.child(div().text_base().text_color(rgb(HINT)).child(self.status_msg.clone()))
        })
        .into_any_element()
    }
}
