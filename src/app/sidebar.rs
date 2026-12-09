use super::*;
use crate::search::visible_groups;
use crate::theme as t;

/// Where a search is limited to (when it is not "everywhere").
#[derive(Clone, Debug, PartialEq)]
enum ScopeName {
    Favorites,
    Group(String),
}

/// "Ищем в избранном", "Ищем в группе «Кино»", "Искать только в группе «Кино»": the place in plain words.
fn scope_phrase(scope: &Option<ScopeName>, lead: &str) -> String {
    match scope {
        Some(ScopeName::Favorites) => format!("{lead} в избранном"),
        Some(ScopeName::Group(g)) => format!("{lead} в группе «{g}»"),
        None => format!("{lead} везде"),
    }
}

impl IptiviApp {
    pub(super) fn render_sidebar(&self, win_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_w = Self::sidebar_width_for_window(win_w, self.ui_k);
        let compact_list = win_w < 1024.0;
        // Wide enough for the word "Настройки" under its icon (grows with the text).
        let rail_w = self.ui_k
            * if win_w >= 900.0 {
                96.0
            } else if win_w >= 780.0 {
                86.0
            } else {
                66.0
            };
        let search_focused = self.focused_input == FocusedInput::Search;
        let active_group_label = match &self.group_filter {
            GroupFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        // The circle counts what the list below shows: groups in the picker, channels elsewhere.
        let visible_groups = visible_groups(&self.cached_groups, &self.hidden_groups, &self.search_query);
        let filtered_count = if self.show_group_picker {
            visible_groups.len()
        } else {
            self.cached_filtered.len()
        };

        let is_fav_tab = self.group_filter == GroupFilter::Favorites && !self.show_group_picker;
        let is_groups_tab = self.show_group_picker || active_group_label.is_some();

        div()
            .w(px(sidebar_w))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .bg(rgb(t::SURFACE))
            .border_r_1()
            .border_color(rgb(t::LINE_SOFT))
            .child(
                // Modern vertical navigation rail (Favorites -> Groups -> Settings)
                div()
                    .w(px(rail_w))
                    .h_full()
                    .py_3()
                    .px_0p5()
                    .bg(rgb(t::BG))
                    .border_r_1()
                    .border_color(rgb(t::LINE_SOFT))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(div().pb_2().child(self.brand()))
                    .child(self.rail_tab(
                        "Главная",
                        icons::HOME,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.open_home();
                            cx.notify();
                        }),
                    ))
                    .child(self.rail_tab(
                        "Избранное",
                        icons::STAR_FULL,
                        is_fav_tab,
                        cx.listener(|this, _, _, cx| {
                            this.group_filter = GroupFilter::Favorites;
                            this.show_group_picker = false;
                            this.rebuild_filtered_cache();
                            cx.notify();
                        }),
                    ))
                    .child(self.rail_tab(
                        "Группы",
                        icons::GROUPS,
                        is_groups_tab,
                        cx.listener(|this, _, _, cx| {
                            this.show_group_picker = true;
                            cx.notify();
                        }),
                    ))
                    .child(self.rail_tab(
                        "Настройки",
                        icons::SETTINGS,
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.settings_return = ActiveView::Player;
                            this.active_view = ActiveView::Settings;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                // Channel / group list column
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_3()
                            .pt_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(self.catalog_chip(cx)),
                    )
                    .child(
                        div()
                            .px_3()
                            .pt_3()
                            .pb_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(t::TEXT))
                                    .child(if self.show_group_picker {
                                        "Группы каналов".to_string()
                                    } else if self.search_in_sections() {
                                        "Результаты поиска".to_string()
                                    } else if is_fav_tab {
                                        "Избранные каналы".to_string()
                                    } else if let Some(ref g) = active_group_label {
                                        g.clone()
                                    } else {
                                        "Все каналы".to_string()
                                    }),
                            )
                            .child(
                                div().flex().items_center().gap_2().child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(rgb(t::RAISED))
                                        .border_1()
                                        .border_color(rgb(t::LINE_SOFT))
                                        .text_base()
                                        .text_color(rgb(t::TEXT_MUTED))
                                        .child(format!("{filtered_count}")),
                                ),
                            ),
                    )
                    .child(
                        div().px_3().pb_2p5().child(
                            div()
                                .px_3()
                                .py_2p5()
                                .rounded_xl()
                                .bg(rgb(t::BG))
                                .border_1()
                                .border_color(if search_focused {
                                    rgb(t::LIVE)
                                } else {
                                    rgb(t::LINE_CONTROL)
                                })
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        // The text itself places the caret; this is for the box around it.
                                        if this.focused_input != FocusedInput::Search {
                                            this.focus_input(FocusedInput::Search);
                                        }
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    svg()
                                        .data(icons::SEARCH)
                                        .size(self.u(20.0))
                                        .text_color(rgb(t::TEXT_DIM)),
                                )
                                .child(
                                    self.field_mouse(FocusedInput::Search, cx)
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_base()
                                        .cursor_text()
                                        .child(self.text_field(
                                            &FocusedInput::Search,
                                            "Поиск канала…",
                                            rgb(t::TEXT),
                                            rgb(t::TEXT_DIM),
                                        )),
                                )
                                .when(!self.search_query.is_empty(), |d| {
                                    d.child(
                                        // The mark is small, the click zone is 44 px (the negative margins keep the box as it was).
                                        div()
                                            .w(self.u(44.0))
                                            .h(self.u(44.0))
                                            .flex_shrink_0()
                                            .my(self.u(-11.0))
                                            .mr(self.u(-11.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .group("search-clear")
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.search_query.clear();
                                                    this.input_cursor = 0;
                                                    this.selection_anchor = None;
                                                    this.rebuild_filtered_cache();
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .w(self.u(22.0))
                                                    .h(self.u(22.0))
                                                    .rounded_full()
                                                    .bg(rgb(t::RAISED_HOVER))
                                                    .group_hover("search-clear", |s| s.bg(rgb(t::RAISED_HOVER)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(
                                                        svg()
                                                            .data(icons::CLOSE)
                                                            .size(self.u(12.0))
                                                            .text_color(rgb(t::TEXT_MUTED)),
                                                    ),
                                            ),
                                    )
                                }),
                        ),
                    )
                    .when_some(active_group_label.filter(|_| !self.show_group_picker), |d, gname| {
                        d.child(
                            div()
                                .mx_3()
                                .mb_2()
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .bg(rgb(t::RAISED_HOVER))
                                .border_1()
                                .border_color(rgb(t::LIVE))
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_base()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(format!("Группа: {gname}")),
                                )
                                .child(
                                    // Visible mark 24 px, click zone 44 px (negative margins keep the chip as it was).
                                    div()
                                        .w(self.u(44.0))
                                        .h(self.u(44.0))
                                        .flex_shrink_0()
                                        .my(self.u(-10.0))
                                        .mr(self.u(-12.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .group("group-clear")
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.group_filter = GroupFilter::All;
                                                this.show_group_picker = true;
                                                this.rebuild_filtered_cache();
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            div()
                                                .w(self.u(24.0))
                                                .h(self.u(24.0))
                                                .rounded_full()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .group_hover("group-clear", |s| s.bg(rgb(t::ACTION)))
                                                .child(
                                                    svg()
                                                        .data(icons::CLOSE)
                                                        .size(self.u(14.0))
                                                        .text_color(rgb(t::TEXT_MUTED)),
                                                ),
                                        ),
                                ),
                        )
                    })
                    .when(!self.search_query.trim().is_empty() && !self.show_group_picker, |d| {
                        // Where the query looks: everywhere (default) or only in the open group / favorites.
                        let scope_name = match &self.group_filter {
                            GroupFilter::Favorites => Some(ScopeName::Favorites),
                            GroupFilter::Group(g) => Some(ScopeName::Group(g.clone())),
                            GroupFilter::All => None,
                        };
                        let everywhere = self.search_everywhere || scope_name.is_none();
                        d.child(
                            div()
                                .px_3()
                                .pb_2()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(div().min_w_0().text_base().text_color(rgb(HINT)).child(if everywhere {
                                    "Ищем по всем каналам".to_string()
                                } else {
                                    scope_phrase(&scope_name, "Ищем")
                                }))
                                .when_some(scope_name.clone(), |d, _| {
                                    d.child(self.pill_btn(
                                        if everywhere {
                                            scope_phrase(&scope_name, "Искать только")
                                        } else {
                                            "Искать везде".to_string()
                                        },
                                        false,
                                        cx.listener(move |this, _, _, cx| {
                                            this.search_everywhere = !this.search_everywhere;
                                            this.rebuild_filtered_cache();
                                            cx.notify();
                                        }),
                                    ))
                                }),
                        )
                    })
                    .child(if self.show_group_picker {
                        div()
                            .flex_1()
                            .id("groups-picker-scroll")
                            .overflow_y_scroll()
                            .px_3()
                            .pb_2()
                            .children(visible_groups.iter().map(|(gname, count)| {
                                let g_select = gname.clone();
                                let is_cur = self.group_filter == GroupFilter::Group(gname.clone());
                                div()
                                    .h(self.u(52.0))
                                    .px_3p5()
                                    .mb_1p5()
                                    .rounded_xl()
                                    .cursor_pointer()
                                    .bg(if is_cur { rgb(t::RAISED_HOVER) } else { rgb(t::RAISED) })
                                    .hover(|s| s.bg(rgb(t::RAISED_HOVER)))
                                    .border_1()
                                    .border_color(if is_cur { rgb(t::LIVE) } else { rgb(t::LINE_SOFT) })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_base()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.group_filter = GroupFilter::Group(g_select.clone());
                                            this.show_group_picker = false;
                                            this.rebuild_filtered_cache();
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(gname.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_base()
                                            .text_color(rgb(t::TEXT_MUTED))
                                            .child(format!("{count}")),
                                    )
                            }))
                            .when(visible_groups.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p_3()
                                        .text_base()
                                        .text_color(rgb(HINT))
                                        .child("Нет групп с таким названием."),
                                )
                            })
                            .into_any_element()
                    } else if !self.search_query.trim().is_empty() && self.cached_filtered.is_empty() {
                        div()
                            .flex_1()
                            .p_5()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(
                                svg()
                                    .data(icons::SEARCH)
                                    .size(self.u(36.0))
                                    .text_color(rgb(t::DISABLED)),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(t::TEXT_MUTED))
                                    .child("Ничего не найдено"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(t::TEXT_MUTED))
                                    .child("Попробуйте другое слово или откройте «Группы»."),
                            )
                            .child(self.pill_btn(
                                "Сбросить поиск",
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.search_query.clear();
                                    this.input_cursor = 0;
                                    this.selection_anchor = None;
                                    this.rebuild_filtered_cache();
                                    cx.notify();
                                }),
                            ))
                            .when(!self.search_everywhere, |d| {
                                d.child(self.pill_btn(
                                    "Искать везде",
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.search_everywhere = true;
                                        this.rebuild_filtered_cache();
                                        cx.notify();
                                    }),
                                ))
                            })
                            .into_any_element()
                    } else if is_fav_tab && self.cached_filtered.is_empty() {
                        div()
                            .flex_1()
                            .p_5()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(
                                svg()
                                    .data(icons::STAR_OUTLINE)
                                    .size(self.u(36.0))
                                    .text_color(rgb(t::DISABLED)),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(t::TEXT_MUTED))
                                    .child("В избранном пока пусто"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(t::TEXT_MUTED))
                                    .child("Нажмите на звезду у канала, чтобы добавить."),
                            )
                            .child(self.pill_btn(
                                "Открыть группы",
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.show_group_picker = true;
                                    cx.notify();
                                }),
                            ))
                            .into_any_element()
                    } else {
                        let count = self.cached_rows.len();
                        // Width left for the name and the programme (a little less than the real one: a line
                        // that is cut a bit late is better than one that rests with its tail under the edge).
                        let name_avail = (sidebar_w
                            - rail_w
                            - self.ui_k * (24.0 + 12.0 + if compact_list { 44.0 } else { 48.0 } + 20.0 + 44.0 + 48.0)
                            - 12.0)
                            .max(60.0);
                        let ch_base = self.channels_scroll_handle.0.borrow().base_handle.clone();
                        // Room for the scroll buttons only when the list is longer than the column.
                        let needs_scroll = f32::from(ch_base.max_offset().y) > 4.0;
                        div()
                            .relative()
                            .flex_1()
                            .pl_3()
                            .pr(self.u(if needs_scroll { 52.0 } else { 12.0 }))
                            .pb_2()
                            .child(
                                uniform_list(
                                    "channels-scroll",
                                    count,
                                    cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                                        range
                                            .map(|row| {
                                                let list_idx = match this.cached_rows.get(row) {
                                                    Some(ListRow::Channel(i)) => *i,
                                                    Some(ListRow::Header(title, n)) => {
                                                        // A section title ("В избранном · 2"): a row as tall as a channel.
                                                        return div()
                                                            .h(px(CHANNEL_ROW_H * this.ui_k))
                                                            .px_2()
                                                            .pb_1p5()
                                                            .flex()
                                                            .items_end()
                                                            .child(
                                                                div()
                                                                    .text_base()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .text_color(rgb(CAPTION))
                                                                    .child(format!("{title} · {n}")),
                                                            );
                                                    }
                                                    None => return div().h(px(CHANNEL_ROW_H * this.ui_k)),
                                                };
                                                let idx = this.cached_filtered[list_idx];
                                                let ch = &this.channels[idx];
                                                let ch_id = ch.id;
                                                let is_sel = this.selected_channel_id == Some(ch_id);
                                                let (now_p, _, pct) = this.current_and_next(ch);
                                                let has_epg = now_p.is_some();
                                                let subtitle = now_p
                                                    .map(|p| p.title.clone())
                                                    .unwrap_or_else(|| ch.group_title.clone());
                                                let initials =
                                                    this.cached_initials.get(idx).cloned().unwrap_or_default();
                                                let logo_path = if ch.tvg_logo.is_empty() {
                                                    None
                                                } else {
                                                    this.logo_cache.cached_path(&ch.tvg_logo)
                                                };
                                                let badge_bg = channel_badge_color(&ch.name);
                                                let fill_w = (pct as f32 / 100.0).clamp(0.03, 1.0);
                                                let k = this.ui_k;
                                                let logo_px = k * if compact_list { 44.0 } else { 48.0 };
                                                let has_archive = ch.has_archive();
                                                let run = is_sel || this.hover_channel == Some(ch_id);

                                                // Same height for every row (uniform_list); the card is the row minus a gap.
                                                // One line for the name, one for the programme, a thin progress line.
                                                div().h(px(CHANNEL_ROW_H * k)).pb_1p5().child(
                                                    div()
                                                        .id(("ch-row", ch_id as usize))
                                                        .relative()
                                                        .h_full()
                                                        .pl_2()
                                                        .pr_1()
                                                        .rounded_xl()
                                                        .cursor_pointer()
                                                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                                            if *hovered {
                                                                this.hover_channel = Some(ch_id);
                                                            } else if this.hover_channel == Some(ch_id) {
                                                                this.hover_channel = None;
                                                            }
                                                            cx.notify();
                                                        }))
                                                        .bg(if is_sel { rgb(t::RAISED_HOVER) } else { rgb(t::RAISED) })
                                                        // The focus ring: bright for the chosen channel, softer under the pointer.
                                                        .hover(|s| {
                                                            s.bg(rgb(t::RAISED_HOVER)).border_color(rgb(t::TEXT_DIM))
                                                        })
                                                        .border_2()
                                                        .border_color(if is_sel {
                                                            rgb(t::LIVE)
                                                        } else {
                                                            rgb(t::LINE_SOFT)
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .gap_2p5()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.tune_channel_by_id(ch_id);
                                                                this.active_view = ActiveView::Player;
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .w(px(logo_px))
                                                                .h(px(logo_px))
                                                                .rounded_lg()
                                                                .overflow_hidden()
                                                                .bg(if logo_path.is_some() {
                                                                    rgb(t::BG)
                                                                } else {
                                                                    rgb(badge_bg)
                                                                })
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .text_base()
                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                .text_color(rgb(0xFFFFFF))
                                                                .child(if let Some(p) = logo_path {
                                                                    img(p)
                                                                        .w_full()
                                                                        .h_full()
                                                                        .rounded_lg()
                                                                        .into_any_element()
                                                                } else {
                                                                    initials.into_any_element()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .flex()
                                                                .flex_col()
                                                                .justify_center()
                                                                // Long names end with "…"; the full name is in the guide and the player bar.
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap_2()
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .text_lg()
                                                                                .font_weight(gpui::FontWeight::BOLD)
                                                                                .text_color(if is_sel {
                                                                                    rgb(0xFFFFFF)
                                                                                } else {
                                                                                    rgb(t::TEXT)
                                                                                })
                                                                                .child(this.running_line(
                                                                                    window,
                                                                                    format!("rl-name-{ch_id}"),
                                                                                    ch.name.clone(),
                                                                                    name_avail
                                                                                        - if has_archive {
                                                                                            62.0 * k
                                                                                        } else {
                                                                                            0.0
                                                                                        },
                                                                                    18.0 * k,
                                                                                    true,
                                                                                    28.0 * k,
                                                                                    run,
                                                                                )),
                                                                        )
                                                                        // Quiet mark: this channel keeps recordings to rewind.
                                                                        // On the name line, at the right: never over the programme.
                                                                        .when(has_archive, |d| {
                                                                            d.child(
                                                                                div()
                                                                                    .flex_shrink_0()
                                                                                    .text_sm()
                                                                                    .font_weight(
                                                                                        gpui::FontWeight::SEMIBOLD,
                                                                                    )
                                                                                    .text_color(rgb(t::OK_TEXT))
                                                                                    .child("Архив"),
                                                                            )
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .text_base()
                                                                        .text_color(if is_sel {
                                                                            rgb(t::TEXT)
                                                                        } else {
                                                                            rgb(CAPTION)
                                                                        })
                                                                        .child(this.running_line(
                                                                            window,
                                                                            format!("rl-sub-{ch_id}"),
                                                                            subtitle,
                                                                            name_avail,
                                                                            16.0 * k,
                                                                            false,
                                                                            24.0 * k,
                                                                            run,
                                                                        )),
                                                                ),
                                                        )
                                                        // Only favourites carry a star; the others get a faint one to click.
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .w(px(44.0 * k))
                                                                .h(px(44.0 * k))
                                                                .rounded_full()
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .hover(|s| s.bg(rgb(t::RAISED_HOVER)))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(move |this, _, _, cx| {
                                                                        cx.stop_propagation();
                                                                        this.toggle_favorite(ch_id);
                                                                        cx.notify();
                                                                    }),
                                                                )
                                                                .child(
                                                                    svg()
                                                                        .data(if ch.is_favorite {
                                                                            icons::STAR_FULL
                                                                        } else {
                                                                            icons::STAR_OUTLINE
                                                                        })
                                                                        .size(px(20.0 * k))
                                                                        .text_color(if ch.is_favorite {
                                                                            rgb(t::FAV)
                                                                        } else {
                                                                            rgb(t::DISABLED)
                                                                        }),
                                                                ),
                                                        )
                                                        // Thin progress of the programme on air, along the bottom edge.
                                                        .when(has_epg, |d| {
                                                            d.child(
                                                                div()
                                                                    .absolute()
                                                                    .bottom(px(5.0 * k))
                                                                    .left(px(logo_px + 18.0 * k))
                                                                    .right(px(54.0 * k))
                                                                    .h(px(3.0 * k))
                                                                    .rounded_full()
                                                                    .bg(rgb(t::BG))
                                                                    .child(
                                                                        div()
                                                                            .h_full()
                                                                            .w(relative(fill_w))
                                                                            .rounded_full()
                                                                            .bg(rgb(t::LIVE)),
                                                                    ),
                                                            )
                                                        }),
                                                )
                                            })
                                            .collect()
                                    }),
                                )
                                .track_scroll(&self.channels_scroll_handle)
                                .size_full(),
                            )
                            .child(self.scroll_controls(&ch_base, cx))
                            .into_any_element()
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_scope_is_said_in_plain_words() {
        let g = Some(ScopeName::Group("Кино".to_string()));
        assert_eq!(scope_phrase(&g, "Ищем"), "Ищем в группе «Кино»");
        assert_eq!(scope_phrase(&Some(ScopeName::Favorites), "Ищем"), "Ищем в избранном");
        assert_eq!(scope_phrase(&g, "Искать только"), "Искать только в группе «Кино»");
        assert_eq!(scope_phrase(&None, "Ищем"), "Ищем везде");
    }
}
