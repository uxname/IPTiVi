//! Shared look of the full-page screens (home, settings): the same top bar everywhere, with the
//! app name, the title, the clock and the open catalog, so every screen feels like one app.

use super::*;

impl IptiviApp {
    /// App name and icon (top left on every screen).
    pub(super) fn brand(&self, big: bool) -> gpui::AnyElement {
        let (icon, text) = if big { (34.0, 30.0) } else { (22.0, 16.0) };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .text_color(rgb(0xF8FAFC))
            .child(svg().data(icons::TV).size(px(icon)).text_color(rgb(0xF8FAFC)))
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_size(px(text))
                    .child("TV"),
            )
            .into_any_element()
    }

    /// "Каталог: имя · тип": always shows which catalog is open; a click switches to the next one
    /// (or opens the settings when there is only one).
    pub(super) fn catalog_chip(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // With a single catalog the chip would only repeat a name nobody needs.
        let Some(src) = self.active_catalog_info().filter(|_| self.sources.len() > 1) else {
            return div().into_any_element();
        };
        let several = self.sources.len() > 1;
        div()
            .min_w_0()
            .px_4()
            .py_1p5()
            .rounded_full()
            .flex()
            .items_center()
            .gap_2()
            .bg(rgb(0x1B2434))
            .border_1()
            .border_color(rgb(0x273244))
            .hover(|s| s.bg(rgb(0x273244)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if several {
                        this.cycle_catalog();
                    } else {
                        this.settings_return = this.active_view.clone();
                        this.active_view = ActiveView::Settings;
                    }
                    cx.notify();
                }),
            )
            .child(div().text_base().text_color(rgb(0x94A3B8)).child("Каталог:"))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xF8FAFC))
                    .child(Self::catalog_title(src)),
            )
            .when(several, |d| d.child(div().text_base().text_color(rgb(0x7DD3FC)).child("⇄")))
            .into_any_element()
    }

    pub(super) fn bar_button(
        &self,
        label: &'static str,
        handler: Box<dyn Fn(&mut Self)>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .px_5()
            .py_2p5()
            .rounded_full()
            .whitespace_nowrap()
            .bg(rgb(0x1B2434))
            .hover(|s| s.bg(rgb(0x273244)))
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(0xE2E8F0))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    handler(this);
                    cx.notify();
                }),
            )
            .child(label)
            .into_any_element()
    }

    /// The top bar of a full-page screen. `right` are its buttons.
    pub(super) fn top_bar(
        &self,
        title: &'static str,
        right: Vec<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let clock = Local::now().format("%H:%M").to_string();
        div()
            .w_full()
            .px_8()
            .pt_6()
            .pb_4()
            .flex()
            .items_center()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_6()
                    .child(self.brand(true))
                    .child(div().w(px(2.0)).h(px(34.0)).bg(rgb(0x273244)))
                    .child(
                        div()
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .text_3xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_2xl()
                            .text_color(rgb(0x94A3B8))
                            .child(clock),
                    )
                    .child(self.catalog_chip(cx)),
            )
            .child(div().flex().flex_shrink_0().gap_3().children(right))
            .into_any_element()
    }

    /// A one-line text field whose long text wraps instead of being cut off, with paste and clear buttons.
    pub(super) fn input_field(
        &self,
        value: &str,
        placeholder: &'static str,
        which: FocusedInput,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.focused_input == which;
        let (w1, w2, w3) = (which.clone(), which.clone(), which.clone());
        div()
            .flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .bg(rgb(0x0B0E14))
                    .border_1()
                    .border_color(if focused { rgb(0x38BDF8) } else { rgb(0x232C3B) })
                    .text_base()
                    .text_color(if value.is_empty() { rgb(0x64748B) } else { rgb(0xF8FAFC) })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.focused_input = w1.clone();
                            cx.notify();
                        }),
                    )
                    .child(if value.is_empty() { placeholder.to_string() } else { value.to_string() }),
            )
            .child(self.svg_circle_btn(
                icons::PASTE,
                44.0,
                20.0,
                false,
                cx.listener(move |this, _, _, cx| {
                    this.focused_input = w2.clone();
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        this.clear_focused();
                        this.paste_into_focused(&text);
                    }
                    cx.notify();
                }),
            ))
            .child(self.svg_circle_btn(
                icons::CLOSE,
                44.0,
                18.0,
                false,
                cx.listener(move |this, _, _, cx| {
                    this.focused_input = w3.clone();
                    this.clear_focused();
                    cx.notify();
                }),
            ))
            .into_any_element()
    }
}

