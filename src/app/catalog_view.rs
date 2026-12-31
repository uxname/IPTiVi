//! Catalogs: one app, several sources of channels. Every catalog has a kind (a plain IPTV list
//! or a provider account such as Zala) and the screens always show exactly one catalog, with its
//! name and kind visible, so nobody has to guess what they are watching.

use super::*;
use crate::theme;

/// A first name for a list nobody named: the file name for a local file, else "Мои каналы".
/// (Never taken from the web address: it is the provider's site and may contain a secret.)
pub(super) fn catalog_name_from_location(loc: &str) -> String {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return "Мои каналы".to_string();
    }
    std::path::Path::new(loc)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Мои каналы".to_string())
}

/// `base`, or `base 2`, `base 3`... when other catalogs already use the name.
pub(super) fn unique_name(base: &str, taken: &[String]) -> String {
    let mut name = base.to_string();
    let mut n = 2;
    while taken.contains(&name) {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

impl IptiviApp {
    /// Older databases named every list "Playlist": give them readable, distinct names.
    pub(super) fn fix_default_catalog_names(&mut self) {
        let todo: Vec<(i64, String)> = self
            .sources
            .iter()
            .filter(|s| {
                let host = s
                    .m3u_location
                    .split('/')
                    .nth(2)
                    .unwrap_or("")
                    .trim_start_matches("www.");
                s.name == "Playlist" || s.name == "Список каналов" || (!host.is_empty() && s.name == host)
            })
            .map(|s| (s.id, catalog_name_from_location(&s.m3u_location)))
            .collect();
        if todo.is_empty() {
            return;
        }
        if let Ok(guard) = self.db.lock() {
            for (id, base) in todo {
                let taken: Vec<String> = guard
                    .list_sources()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| s.id != id)
                    .map(|s| s.name)
                    .collect();
                guard.rename_catalog(id, &unique_name(&base, &taken));
            }
            self.sources = guard.list_sources().unwrap_or_default();
        }
    }
    pub(super) fn active_catalog_info(&self) -> Option<&PlaylistSource> {
        self.active_catalog
            .and_then(|id| self.sources.iter().find(|s| s.id == id))
    }

    /// "Zala" / "Мои каналы (список каналов)": name and kind in one short line.
    pub(super) fn catalog_title(src: &PlaylistSource) -> String {
        // A plain list needs no label; a provider account says what it is.
        match src.kind {
            crate::models::CatalogKind::Iptv => src.name.clone(),
            other => format!("{} · {}", src.name, other.label()),
        }
    }

    /// Loads the channels of the active catalog. Everything else (home, search, groups, guide)
    /// works on `self.channels`, so it automatically stays inside one catalog.
    pub(super) fn reload_channels(&mut self) {
        // A refreshed list can give the same channels new ids: find the playing one again by its address.
        let playing_url = self.selected_channel().map(|c| c.url.clone());
        let prev_url = self
            .prev_channel_id
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
            .map(|c| c.url.clone());
        if let Ok(guard) = self.db.lock() {
            self.sources = guard.list_sources().unwrap_or_default();
            if let Some((pid, _)) = self.pending_delete {
                self.sources.retain(|s| s.id != pid);
            }
            if self
                .active_catalog
                .is_none_or(|id| !self.sources.iter().any(|s| s.id == id))
            {
                self.active_catalog = self.sources.first().map(|s| s.id);
            }
            self.channels = guard.load_channels(self.active_catalog).unwrap_or_default();
        }
        if let Some(id) = id_by_url(playing_url.as_deref(), &self.channels) {
            self.selected_channel_id = Some(id);
            // The list may have given it a new number: the saved "last channel" must follow, or the next start
            // would open another channel.
            if let Ok(guard) = self.db.lock() {
                let _ = guard.save_setting("last_channel_id", &id.to_string());
            }
        }
        if let Some(id) = id_by_url(prev_url.as_deref(), &self.channels) {
            self.prev_channel_id = Some(id);
        }
        // No "all channels" list: favorites if there are any, otherwise the choice of a group.
        let has_favorites = self.channels.iter().any(|c| c.is_favorite);
        self.group_filter = if has_favorites {
            GroupFilter::Favorites
        } else {
            GroupFilter::All
        };
        self.show_group_picker = !has_favorites;
        self.rebuild_all_caches();
        self.refresh_epg_window();
    }

    pub(super) fn set_active_catalog(&mut self, id: i64) {
        if self.active_catalog == Some(id) {
            return;
        }
        self.save_resume_now();
        self.cancel_archive_search();
        self.pause_started_ts = None;
        self.paused_at_wall = None;
        self.active_catalog = Some(id);
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("active_catalog", &id.to_string());
        }
        // Playback belongs to the catalog that was left: stop it, forget the channel.
        if let Some(m) = &self.mpv {
            m.stop();
        }
        self.selected_channel_id = None;
        self.prev_channel_id = None;
        self.watch_started = None;
        self.is_playing_archive = false;
        self.paused = false;
        self.archive_ctx = None;
        self.archive_start_ts = None;
        self.reload_channels();
        let name = self.active_catalog_info().map(Self::catalog_title).unwrap_or_default();
        self.status_msg = format!("Список каналов: {name}");
        self.open_home();
    }

    /// Next catalog (key `C`).
    pub(super) fn cycle_catalog(&mut self) {
        if self.sources.len() < 2 {
            return;
        }
        let cur = self
            .sources
            .iter()
            .position(|s| Some(s.id) == self.active_catalog)
            .unwrap_or(0);
        let next = self.sources[(cur + 1) % self.sources.len()].id;
        self.set_active_catalog(next);
    }

    /// Loads a catalog into the add/edit form.
    pub(super) fn begin_edit_catalog(&mut self, id: i64) {
        let Some(src) = self.sources.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.editing_catalog = Some(id);
        self.catalog_name_input = src.name;
        self.m3u_input = src.m3u_location;
        self.xmltv_input = src.xmltv_location;
        self.settings_notice = None;
        self.focused_input = FocusedInput::None;
        // The form is the card right below the list of catalogs.
        self.settings_scroll.scroll_to_item(1);
    }

    pub(super) fn cancel_edit_catalog(&mut self) {
        self.editing_catalog = None;
        self.catalog_name_input.clear();
        self.m3u_input.clear();
        self.xmltv_input.clear();
        self.settings_notice = None;
    }

    /// Settings card: the lists of channels, "choose", "edit" and the two ways to add one.
    pub(super) fn render_catalogs_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        settings_card("Списки каналов")
            .child(div().text_lg().text_color(rgb(HINT)).child(if self.sources.is_empty() {
                "Пока нет ни одного списка. Ссылку на список каналов даёт ваш провайдер."
            } else {
                "Можно добавить несколько списков и переключаться между ними."
            }))
            .children(self.sources.iter().map(|src| {
                let id = src.id;
                let active = self.active_catalog == Some(id);
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .px_5()
                    .py_3()
                    .rounded_xl()
                    .bg(rgb(theme::RAISED))
                    .border_2()
                    .border_color(if active { rgb(theme::LIVE) } else { rgb(theme::RAISED) })
                    .child(
                        div()
                            .flex_1()
                            .min_w(self.u(240.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(Self::catalog_title(src)),
                            )
                            .when(active, |d| {
                                d.child(
                                    div()
                                        .text_base()
                                        .text_color(rgb(theme::LIVE))
                                        .child("▶ Сейчас смотрите"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap_3()
                            .when(!active, |d| {
                                d.child(big_btn(
                                    "Выбрать",
                                    true,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_active_catalog(id);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(big_btn(
                                "Изменить",
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.begin_edit_catalog(id);
                                    cx.notify();
                                }),
                            )),
                    )
            }))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(big_btn(
                        "Добавить с телефона",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.open_phone_setup();
                            cx.notify();
                        }),
                    ))
                    // Both buttons stay in place; the form opens below them and the same button closes it.
                    .when(!self.sources.is_empty() && self.editing_catalog.is_none(), |d| {
                        d.child(big_btn(
                            if self.add_form_open {
                                "Скрыть ввод ссылки"
                            } else {
                                "Ввести ссылку вручную"
                            },
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.add_form_open = !this.add_form_open;
                                this.settings_notice = None;
                                if this.add_form_open {
                                    this.settings_scroll.scroll_to_item(1);
                                }
                                cx.notify();
                            }),
                        ))
                    }),
            )
            .into_any_element()
    }

    /// A settings line that unfolds a list below it ("Группы каналов", "Клавиши").
    pub(super) fn disclosure_row(
        &self,
        title: &'static str,
        hint: String,
        open: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        div()
            .min_h(self.u(64.0))
            .px_5()
            .py_3()
            .rounded_xl()
            .bg(rgb(theme::RAISED))
            .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_4()
            .on_mouse_down(MouseButton::Left, handler)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT))
                            .child(title),
                    )
                    .child(div().text_base().text_color(rgb(HINT)).child(hint)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme::LIVE))
                    .child(if open {
                        "Скрыть ▲"
                    } else {
                        "Показать ▼"
                    }),
            )
    }

    /// The unfolded list of channel groups: one line with a check box per group.
    pub(super) fn render_groups_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // Two columns when the card is wide enough, counted in scale-1 pixels: it is at most 760 px wide there
        // and everything inside is in rem. (A test "window >= N x scale" fails on a big scale, e.g. on a 4K TV.)
        let two = self.last_win_w / self.ui_k >= 700.0;
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .children(self.cached_groups.iter().map(|(gname, count)| {
                        let shown = !self.hidden_groups.contains(gname);
                        let g = gname.clone();
                        div().w(if two { relative(0.5) } else { relative(1.0) }).p_1().child(
                            div()
                                .min_h(self.u(52.0))
                                .px_4()
                                .py_2()
                                .rounded_lg()
                                .bg(rgb(theme::RAISED))
                                .hover(|s| s.bg(rgb(theme::RAISED_HOVER)))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_3()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_group_hidden(&g);
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .w(self.u(30.0))
                                        .h(self.u(30.0))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .border_2()
                                        .border_color(if shown {
                                            rgb(theme::OK_FILL)
                                        } else {
                                            rgb(theme::LINE_CONTROL)
                                        })
                                        .bg(if shown { rgb(theme::OK_FILL) } else { rgb(theme::BG) })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_lg()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(rgb(theme::TEXT))
                                        .child(if shown { "✓" } else { "" }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_lg()
                                        .text_color(if shown { rgb(theme::TEXT) } else { rgb(HINT) })
                                        .child({
                                            // Providers send "новости": show it with a capital letter.
                                            let mut cs = gname.chars();
                                            cs.next()
                                                .map(|f| f.to_uppercase().collect::<String>() + cs.as_str())
                                                .unwrap_or_default()
                                        }),
                                )
                                .child(div().flex_shrink_0().text_base().text_color(rgb(HINT)).child(if shown {
                                    count.to_string()
                                } else {
                                    "скрыта".to_string()
                                })),
                        )
                    })),
            )
            .into_any_element()
    }
}

/// Light grey for explanations: readable on the dark background from a sofa.
pub(super) const HINT: u32 = theme::TEXT_MUTED;

/// One settings section: a big title over a thin line, then its rows.
pub(super) fn settings_card(title: &'static str) -> gpui::Div {
    div()
        .w_full()
        // 760 px at scale 1 (about 1150 at 1.5); rem follows ui_k, w_full keeps it inside the window.
        // Narrow on purpose: a label and its switch must not drift 1300 px apart on a wide screen.
        .max_w(gpui::rems(760.0 / 16.0))
        .flex_shrink_0()
        .p_6()
        .rounded_2xl()
        .bg(rgb(theme::SURFACE))
        .border_1()
        .border_color(rgb(theme::LINE_SOFT))
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .pb_3()
                .border_b_1()
                .border_color(rgb(theme::LINE_SOFT))
                .text_2xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(theme::TEXT))
                .child(title),
        )
}

/// A big button (56 px high at scale 1, more on a TV: easy to hit). `filled` is the main action, else an outlined one.
pub(super) fn big_btn(
    label: impl Into<SharedString>,
    filled: bool,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    div()
        .h(gpui::rems(56.0 / 16.0))
        .px_6()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_xl()
        .whitespace_nowrap()
        .text_lg()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT))
        .cursor_pointer()
        .when(filled, |d| {
            d.bg(rgb(theme::ACTION)).hover(|s| s.bg(rgb(theme::ACTION_HOVER)))
        })
        // Outlined: the frame is 3:1 against the card (LINE_CONTROL).
        .when(!filled, |d| {
            d.border_2()
                .border_color(rgb(theme::LINE_CONTROL))
                .hover(|s| s.bg(rgb(theme::RAISED)).border_color(rgb(theme::TEXT_MUTED)))
        })
        .on_mouse_down(MouseButton::Left, handler)
        .child(label.into())
}

/// One of several choices: the chosen one is filled and starts with a check mark.
pub(super) fn choice_btn(
    label: &'static str,
    chosen: bool,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    big_btn(
        if chosen {
            format!("✓ {label}")
        } else {
            label.to_string()
        },
        chosen,
        handler,
    )
}

/// The channel with this address in a freshly loaded list (ids can change when a list is refreshed).
fn id_by_url(url: Option<&str>, channels: &[Channel]) -> Option<i64> {
    let url = url?;
    channels.iter().find(|c| c.url == url).map(|c| c.id)
}

#[cfg(test)]
mod tests {
    use super::{catalog_name_from_location as name, id_by_url, unique_name};
    use crate::models::{CatchupType, Channel};

    fn chan(id: i64, url: &str) -> Channel {
        Channel {
            id,
            source_id: 1,
            name: "x".into(),
            group_title: "g".into(),
            url: url.into(),
            tvg_id: String::new(),
            tvg_name: String::new(),
            tvg_logo: String::new(),
            tvg_shift_hours: 0,
            catchup: CatchupType::None,
            catchup_source: String::new(),
            catchup_days: 0,
            is_favorite: false,
            sort_order: id,
        }
    }

    #[test]
    fn playing_channel_is_found_again_by_address_after_a_refresh() {
        let fresh = vec![chan(7, "http://ex.test/a"), chan(8, "http://ex.test/b")];
        assert_eq!(id_by_url(Some("http://ex.test/b"), &fresh), Some(8));
        assert_eq!(id_by_url(Some("http://ex.test/gone"), &fresh), None);
        assert_eq!(id_by_url(None, &fresh), None);
    }

    #[test]
    fn names_never_come_from_the_web_address() {
        assert_eq!(
            name("http://www.example.com/playlists/abc123secret/p.m3u8"),
            "Мои каналы"
        );
        assert_eq!(name("https://user:pass@tv.example.org/x.m3u"), "Мои каналы");
        assert_eq!(name("/home/me/Documents/my tv.m3u"), "my tv");
        assert_eq!(name(""), "Мои каналы");
    }

    #[test]
    fn same_name_gets_a_number() {
        let taken = vec!["Мои каналы".to_string(), "Мои каналы 2".to_string()];
        assert_eq!(unique_name("Мои каналы", &taken), "Мои каналы 3");
        assert_eq!(unique_name("Дом", &taken), "Дом");
    }
}
