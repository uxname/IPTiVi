//! Shared look of the full-page screens (home, settings): the same top bar everywhere, with the
//! app name, the title, the clock and the open catalog, so every screen feels like one app.

use super::*;
use crate::theme as t;

impl IptiviApp {
    /// A turning ring: "something is loading" (the activity indicator Apple uses for waits).
    /// With "less motion" on, the ring stands still.
    pub(super) fn spinner(&self, id: &'static str, size: f32, color: gpui::Rgba) -> gpui::AnyElement {
        use gpui::AnimationExt;
        let ring = svg()
            .data(icons::SPINNER)
            .size(self.u(size))
            .flex_shrink_0()
            .text_color(color);
        // "Less motion": a still ring; the words next to it say that something is loading.
        if self.reduce_motion {
            return ring.into_any_element();
        }
        ring.with_animation(
            id,
            gpui::Animation::new(Duration::from_millis(900)).repeat(),
            |s, delta| s.with_transformation(gpui::Transformation::rotate(gpui::percentage(delta))),
        )
        .into_any_element()
    }

    /// What the loading of a list is doing right now, in plain words (no technical terms).
    pub(super) fn import_status_text(&self) -> String {
        let step = if self.import_stage.load(Ordering::Relaxed) == 0 {
            "Читаем список каналов"
        } else {
            "Загружаем телепрограмму"
        };
        let secs = self.import_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        format!("{step}… {}:{:02}", secs / 60, secs % 60)
    }

    /// Spinner, the current step and a calm promise that the app stays usable (shown while a list loads).
    pub(super) fn loading_banner(&self) -> gpui::AnyElement {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(self.spinner("import-spinner", 28.0, rgb(t::WARN)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t::WARN))
                            .child(self.import_status_text()),
                    )
                    .child(
                        div()
                            .text_base()
                            .text_color(rgb(t::TEXT_MUTED))
                            .child("Это может занять минуту. Программой можно пользоваться."),
                    ),
            )
            .into_any_element()
    }

    /// The loading banner as a toast under the top bar: drawn over the content, so it never pushes
    /// the screen down when it appears or goes away. Put it last in a `relative` screen.
    pub(super) fn banner_toast(&self, content: gpui::AnyElement) -> gpui::AnyElement {
        div()
            .absolute()
            .top(gpui::rems(5.25))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .max_w_full()
                    .px_5()
                    .py_3()
                    .rounded_2xl()
                    .bg(rgb(t::SURFACE))
                    .border_1()
                    .border_color(rgb(t::LINE_SOFT))
                    .child(content),
            )
            .into_any_element()
    }

    /// App name and icon: shown once, at the top of the left rail (HIG: no logo on every screen).
    pub(super) fn brand(&self) -> gpui::AnyElement {
        let (icon, text) = (22.0, 16.0);
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .text_color(rgb(t::TEXT))
            .child(svg().data(icons::TV).size(self.u(icon)).text_color(rgb(t::TEXT)))
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_size(self.u(text))
                    .child("TV"),
            )
            .into_any_element()
    }

    /// Open list name and a "Сменить список" button: a click switches to the next catalog.
    /// Shown only where channels are chosen (home, channel list) and only with several catalogs.
    pub(super) fn catalog_chip(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let watching = matches!(self.active_view, ActiveView::Home | ActiveView::Player);
        let Some(src) = self
            .active_catalog_info()
            .filter(|_| self.sources.len() > 1 && watching)
        else {
            return div().into_any_element();
        };
        div()
            .min_w_0()
            .min_h(self.u(44.0))
            .pl_5()
            .pr_1p5()
            .py_1()
            .rounded_full()
            .flex()
            .items_center()
            .gap_3()
            .bg(rgb(t::RAISED))
            .border_1()
            .border_color(rgb(t::LINE_CONTROL))
            .hover(|s| s.bg(rgb(t::LINE_SOFT)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.cycle_catalog();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(t::TEXT))
                    .child(Self::catalog_title(src)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_4()
                    .py_1p5()
                    .rounded_full()
                    .bg(rgb(t::ACTION))
                    .hover(|s| s.bg(rgb(t::ACTION_HOVER)))
                    .whitespace_nowrap()
                    .text_lg()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child("Сменить список"),
            )
            .into_any_element()
    }

    pub(super) fn bar_button(
        &self,
        label: &'static str,
        handler: Box<dyn Fn(&mut Self)>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .min_h(self.u(44.0))
            .flex()
            .items_center()
            .px_5()
            .py_2p5()
            .rounded_full()
            .whitespace_nowrap()
            .bg(rgb(t::RAISED))
            .border_1()
            .border_color(rgb(t::DISABLED))
            .hover(|s| s.bg(rgb(t::LINE_SOFT)))
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(t::TEXT_MUTED))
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

    /// The top bar of a full-page screen: the way out (`back`: a `bar_button` like "‹ Назад") before the title, on the left.
    pub(super) fn top_bar_back(
        &self,
        title: &'static str,
        back: Option<gpui::AnyElement>,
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
                    .children(back)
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
                            .text_3xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t::TEXT_MUTED))
                            .child(clock),
                    )
                    .child(self.catalog_chip(cx)),
            )
            .child(div().flex().flex_shrink_0().gap_3().children(right))
            .into_any_element()
    }
}
