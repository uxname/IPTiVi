//! Catalogs: one app, several sources of channels. Every catalog has a kind (a plain IPTV list
//! or a provider account such as Zala) and the screens always show exactly one catalog, with its
//! name and kind visible, so nobody has to guess what they are watching.

use super::*;
/// A readable catalog name from where the list came from: "example.com" or the file name.
pub(super) fn catalog_name_from_location(loc: &str) -> String {
    let loc = loc.trim();
    let name = if loc.starts_with("http://") || loc.starts_with("https://") {
        loc.split('/').nth(2).unwrap_or("").trim_start_matches("www.").to_string()
    } else {
        std::path::Path::new(loc)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    // Credentials in an address (user:pass@host) must never become a visible name.
    let name = name.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_string();
    if name.is_empty() { "Список каналов".to_string() } else { name }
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
            for (id, mut name) in todo {
                let taken: Vec<String> = guard
                    .list_sources()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|s| s.id != id)
                    .map(|s| s.name)
                    .collect();
                let base = name.clone();
                let mut n = 2;
                while taken.contains(&name) {
                    name = format!("{base} {n}");
                    n += 1;
                }
                guard.rename_catalog(id, &name);
            }
            self.sources = guard.list_sources().unwrap_or_default();
        }
    }
    pub(super) fn active_catalog_info(&self) -> Option<&PlaylistSource> {
        self.active_catalog.and_then(|id| self.sources.iter().find(|s| s.id == id))
    }

    /// "Zala" / "Мои каналы (список каналов)": name and kind in one short line.
    pub(super) fn catalog_title(src: &PlaylistSource) -> String {
        format!("{} · {}", src.name, src.kind.label())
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

    pub(super) fn remove_catalog(&mut self, id: i64) {
        let was_active = self.active_catalog == Some(id);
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

    /// Row of big tabs on the home screen: one per catalog, the open one is highlighted.
    pub(super) fn render_catalog_tabs(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.sources.is_empty() {
            return div().into_any_element();
        }
        div()
            .px_8()
            .pb_3()
            .flex()
            .items_center()
            .gap_3()
            .child(div().text_lg().text_color(rgb(0x94A3B8)).child("Каталог:"))
            .children(self.sources.iter().map(|src| {
                let id = src.id;
                let active = self.active_catalog == Some(id);
                div()
                    .px_5()
                    .py_2()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2434) })
                    .border_2()
                    .border_color(if active { rgb(0x7DD3FC) } else { rgb(0x273244) })
                    .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
                    .cursor_pointer()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.set_active_catalog(id);
                            cx.notify();
                        }),
                    )
                    .child(src.name.clone())
                    .child(
                        div()
                            .text_base()
                            .text_color(if active { rgb(0xDBEAFE) } else { rgb(0x94A3B8) })
                            .child(src.kind.label()),
                    )
            }))
            .into_any_element()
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
                        "Удалить",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.remove_catalog(id);
                            cx.notify();
                        }),
                    ))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::catalog_name_from_location as name;

    #[test]
    fn names_come_from_the_address_without_secrets() {
        assert_eq!(name("http://www.example.com/playlists/abc123secret/p.m3u8"), "example.com");
        assert_eq!(name("https://user:pass@tv.example.org/x.m3u"), "tv.example.org");
        assert_eq!(name("/home/me/Documents/my tv.m3u"), "my tv");
        assert_eq!(name(""), "Список каналов");
    }
}
