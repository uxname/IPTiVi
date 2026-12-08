use super::home_view::*;
use super::*;
use crate::home::{self, Shelf};

/// Accent colour and icon of a home shelf: the shape of the tiles tells the shelves apart,
/// the colour is only a quiet accent.
pub(super) fn shelf_look(kind: Shelf) -> (u32, &'static [u8]) {
    match kind {
        Shelf::Resume => (0x38BDF8, icons::PLAY),
        Shelf::Favorites => (0xFBBF24, icons::STAR_FULL),
        Shelf::Typical => (0xA78BFA, icons::GUIDE),
        Shelf::Frequent => (0x34D399, icons::ALL_TV),
        Shelf::New => (0xF472B6, icons::SEARCH),
        Shelf::Facts => (0x94A3B8, icons::TV),
    }
}

impl IptiviApp {
    /// One tile. Its shape depends on the shelf (tvOS: the shape tells the section, colour is a
    /// small accent). The focused tile grows by about 7 % around its own centre, so neighbours stay put.
    #[allow(clippy::too_many_arguments)]
    fn home_tile_view(
        &self,
        row: usize,
        col: usize,
        kind: Shelf,
        tile: &HomeTile,
        (w, h): (f32, f32),
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.home_focus == (row, col);
        if tile.info {
            return self.home_info_tile(row, col, focused, (w, h), cx);
        }
        let Some(ch) = self.channels.iter().find(|c| c.id == tile.channel_id) else {
            return div().into_any_element();
        };
        let now = Self::now_ts();
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let (cur, _, _) = self.current_and_next(ch);
        let has_title = tile.resume.is_some() || cur.is_some();
        let (title, until, frac) = match (&tile.resume, cur) {
            (Some(r), _) => {
                let frac = (r.pos_secs as f32 / (r.prog_end - r.prog_start).max(1) as f32).clamp(0.0, 1.0);
                (r.title.clone(), String::new(), frac)
            }
            (None, Some(p)) => {
                let (s, e) = (p.start_ts + shift, p.end_ts + shift);
                let frac = ((now - s) as f32 / (e - s).max(1) as f32).clamp(0.0, 1.0);
                (p.title.clone(), format!("до {}", Self::format_hhmm(e)), frac)
            }
            (None, None) => ("Нет данных о передаче".to_string(), String::new(), 0.0),
        };
        let logo_path = if ch.tvg_logo.is_empty() {
            None
        } else {
            self.logo_cache.cached_path(&ch.tvg_logo)
        };
        let initials = channel_initials(&ch.name);
        let badge = channel_badge_color(&ch.name);
        let name = ch.name.clone();
        let archive = ch.has_archive();
        let note = if tile.note.is_empty() { until } else { tile.note.clone() };
        let poster = kind == Shelf::Resume;
        // a poster in a low window is short too: one line for the name and the programme
        let small_poster = poster && self.last_win_h < 640.0;
        let low = kind == Shelf::Typical || small_poster;
        let k = self.ui_k;

        let logo = |size: f32| {
            div()
                .w(px(size * k))
                .h(px(size * k))
                .flex_shrink_0()
                .rounded_lg()
                .bg(rgb(badge))
                .flex()
                .items_center()
                .justify_center()
                .text_base()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(0xFFFFFF))
                .child(if let Some(p) = logo_path.clone() {
                    img(p).w_full().h_full().rounded_lg().into_any_element()
                } else {
                    initials.clone().into_any_element()
                })
        };
        let (dx, dy) = (w * LIFT, h * LIFT);
        let inner = div()
            .absolute()
            .when(focused, |d| {
                d.top(px(-dy))
                    .left(px(-dx))
                    .w(px(w + 2.0 * dx))
                    .h(px(h + 2.0 * dy))
                    .shadow_lg()
            })
            .when(!focused, |d| d.top_0().left_0().w(px(w)).h(px(h)))
            .p_4()
            .rounded_2xl()
            .bg(if focused { rgb(0x24456F) } else { rgb(0x161D29) })
            .border_4()
            .border_color(if focused { rgb(0xFFFFFF) } else { rgb(0x1F2735) })
            .flex()
            .flex_col()
            .justify_between();

        // Small square: logo, name and how often it was watched.
        if kind == Shelf::Frequent {
            let inner = inner
                .items_center()
                .justify_center()
                .gap_3()
                .p_3()
                .child(logo((w / k * 0.36).clamp(64.0, 96.0)))
                .child(
                    div()
                        .w_full()
                        .max_h(self.u(52.0))
                        .overflow_hidden()
                        .line_height(relative(1.25))
                        .line_clamp(2)
                        .text_center()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(0xF1F5F9))
                        .child(name),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(CAPTION))
                        .child(note),
                );
            return self.tile_shell(row, col, w, h, inner, cx);
        }

        let inner = inner
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(logo(if small_poster {
                        40.0
                    } else if poster {
                        56.0
                    } else {
                        52.0
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_h(self.u(if poster { 64.0 } else { 56.0 }))
                            .overflow_hidden()
                            .line_height(relative(1.25))
                            .line_clamp(if small_poster { 1 } else { 2 })
                            .when(poster, |d| d.text_xl())
                            .when(!poster, |d| d.text_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xE2E8F0))
                            .child(name),
                    )
                    // the number key that opens this favourite
                    .when_some(tile.digit, |d, n| {
                        d.child(
                            div()
                                .w(self.u(44.0))
                                .h(self.u(44.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(0xFBBF24))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xl()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(0x0B0E14))
                                .child(format!("{n}")),
                        )
                    }),
            )
            .child(
                div()
                    .h(self.u(if poster && !small_poster {
                        36.0
                    } else if low {
                        30.0
                    } else {
                        58.0
                    }))
                    .overflow_hidden()
                    .line_height(relative(1.25))
                    .line_clamp(if low || poster { 1 } else { 2 })
                    .when(has_title, |d| {
                        d.font_weight(gpui::FontWeight::BOLD).text_color(rgb(0xF8FAFC))
                    })
                    .when(has_title && poster, |d| d.text_2xl())
                    .when(has_title && !poster, |d| d.text_xl())
                    .when(!has_title, |d| d.text_lg().text_color(rgb(CAPTION)))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .h(self.u(28.0))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_lg()
                                    .when(poster, |d| {
                                        d.font_weight(gpui::FontWeight::BOLD).text_color(rgb(0xF1F5F9))
                                    })
                                    .when(!poster, |d| d.text_color(rgb(CAPTION)))
                                    .child(note),
                            )
                            // own spot in the bottom row: never over the name, the digit or the programme
                            .when(archive, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_2p5()
                                        .rounded_full()
                                        .bg(rgb(0x047857))
                                        .text_base()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(rgb(0xFFFFFF))
                                        .child("С начала"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(self.u(if poster { 10.0 } else { 6.0 }))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(0x0B0E14))
                            .when(frac > 0.0, |d| {
                                d.child(div().h_full().w(relative(frac)).rounded_full().bg(rgb(0x38BDF8)))
                            }),
                    ),
            );
        // a label on the top edge of the tile, drawn above its border: it never takes room from the name
        let inner = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(inner)
            .when(kind == Shelf::New, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(self.u(-14.0))
                        .right(self.u(16.0))
                        .px_3()
                        .py_0p5()
                        .rounded_full()
                        .bg(rgb(0xF472B6))
                        .text_base()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0x0B0E14))
                        .child("Новое"),
                )
            });
        self.tile_shell(row, col, w, h, inner, cx)
    }

    /// The fixed-size place of a tile in the grid: hover moves the focus, a click opens it.
    fn tile_shell(
        &self,
        row: usize,
        col: usize,
        w: f32,
        h: f32,
        inner: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .id(("home-tile", row * 100 + col))
            .relative()
            .flex_shrink_0()
            .w(px(w))
            .h(px(h))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.home_focus != (row, col) {
                    this.home_focus = (row, col);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.activate_tile(row, col);
                    cx.notify();
                }),
            )
            .child(inner)
            .into_any_element()
    }

    pub(super) fn shelf_layout(&self, kind: Shelf, cols: usize, tile_w: f32) -> (usize, f32, f32) {
        home::shelf_layout(kind, cols, tile_w, self.ui_k, self.last_win_h < 640.0)
    }

    /// One section of tiles: a grid that wraps onto new lines by window width (no sideways
    /// scrolling). Every shelf has its own tile shape; the padding leaves room for the lifted tile.
    pub(super) fn render_grid(
        &self,
        r: usize,
        row: &HomeRow,
        (cols, tile_w): (usize, f32),
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (_, w, h) = self.shelf_layout(row.kind, cols, tile_w);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(self.u(home::GRID_GAP))
            .p(self.u(GRID_PAD))
            .children(
                row.tiles
                    .iter()
                    .enumerate()
                    .map(|(c, tile)| self.home_tile_view(r, c, row.kind, tile, (w, h), cx)),
            )
            .into_any_element()
    }

    /// The statistics block: one fact at a time, a click shows the next one. Calm colours: it is
    /// information, not a channel.
    fn home_info_tile(
        &self,
        row: usize,
        col: usize,
        focused: bool,
        (w, h): (f32, f32),
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let n = self.home_facts.len().max(1);
        let day = (Self::now_ts() / 86_400) as usize;
        let fact = self.home_facts.get((day + self.home_fact_idx) % n);
        let (title, body) = fact.map(|f| (f.title.to_string(), f.body.clone())).unwrap_or_default();
        let (dx, dy) = (w * LIFT, h * LIFT);
        let inner = div()
            .absolute()
            .when(focused, |d| {
                d.top(px(-dy))
                    .left(px(-dx))
                    .w(px(w + 2.0 * dx))
                    .h(px(h + 2.0 * dy))
                    .shadow_lg()
            })
            .when(!focused, |d| d.top_0().left_0().w(px(w)).h(px(h)))
            .p_4()
            .rounded_2xl()
            .bg(if focused { rgb(0x24456F) } else { rgb(0x161D29) })
            .border_4()
            .border_color(if focused { rgb(0xFFFFFF) } else { rgb(0x1F2735) })
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(CAPTION))
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .pt_2()
                    .overflow_hidden()
                    .line_clamp(2)
                    .text_xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0xF8FAFC))
                    .child(body),
            )
            .child(div().text_base().text_color(rgb(CAPTION)).child(if n > 1 {
                "Нажмите: ещё факт"
            } else {
                ""
            }));
        self.tile_shell(row, col, w, h, inner, cx)
    }
}
