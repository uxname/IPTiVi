//! Catalogs: one app, several sources of channels. Every catalog has a kind (a plain IPTV list
//! or a provider account such as Zala) and the screens always show exactly one catalog, with its
//! name and kind visible, so nobody has to guess what they are watching.

use super::*;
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
    while taken.iter().any(|t| *t == name) {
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
            .filter(|s| s.name == "Playlist" || s.name == "Список каналов")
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
        self.active_catalog.and_then(|id| self.sources.iter().find(|s| s.id == id))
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
        if let Ok(guard) = self.db.lock() {
            self.sources = guard.list_sources().unwrap_or_default();
            if self.active_catalog.is_none_or(|id| !self.sources.iter().any(|s| s.id == id)) {
                self.active_catalog = self.sources.first().map(|s| s.id);
            }
            self.channels = guard.load_channels(self.active_catalog).unwrap_or_default();
        }
        self.group_filter = GroupFilter::All;
        self.show_group_picker = false;
        self.rebuild_all_caches();
        self.refresh_epg_window();
    }

    pub(super) fn set_active_catalog(&mut self, id: i64) {
        if self.active_catalog == Some(id) {
            return;
        }
        self.save_resume_now();
        self.cancel_archive_search();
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
        self.status_msg = format!("Каталог: {name}");
        self.open_home();
    }

    /// Next catalog (key `C`).
    pub(super) fn cycle_catalog(&mut self) {
        if self.sources.len() < 2 {
            return;
        }
        let cur = self.sources.iter().position(|s| Some(s.id) == self.active_catalog).unwrap_or(0);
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

    /// Download the list again (same addresses).
    pub(super) fn refresh_catalog(&mut self, id: i64) {
        let Some(src) = self.sources.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        self.editing_catalog = Some(id);
        self.catalog_name_input = src.name;
        self.m3u_input = src.m3u_location;
        self.xmltv_input = src.xmltv_location;
        self.start_import();
    }

    /// Deleting asks twice: the second press within 5 seconds really deletes.
    pub(super) fn request_delete_catalog(&mut self, id: i64) {
        let now = Self::now_ts();
        if matches!(self.pending_delete, Some((pid, until)) if pid == id && until >= now) {
            self.pending_delete = None;
            if self.editing_catalog == Some(id) {
                self.cancel_edit_catalog();
            }
            self.remove_catalog(id);
        } else {
            self.pending_delete = Some((id, now + 5));
        }
    }

    pub(super) fn remove_catalog(&mut self, id: i64) {
        let was_active = self.active_catalog == Some(id);
        if was_active {
            self.cancel_archive_search();
        }
        if let Ok(mut guard) = self.db.lock() {
            if let Err(e) = guard.delete_catalog(id) {
                self.status_msg = e;
                return;
            }
        }
        if was_active {
            if let Some(m) = &self.mpv {
                m.stop();
            }
            self.selected_channel_id = None;
            self.watch_started = None;
            self.active_catalog = None;
        }
        self.reload_channels();
        self.status_msg = "Каталог удалён".to_string();
    }

    /// Settings card: the list of catalogs with "open" and "delete".
    pub(super) fn render_catalogs_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .p_5()
            .rounded_xl()
            .bg(rgb(0x111620))
            .border_1()
            .border_color(rgb(0x1F2735))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_base()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Каталоги"),
            )
            .child(
                div()
                    .text_base()
                    .text_color(rgb(0x94A3B8))
                    .child("Каталог — это отдельный набор каналов: список каналов от провайдера или аккаунт Zala. Они не смешиваются: на экране всегда открыт один."),
            )
            .children(self.sources.iter().map(|src| {
                let id = src.id;
                let active = self.active_catalog == Some(id);
                let detail = src.m3u_location.split('/').nth(2).unwrap_or("").to_string();
                let confirm_delete =
                    matches!(self.pending_delete, Some((pid, until)) if pid == id && until >= Self::now_ts());
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_lg()
                                    .text_color(rgb(0xE2E8F0))
                                    .child(format!("{}{}", Self::catalog_title(src), if active { "  (открыт)" } else { "" })),
                            )
                            .child(div().text_base().text_color(rgb(0x94A3B8)).child(detail)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap_2()
                            .when(!active, |d| {
                                d.child(self.pill_btn(
                                    "Открыть",
                                    false,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_active_catalog(id);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(self.pill_btn(
                                "Изменить",
                                self.editing_catalog == Some(id),
                                cx.listener(move |this, _, _, cx| {
                                    this.begin_edit_catalog(id);
                                    cx.notify();
                                }),
                            ))
                            .child(self.pill_btn(
                                "Обновить",
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.refresh_catalog(id);
                                    cx.notify();
                                }),
                            ))
                            .child(self.pill_btn(
                                if confirm_delete { "Точно удалить?" } else { "Удалить" },
                                confirm_delete,
                                cx.listener(move |this, _, _, cx| {
                                    this.request_delete_catalog(id);
                                    cx.notify();
                                }),
                            )),
                    )
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{catalog_name_from_location as name, unique_name};

    #[test]
    fn names_never_come_from_the_web_address() {
        assert_eq!(name("http://www.example.com/playlists/abc123secret/p.m3u8"), "Мои каналы");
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
