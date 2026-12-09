use super::*;

impl IptiviApp {
    /// The arrows switch channels only where the picture and the channel list are the main thing: in the
    /// player and in the small guide. Settings, the home screen and the full-window guide use them for their own selection.
    fn arrows_change_channel(&self) -> bool {
        match self.active_view {
            ActiveView::Player => true,
            ActiveView::EpgGrid => !self.epg_is_expanded(),
            _ => false,
        }
    }

    pub(super) fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.last_key_at = std::time::Instant::now();
        // Text input handling when an input field is focused
        if self.focused_input != FocusedInput::None {
            let key = event.keystroke.key.as_str();
            let mods = &event.keystroke.modifiers;

            // Clipboard paste: Ctrl+V, Ctrl+Shift+V, or Shift+Insert
            if (mods.control && key.eq_ignore_ascii_case("v")) || (mods.shift && key == "insert") {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.paste_into_focused(&text);
                }
                cx.notify();
                return;
            }

            // Select all / copy / cut
            if mods.control && key.eq_ignore_ascii_case("a") {
                let len = self.field_ref(&self.focused_input).map_or(0, |v| textedit::end(v));
                self.selection_anchor = Some(0);
                self.input_cursor = len;
                cx.notify();
                return;
            }
            if mods.control && (key.eq_ignore_ascii_case("c") || key.eq_ignore_ascii_case("x")) {
                if let Some(t) = self.selected_text() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                    if key.eq_ignore_ascii_case("x") {
                        self.edit_focused_sel(textedit::backspace_sel);
                    }
                }
                cx.notify();
                return;
            }

            // Clear field: Ctrl+U or Ctrl+L
            if mods.control && (key.eq_ignore_ascii_case("u") || key.eq_ignore_ascii_case("l")) {
                self.clear_focused();
                cx.notify();
                return;
            }

            match key {
                "escape" => {
                    if self.focused_input == FocusedInput::Search && !self.search_query.is_empty() {
                        // First Esc clears the query and brings the list back; the next one leaves the field.
                        self.clear_focused();
                        self.rebuild_filtered_cache();
                    } else {
                        self.focused_input = FocusedInput::None;
                    }
                    cx.notify();
                    return;
                }
                "backspace" => {
                    if mods.control {
                        self.clear_focused();
                    } else {
                        self.edit_focused_sel(textedit::backspace_sel);
                    }
                    cx.notify();
                    return;
                }
                "delete" => {
                    self.edit_focused_sel(textedit::delete_sel);
                    cx.notify();
                    return;
                }
                "left" | "right" | "home" | "end" => {
                    let value = self.field_ref(&self.focused_input).cloned().unwrap_or_default();
                    let cur = self.input_cursor;
                    let sel = textedit::selection(&value, cur, self.selection_anchor);
                    let new = match (key, mods.control) {
                        // A plain arrow with a selection only collapses it, to the edge in that direction.
                        ("left", false) if sel.is_some() && !mods.shift => sel.map_or(cur, |r| r.0),
                        ("right", false) if sel.is_some() && !mods.shift => sel.map_or(cur, |r| r.1),
                        ("left", false) => textedit::left(&value, cur),
                        ("right", false) => textedit::right(&value, cur),
                        ("left", true) => textedit::word_left(&value, cur),
                        ("right", true) => textedit::word_right(&value, cur),
                        ("home", _) => textedit::home(),
                        _ => textedit::end(&value),
                    };
                    if mods.shift {
                        self.selection_anchor.get_or_insert(cur);
                    } else {
                        self.selection_anchor = None;
                    }
                    self.input_cursor = new;
                    cx.notify();
                    return;
                }
                "enter" => {
                    if self.focused_input == FocusedInput::M3uInput
                        || self.focused_input == FocusedInput::XmltvInput
                        || self.focused_input == FocusedInput::CatalogName
                    {
                        self.start_import();
                    } else if self.focused_input == FocusedInput::XtreamServer
                        || self.focused_input == FocusedInput::XtreamUser
                        || self.focused_input == FocusedInput::XtreamPass
                    {
                        self.apply_xtream_login();
                    }
                    self.focused_input = FocusedInput::None;
                    cx.notify();
                    return;
                }
                _ => {
                    // The arrows, paging and Tab are not text and must not change the channel either.
                    if matches!(key, "up" | "down" | "pageup" | "pagedown" | "tab") {
                        cx.notify();
                        return;
                    }
                    if let Some(ch) = &event.keystroke.key_char
                        && !event.keystroke.modifiers.control
                        && !event.keystroke.modifiers.alt
                    {
                        self.edit_focused_sel(|s, c, a| textedit::insert_sel(s, c, a, ch));
                        cx.notify();
                        return;
                    }
                }
            }
        }

        if self.intro_visible() {
            self.dismiss_intro();
            cx.notify();
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.fullscreen && self.active_view != ActiveView::Home {
            self.trigger_auto_osd(4);
        }
        if self.active_view == ActiveView::Home && self.handle_home_key(key) {
            cx.notify();
            return;
        }
        if key.len() == 1 && key.chars().all(|c| c.is_ascii_digit()) {
            self.channel_num_buf.push_str(key);
            if self.channel_num_buf.len() >= 3 {
                self.commit_channel_number();
            } else {
                self.channel_num_deadline = Some(std::time::Instant::now() + Duration::from_millis(1200));
                self.status_msg = format!("Канал №: {}_", self.channel_num_buf);
            }
            cx.notify();
            return;
        }

        match key {
            // The arrows change the channel only in the player: elsewhere they move the selection.
            "up" | "pageup" if self.arrows_change_channel() => self.step_channel(-1),
            "down" | "pagedown" if self.arrows_change_channel() => self.step_channel(1),
            "left" => match self.current_seek_amounts().0 {
                Some(n) => self.seek_back(n),
                None => self.refuse_seek(true),
            },
            "right" => match self.current_seek_amounts().1 {
                Some(n) => self.seek_forward(n),
                None => self.refuse_seek(false),
            },
            "s" => self.toggle_current_favorite(),
            "backspace" | "b" => {
                if let Some(prev) = self.prev_channel_id {
                    self.tune_channel_by_id(prev);
                }
            }
            "enter" => {
                if self.reserve_filling {
                    self.reserve_start_now();
                } else if !self.channel_num_buf.is_empty() {
                    self.commit_channel_number();
                } else if self.osd_visible && !self.panel_held() {
                    self.osd_visible = false;
                    self.osd_hide_at_ts = None;
                } else {
                    self.trigger_auto_osd(5);
                }
            }
            "space" => self.toggle_pause(),
            "f" => {
                self.fullscreen = !self.fullscreen;
                self.drawer_open = false;
                window.toggle_fullscreen();
                self.trigger_auto_osd(5);
            }
            "g" => {
                self.active_view = if self.active_view == ActiveView::EpgGrid {
                    self.epg_offset_hours = 0;
                    ActiveView::Player
                } else {
                    self.open_guide();
                    ActiveView::EpgGrid
                };
            }
            "i" => self.toggle_osd(),
            "m" => self.toggle_mute(),
            "r" => self.reserve_toggle_temp(),
            "e" | "end" => self.go_live(),
            "/" => {
                self.focus_input(FocusedInput::Search);
            }
            "h" => self.open_home(),
            "+" | "=" | "plus" | "equal" => self.adjust_volume(10),
            "-" | "minus" => self.adjust_volume(-10),
            "c" => self.cycle_catalog(),
            "l" => self.locate_selected_channel(),
            "escape" => {
                if self.drawer_open {
                    self.drawer_open = false;
                } else if self.active_view == ActiveView::Phone {
                    self.close_phone_setup();
                } else if self.active_view == ActiveView::Settings {
                    self.close_settings();
                } else if self.active_view == ActiveView::EpgGrid && self.epg_desc_open.take().is_some() {
                    // First Esc closes the full description, the second one the guide.
                } else if self.active_view != ActiveView::Player {
                    self.epg_offset_hours = 0;
                    self.active_view = ActiveView::Player;
                } else if self.fullscreen {
                    self.fullscreen = false;
                    self.drawer_open = false;
                    window.toggle_fullscreen();
                }
            }
            _ => {}
        }
        cx.notify();
    }
}
