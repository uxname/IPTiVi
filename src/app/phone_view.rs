//! "Set up from a phone" screen: a QR code and three plain steps. The server itself is `crate::phone_setup`.

use super::*;
use crate::phone_setup::PhoneSetup;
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
        match PhoneSetup::start() {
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
        self.open_home();
    }

    /// Takes links sent from the phone and starts loading. Returns true when something happened.
    pub(super) fn poll_phone_setup(&mut self) -> bool {
        let Some(r) = self.phone_setup.as_ref().and_then(|p| p.take_received()) else {
            return false;
        };
        self.phone_setup = None;
        self.phone_qr = None;
        self.m3u_input = r.m3u;
        self.xmltv_input = r.xmltv;
        self.open_home();
        self.start_import();
        true
    }

    pub(super) fn render_phone_setup(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let step = |n: &'static str, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .w(px(44.0))
                        .h(px(44.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(0x2563EB))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(n),
                )
                .child(div().text_xl().text_color(rgb(0xE2E8F0)).child(text))
        };

        let qr = match (&self.phone_qr, &self.phone_setup) {
            (Some(q), Some(_)) => {
                let w = q.width;
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(0xFFFFFF))
                    .flex()
                    .flex_col()
                    .children((0..w).map(|y| {
                        div().flex().children((0..w).map(move |x| {
                            div()
                                .w(px(CELL))
                                .h(px(CELL))
                                .bg(if q.dark[y * w + x] { rgb(0x000000) } else { rgb(0xFFFFFF) })
                        }))
                    }))
                    .into_any_element()
            }
            _ => div()
                .max_w(px(420.0))
                .text_xl()
                .text_color(rgb(0xFCA5A5))
                .child(
                    self.phone_error
                        .clone()
                        .unwrap_or_else(|| "Не удалось подготовить настройку с телефона".to_string()),
                )
                .into_any_element(),
        };
        let url = self.phone_setup.as_ref().map(|p| p.url.clone()).unwrap_or_default();
        let minutes_left = self.phone_setup.as_ref().map(|p| p.minutes_left()).unwrap_or(0);

        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_6()
            .p_8()
            .child(
                div()
                    .text_3xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Настройка с телефона"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_10()
                    .child(qr)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(step("1", "Подключите телефон к тому же Wi-Fi, что и телевизор"))
                            .child(step("2", "Наведите камеру телефона на код слева"))
                            .child(step("3", "Вставьте ссылку на список каналов от провайдера и нажмите «Отправить»")),
                    ),
            )
            .when(!url.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(div().text_xl().text_color(rgb(0xA8B5C7)).child("Если камера не читает код, откройте в телефоне этот адрес:"))
                        .child(div().text_2xl().font_weight(gpui::FontWeight::SEMIBOLD).text_color(rgb(0xE2E8F0)).child(url))
                        .child(
                            div()
                                .pt_2()
                                .text_lg()
                                .text_color(rgb(0x94A3B8))
                                .child(format!("Страница закроется сама через {} мин.", minutes_left)),
                        ),
                )
            })
            .child(
                div()
                    .px_8()
                    .py_3()
                    .rounded_full()
                    .bg(rgb(0x1B2434))
                    .hover(|s| s.bg(rgb(0x273244)))
                    .text_xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xE2E8F0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close_phone_setup();
                            cx.notify();
                        }),
                    )
                    .child("Отмена"),
            )
            .into_any_element()
    }
}
