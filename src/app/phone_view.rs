//! "Set up from a phone" screen: a QR code and three plain steps. The server itself is `crate::phone_setup`.

use super::*;
use crate::phone_setup::PhoneSetup;
use crate::theme as t;
use qrcode::{Color, QrCode};

const CELL: f32 = 9.0;

/// QR modules: width and row-major dark/light flags.
pub(super) struct QrGrid {
    width: usize,
    dark: Vec<bool>,
}

impl QrGrid {
    fn new(text: &str) -> Option<Self> {
        let code = QrCode::new(text.as_bytes()).ok()?;
        Some(Self {
            width: code.width(),
            dark: code.to_colors().into_iter().map(|c| c == Color::Dark).collect(),
        })
    }
}

impl IptiviApp {
    pub(super) fn open_phone_setup(&mut self) {
        self.phone_error = None;
        self.phone_received = false;
        match PhoneSetup::start(self.sources.iter().map(|s| (s.id, s.name.clone())).collect()) {
            Ok(ps) => {
                self.phone_qr = QrGrid::new(&ps.url);
                self.phone_setup = Some(ps);
            }
            Err(e) => {
                self.phone_qr = None;
                self.phone_setup = None;
                self.phone_error = Some(e);
            }
        }
        self.active_view = ActiveView::Phone;
    }

    /// Closing stops the server at once (it must exist only while this screen is open).
    pub(super) fn close_phone_setup(&mut self) {
        self.phone_setup = None;
        self.phone_qr = None;
        self.phone_received = false;
        self.open_home();
    }

    /// Takes links sent from the phone and starts loading. Returns true when something happened.
    /// The screen stays open and shows the loading, then "Список добавлен" or what went wrong.
    pub(super) fn poll_phone_setup(&mut self) -> bool {
        let Some(r) = self.phone_setup.as_ref().and_then(|p| p.take_received()) else {
            return false;
        };
        self.phone_setup = None;
        self.phone_qr = None;
        self.phone_received = true;
        self.catalog_name_input = r.name;
        self.editing_catalog = r.target;
        self.m3u_input = r.m3u;
        self.xmltv_input = r.xmltv;
        self.home_notice = None;
        self.start_import();
        // A refusal ("already added", "a load is running") must be visible on this screen.
        if !self.import_in_progress.load(std::sync::atomic::Ordering::SeqCst) {
            self.home_notice = self.settings_notice.clone();
        }
        true
    }

    /// After a link came from the phone: loading, then the result with one clear button.
    fn render_phone_result(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let loading = self.import_in_progress.load(std::sync::atomic::Ordering::SeqCst);
        let notice = self.home_notice.clone().unwrap_or_default();
        let ok = notice.starts_with(super::IMPORT_OK);
        let (mark, mark_bg, title, text) = if loading {
            (
                "",
                rgb(t::ACTION_HOVER),
                "Ссылка получена",
                format!("{}\nЭто может занять минуту.", self.import_status_text()),
            )
        } else if ok {
            (
                "✓",
                rgb(t::OK_FILL),
                "Список добавлен",
                notice.trim_start_matches(super::IMPORT_OK).trim().to_string(),
            )
        } else {
            ("!", rgb(t::ERROR_FILL), "Не получилось", notice)
        };
        div()
            .w_full()
            .max_w(self.u(760.0))
            .p_10()
            .rounded_2xl()
            .bg(rgb(t::SURFACE))
            .border_1()
            .border_color(rgb(t::LINE_SOFT))
            .flex()
            .flex_col()
            .items_center()
            .gap_5()
            .child(
                div()
                    .w(self.u(96.0))
                    .h(self.u(96.0))
                    .rounded_full()
                    .bg(mark_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(self.u(48.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(if loading {
                        self.spinner("phone-spinner", 56.0, rgb(0xFFFFFF))
                    } else {
                        div().child(mark).into_any_element()
                    }),
            )
            .child(div().text_3xl().font_weight(gpui::FontWeight::BOLD).child(title))
            .child(div().text_xl().text_center().text_color(rgb(HINT)).child(text))
            .when(!loading, |d| {
                d.child(
                    div()
                        .pt_2()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_4()
                        .when(ok, |d| {
                            d.child(
                                big_btn(
                                    "Готово",
                                    true,
                                    cx.listener(|this, _, _, cx| {
                                        this.close_phone_setup();
                                        cx.notify();
                                    }),
                                )
                                .min_w(self.u(240.0)),
                            )
                        })
                        .when(!ok, |d| {
                            d.child(big_btn(
                                "Попробовать снова",
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.open_phone_setup();
                                    cx.notify();
                                }),
                            ))
                        }),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_phone_setup(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // The QR code must never shrink below what a phone camera reads, nor leave the window:
        // its size follows the window, and the text next to it wraps.
        // Width classes in scale-1 pixels, so a 1920x1080 TV gets the 1280x720 layout, only bigger.
        let base_w = self.last_win_w / self.ui_k;
        let wide = base_w >= 1600.0;
        let small = base_w < 1100.0;
        // Whole pixels: fractional modules leave hairlines between them.
        let cell = ((if wide {
            12.0
        } else if small {
            7.0
        } else {
            CELL
        }) * self.ui_k)
            .round();
        let step = move |n: &'static str, text: &'static str| {
            div()
                .min_w_0()
                .flex()
                .items_start()
                .gap_4()
                .child(
                    div()
                        .w(self.u(48.0))
                        .h(self.u(48.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(t::ACTION))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(n),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // The first line of the text stands level with the middle of the number.
                        .when(wide, |d| d.text_2xl().pt_2())
                        .when(!wide, |d| d.text_xl().pt_2p5())
                        .text_color(rgb(t::TEXT))
                        .child(text),
                )
        };

        let url = self.phone_setup.as_ref().map(|p| p.url.clone()).unwrap_or_default();
        let minutes_left = self.phone_setup.as_ref().map(|p| p.minutes_left()).unwrap_or(0);
        let alive = self.phone_setup.as_ref().is_some_and(|p| p.is_alive());

        let content = if self.phone_received {
            self.render_phone_result(cx)
        } else if let (Some(q), Some(_)) = (&self.phone_qr, &self.phone_setup) {
            let w = q.width;
            let qr = div()
                .flex_shrink_0()
                .p_4()
                .rounded_xl()
                .bg(rgb(0xFFFFFF))
                .flex()
                .flex_col()
                .children((0..w).map(|y| {
                    div().flex().children((0..w).map(move |x| {
                        div().w(px(cell)).h(px(cell)).flex_shrink_0().bg(if q.dark[y * w + x] {
                            rgb(0x000000)
                        } else {
                            rgb(0xFFFFFF)
                        })
                    }))
                }));
            // Everything right of the code is aligned to one left edge.
            let text = div()
                .flex_1()
                .min_w_0()
                .max_w(self.u(680.0))
                .flex()
                .flex_col()
                .gap_5()
                .child(step("1", "Подключите телефон к тому же Wi-Fi, что и этот компьютер"))
                .child(step("2", "Наведите камеру телефона на код слева"))
                .child(step("3", "Вставьте ссылку от провайдера и нажмите «Отправить»"))
                .child(
                    div()
                        .pt_4()
                        .border_t_1()
                        .border_color(rgb(t::LINE_SOFT))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_base().text_color(rgb(HINT)).child("Если камера не читает код, наберите в телефоне:"))
                        // One step smaller than the steps: the code and the steps stay the main thing.
                        .child(
                            div()
                                .when(wide, |d| d.text_xl())
                                .when(!wide, |d| d.text_lg())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(HINT))
                                .child(url),
                        ),
                )
                .child(div().text_lg().text_color(if alive { rgb(HINT) } else { rgb(t::ERROR_TEXT) }).child(if alive {
                    format!("Код работает ещё {minutes_left}\u{a0}мин. Так можно добавить новый список или обновить старый.")
                } else {
                    "Время вышло: код больше не работает.".to_string()
                }))
                .when(!alive, |d| {
                    d.child(div().flex().child(big_btn("Показать новый код", true, cx.listener(|this, _, _, cx| {
                        this.open_phone_setup();
                        cx.notify();
                    }))))
                });
            div()
                .w_full()
                .max_w(self.u(1400.0))
                .min_w_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_10()
                .child(qr)
                .child(text)
                .into_any_element()
        } else {
            div()
                .max_w(self.u(640.0))
                .flex()
                .flex_col()
                .items_center()
                .gap_5()
                .child(
                    div().text_xl().text_center().text_color(rgb(t::ERROR_TEXT)).child(
                        self.phone_error
                            .clone()
                            .unwrap_or_else(|| "Не удалось подготовить настройку с телефона".to_string()),
                    ),
                )
                .child(big_btn(
                    "Попробовать снова",
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.open_phone_setup();
                        cx.notify();
                    }),
                ))
                .into_any_element()
        };

        let back = self.bar_button("‹ Назад", Box::new(|t| t.close_phone_setup()), cx);
        let bar = self.top_bar_back("Добавить с телефона", Some(back), Vec::new(), cx);
        let body = div()
            .id("phone-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .when(!small, |d| d.justify_center())
            .px_8()
            .py_6()
            .child(content);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(t::BG))
            .child(bar)
            .child(body)
            .into_any_element()
    }
}
