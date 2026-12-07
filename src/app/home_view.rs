//! Home screen: big tiles in rows (continue, favorites, "usually at this time",
//! "often watched", "try something new"), viewing statistics and "continue watching".
//! The statistics rules live in `crate::home` (pure, tested); this file connects them to the UI.

use super::*;
use crate::home::{self, KEEP_DAYS, MIN_WATCH_SECS};
use crate::models::ResumeEntry;
use chrono::Timelike;

const TILE_H: f32 = 200.0;
const ROW_LEN: usize = 10;
const FAVORITES_LEN: usize = 14;
/// Focused tile grows by this much on every side (the lift effect of tvOS).
const LIFT: f32 = 10.0;

/// What the viewer chose to see on the home screen (all kept on this device).
#[derive(Clone)]
pub(super) struct HomeConfig {
    pub resume: bool,
    pub favorites: bool,
    pub typical: bool,
    pub frequent: bool,
    pub new: bool,
    /// The statistics tile (hidden by default: the home screen stays calm).
    pub facts: bool,
    /// Count viewings at all; off means nothing is recorded.
    pub stats: bool,
    pub start_on_home: bool,
}

impl HomeConfig {
    pub fn load(db: &Database) -> Self {
        Self {
            resume: db.flag("home_resume", true),
            favorites: db.flag("home_favorites", true),
            typical: db.flag("home_typical", true),
            frequent: db.flag("home_frequent", true),
            new: db.flag("home_new", true),
            facts: db.flag("home_facts", false),
            stats: db.flag("stats_enabled", true),
            start_on_home: db.flag("start_on_home", true),
        }
    }
}

/// What is being watched right now: counted in the statistics after `MIN_WATCH_SECS` of real
/// watching (time on the home screen and pauses do not count), and the seconds keep growing.
pub(super) struct WatchSession {
    url: String,
    last_tick: i64,
    secs: i64,
    saved: i64,
    row: Option<i64>,
}

impl WatchSession {
    pub fn new(url: &str, now: i64) -> Self {
        Self { url: url.to_string(), last_tick: now, secs: 0, saved: 0, row: None }
    }
}

pub(super) struct HomeTile {
    channel_id: i64,
    /// An information tile (statistics), not a channel.
    info: bool,
    /// Small caption on the tile ("You stopped at minute 23", "Just started").
    note: String,
    resume: Option<ResumeEntry>,
    /// Number key that opens this tile (favorites 1-9).
    digit: Option<usize>,
}

pub(super) struct HomeRow {
    title: &'static str,
    /// Short gray explanation next to the title.
    hint: &'static str,
    tiles: Vec<HomeTile>,
    /// Row has a "Show others" button (the random row).
    reshuffle: bool,
}

impl IptiviApp {
    fn tile(channel_id: i64) -> HomeTile {
        HomeTile {
            channel_id,
            info: false,
            note: String::new(),
            resume: None,
            digit: None,
        }
    }

    /// Opens the home screen. Whatever is playing keeps playing (sound only): the home screen is
    /// a dashboard you can visit while watching, and "back to viewing" costs nothing.
    pub(super) fn open_home(&mut self) {
        self.home_notice = None;
        self.save_resume_now();
        self.active_view = ActiveView::Home;
        self.refresh_epg_window();
        self.rebuild_home();
    }

    /// Leaves the home screen without choosing a tile: back to what was playing,
    /// or to the last channel when nothing is playing yet (start-up).
    pub(super) fn leave_home(&mut self) {
        self.active_view = ActiveView::Player;
        if self.watch_started.is_none() {
            if let Some(id) = self.selected_channel_id {
                self.tune_channel_by_id(id);
            }
        }
    }

    pub(super) fn rebuild_home(&mut self) {
        let now = Self::now_ts();
        let hour = Local::now().hour() as i64;
        let cfg = self.home_cfg.clone();
        let (log, resumes) = match self.db.lock() {
            Ok(g) => (
                if cfg.stats {
                    g.load_watch_log(now - KEEP_DAYS * 86_400)
                } else {
                    Vec::new()
                },
                if cfg.resume { g.load_resume(4) } else { Vec::new() },
            ),
            Err(_) => (Vec::new(), Vec::new()),
        };
        let by_url: HashMap<&str, &Channel> =
            self.channels.iter().map(|c| (c.url.as_str(), c)).collect();
        let mut rows: Vec<HomeRow> = Vec::new();
        let mut shown: HashSet<i64> = HashSet::new();

        if cfg.resume {
            let mut tiles = Vec::new();
            if let Some(ch) = self.selected_channel_id.and_then(|id| self.channels.iter().find(|c| c.id == id)) {
                let mut t = Self::tile(ch.id);
                t.note = "Продолжить".to_string();
                tiles.push(t);
            }
            for r in resumes {
                if let Some(ch) = by_url.get(r.channel_url.as_str()) {
                    let mut t = Self::tile(ch.id);
                    t.note = home::resume_sentence(r.pos_secs);
                    t.resume = Some(r);
                    tiles.push(t);
                }
            }
            if !tiles.is_empty() {
                rows.push(HomeRow { title: "Продолжить", hint: "", tiles, reshuffle: false });
            }
        }

        if cfg.favorites {
            let tiles: Vec<HomeTile> = self
                .channels
                .iter()
                .filter(|c| c.is_favorite)
                .take(FAVORITES_LEN)
                .enumerate()
                .map(|(i, c)| {
                    let mut t = Self::tile(c.id);
                    t.digit = (i < 9).then_some(i + 1);
                    shown.insert(c.id);
                    t
                })
                .collect();
            if !tiles.is_empty() {
                rows.push(HomeRow { title: "Избранное", hint: "Цифра на клавиатуре сразу открывает канал", tiles, reshuffle: false });
            }
        }

        let tiles_for = |urls: Vec<String>, shown: &mut HashSet<i64>| -> Vec<HomeTile> {
            urls.iter()
                .filter_map(|u| by_url.get(u.as_str()))
                .filter(|c| shown.insert(c.id))
                .map(|c| Self::tile(c.id))
                .collect()
        };

        if cfg.typical && cfg.stats {
            let urls = home::top_urls(&home::typical_scores(&log, now, hour), ROW_LEN);
            let tiles = tiles_for(urls, &mut shown);
            if !tiles.is_empty() {
                rows.push(HomeRow { title: "Обычно в это время вы смотрите", hint: "", tiles, reshuffle: false });
            }
        }

        let frequent_urls = home::top_urls(&home::frequent_scores(&log, now), ROW_LEN + 4);
        if cfg.frequent && cfg.stats {
            let tiles = tiles_for(frequent_urls.clone(), &mut shown);
            let tiles: Vec<HomeTile> = tiles.into_iter().take(ROW_LEN).collect();
            if !tiles.is_empty() {
                rows.push(HomeRow { title: "Чаще всего вы смотрите", hint: "", tiles, reshuffle: false });
            }
        }

        if cfg.new {
            // Prefer groups the viewer already likes; never hidden groups; explain why each is offered.
            let liked: HashSet<&str> = frequent_urls
                .iter()
                .filter_map(|u| by_url.get(u.as_str()))
                .map(|c| c.group_title.as_str())
                .collect();
            let visible = |c: &&Channel| {
                !self.hidden_groups.contains(&c.group_title) && !c.is_favorite && !shown.contains(&c.id)
            };
            let on_air: Vec<&Channel> = self
                .channels
                .iter()
                .filter(visible)
                .filter(|c| self.current_and_next(c).0.is_some())
                .collect();
            let pool: Vec<&Channel> = if on_air.is_empty() {
                self.channels.iter().filter(visible).collect()
            } else {
                on_air
            };
            let mut pool = home::shuffled(pool, self.home_seed);
            pool.sort_by_key(|c| !liked.contains(c.group_title.as_str()));
            let tiles: Vec<HomeTile> = pool
                .into_iter()
                .take(ROW_LEN)
                .map(|c| {
                    let mut t = Self::tile(c.id);
                    let (cur, _, pct) = self.current_and_next(c);
                    t.note = match cur {
                        Some(_) if pct < 15 => "Только что началась".to_string(),
                        Some(_) => "Идёт сейчас".to_string(),
                        None => "Попробуйте".to_string(),
                    };
                    t
                })
                .collect();
            if !tiles.is_empty() {
                rows.push(HomeRow { title: "Попробуйте новое", hint: "Каналы, которые вы ещё не смотрели", tiles, reshuffle: true });
            }
        }

        // An information tile instead of one more channel: facts about the viewer and the catalog.
        let tz = i64::from(Local::now().offset().local_minus_utc());
        let with_archive = self
            .channels
            .iter()
            .filter(|c| c.has_archive())
            .count();
        let name_of = |u: &str| by_url.get(u).map(|c| c.name.clone());
        self.home_facts = home::facts(&log, now, tz, &name_of, self.channels.len(), with_archive);
        if cfg.facts && !self.home_facts.is_empty() {
            let mut info = Self::tile(0);
            info.info = true;
            match rows.first_mut() {
                Some(first) => first.tiles.insert(first.tiles.len().min(1), info),
                None => rows.push(HomeRow { title: "Для вас", hint: "", tiles: vec![info], reshuffle: false }),
            }
        }
        self.home_rows = rows;
        self.home_focus = (0, 0);
        self.fetch_missing_logos();
    }

    /// Downloads logos of visible tiles in one background thread (a few at a time, with time limits).
    fn fetch_missing_logos(&self) {
        let urls: Vec<String> = self
            .home_rows
            .iter()
            .flat_map(|r| r.tiles.iter())
            .filter_map(|t| self.channels.iter().find(|c| c.id == t.channel_id))
            .filter(|c| !c.tvg_logo.is_empty() && self.logo_cache.cached_path(&c.tvg_logo).is_none())
            .map(|c| c.tvg_logo.clone())
            .take(24)
            .collect();
        if urls.is_empty() {
            return;
        }
        let cache = Arc::clone(&self.logo_cache);
        let dirty = Arc::clone(&self.logos_dirty);
        std::thread::spawn(move || {
            for u in urls {
                if cache.fetch_and_cache(&u).is_some() {
                    dirty.store(true, Ordering::SeqCst);
                }
            }
        });
    }

    fn activate_tile(&mut self, row: usize, col: usize) {
        let Some(tile) = self.home_rows.get(row).and_then(|r| r.tiles.get(col)) else {
            return;
        };
        if tile.info {
            self.home_fact_idx += 1;
            return;
        }
        let id = tile.channel_id;
        let resume = tile.resume.clone();
        self.active_view = ActiveView::Player;
        if let Some(r) = resume {
            let ch = self.channels.iter().find(|c| c.id == id).cloned();
            let prog = ch.as_ref().and_then(|c| {
                self.db
                    .lock()
                    .ok()
                    .and_then(|g| g.get_epg_for_channel(&c.tvg_id, r.prog_start - 1, r.prog_start + 1).ok())
                    .and_then(|v| v.into_iter().find(|p| p.start_ts == r.prog_start))
            });
            if let (Some(ch), Some(prog)) = (ch, prog) {
                self.selected_channel_id = Some(ch.id);
                if self.start_archive_at(&ch, &prog, r.pos_secs) {
                    return;
                }
            }
        }
        self.tune_channel_by_id(id);
    }

    /// Keys on the home screen. Returns true when the key was used.
    pub(super) fn handle_home_key(&mut self, key: &str) -> bool {
        let (row, col) = self.home_focus;
        let rows = self.home_rows.len();
        match key {
            "left" | "right" | "up" | "down" if rows > 0 => {
                let sizes: Vec<usize> = self.home_rows.iter().map(|r| r.tiles.len()).collect();
                let cols = home::grid_layout(self.last_win_w).0;
                self.home_focus = home::move_focus(&sizes, cols, (row, col), key);
                self.home_scroll.scroll_to_item(self.home_focus.0);
                true
            }
            "c" => {
                self.cycle_catalog();
                true
            }
            "enter" | "space" => {
                if self.channels.is_empty() {
                    // First run: Enter presses the main (highlighted) button.
                    self.open_phone_setup();
                } else if rows == 0 {
                    self.settings_return = ActiveView::Home;
                    self.active_view = ActiveView::Settings;
                } else {
                    self.activate_tile(row, col);
                }
                true
            }
            "escape" => {
                self.leave_home();
                true
            }
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() && d != "0" => {
                let n = (d.as_bytes()[0] - b'0') as usize;
                let hit = self
                    .home_rows
                    .iter()
                    .enumerate()
                    .find_map(|(r, row)| row.tiles.iter().position(|t| t.digit == Some(n)).map(|c| (r, c)));
                if let Some((r, c)) = hit {
                    self.activate_tile(r, c);
                }
                true
            }
            _ => false,
        }
    }

    /// Counts a viewing once a channel was watched long enough. Called from the 0.5 s tick.
    pub(super) fn track_watch(&mut self) {
        let now = Self::now_ts();
        let active = self.active_view != ActiveView::Home && !self.paused;
        let hour = Local::now().hour() as i64;
        let Some(w) = self.watch_started.as_mut() else {
            return;
        };
        let dt = (now - w.last_tick).clamp(0, 2);
        w.last_tick = now;
        if active {
            w.secs += dt;
        }
        if !self.home_cfg.stats {
            return;
        }
        let Ok(g) = self.db.lock() else {
            return;
        };
        match w.row {
            None if w.secs >= MIN_WATCH_SECS => {
                w.row = g.log_watch(&w.url, now - w.secs, hour, w.secs).ok();
                w.saved = w.secs;
            }
            Some(row) if w.secs - w.saved >= 30 => {
                g.update_watch_secs(row, w.secs);
                w.saved = w.secs;
            }
            _ => {}
        }
    }

    /// Remembers where the viewer is inside an archive programme.
    pub(super) fn save_resume_now(&mut self) {
        if !self.home_cfg.stats || !self.is_playing_archive {
            return;
        }
        let (Some((url, prog)), Some(start)) = (self.archive_ctx.clone(), self.archive_start_ts) else {
            return;
        };
        let Some(ch) = self.channels.iter().find(|c| c.url == url) else {
            return;
        };
        let (pos, dur, _) = self.mpv.as_ref().map(|m| m.playback_progress()).unwrap_or((0.0, 0.0, 0.0));
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let rel = start - (prog.start_ts + shift) + pos as i64;
        let prog_len = prog.end_ts - prog.start_ts;
        let finished = rel >= prog_len - 60 || (dur > 1.0 && pos >= dur - 60.0);
        if let Ok(g) = self.db.lock() {
            if finished {
                g.delete_resume(&url, prog.start_ts);
            } else if rel > 60 {
                let _ = g.save_resume(&ResumeEntry {
                    channel_url: url,
                    prog_start: prog.start_ts,
                    prog_end: prog.end_ts,
                    title: prog.title.clone(),
                    pos_secs: rel,
                    updated_ts: Self::now_ts(),
                });
            }
        }
    }

    pub(super) fn toggle_flag(&mut self, key: &'static str) {
        let cfg = &mut self.home_cfg;
        let slot = match key {
            "home_resume" => &mut cfg.resume,
            "home_favorites" => &mut cfg.favorites,
            "home_typical" => &mut cfg.typical,
            "home_frequent" => &mut cfg.frequent,
            "home_new" => &mut cfg.new,
            "home_facts" => &mut cfg.facts,
            "stats_enabled" => &mut cfg.stats,
            "start_on_home" => &mut cfg.start_on_home,
            _ => return,
        };
        *slot = !*slot;
        let value = if *slot { "true" } else { "false" };
        if let Ok(g) = self.db.lock() {
            let _ = g.save_setting(key, value);
        }
    }

    pub(super) fn clear_statistics(&mut self) {
        if let Ok(g) = self.db.lock() {
            let _ = g.clear_watch_log();
        }
        self.status_msg = "История просмотров очищена".to_string();
    }

    fn home_tile_view(
        &self,
        row: usize,
        col: usize,
        tile: &HomeTile,
        tile_w: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.home_focus == (row, col);
        if tile.info {
            return self.home_info_tile(row, col, focused, tile_w, cx);
        }
        let Some(ch) = self.channels.iter().find(|c| c.id == tile.channel_id) else {
            return div().into_any_element();
        };
        let now = Self::now_ts();
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let (cur, _, _) = self.current_and_next(ch);
        let has_title = tile.resume.is_some() || cur.is_some();
        let (title, until, frac) = match (&tile.resume, cur) {
            (Some(r), _) => (r.title.clone(), String::new(), 0.0f32),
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
        let digit = tile.digit;
        let archive = ch.has_archive();
        let note = if tile.note.is_empty() { until } else { tile.note.clone() };

        let inner = div()
            .absolute()
            .when(focused, |d| {
                d.top(px(-LIFT))
                    .left(px(-LIFT))
                    .w(px(tile_w + 2.0 * LIFT))
                    .h(px(TILE_H + 2.0 * LIFT))
                    .shadow_lg()
            })
            .when(!focused, |d| d.top_0().left_0().w(px(tile_w)).h(px(TILE_H)))
            .p_3()
            .rounded_2xl()
            .bg(if focused { rgb(0x24456F) } else { rgb(0x161D29) })
            .border_2()
            .border_color(if focused { rgb(0x7DD3FC) } else { rgb(0x1F2735) })
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(52.0))
                            .h(px(52.0))
                            .flex_shrink_0()
                            .rounded_lg()
                            .bg(rgb(badge))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0xFFFFFF))
                            .child(if let Some(p) = logo_path {
                                img(p).w_full().h_full().rounded_lg().into_any_element()
                            } else {
                                initials.into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .max_h(px(56.0))
                            .overflow_hidden()
                            .line_clamp(2)
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xCBD5E1))
                            .child(name),
                    )
                    .when_some(digit, |d, n| {
                        d.child(
                            div()
                                .w(px(32.0))
                                .h(px(32.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(rgb(0x0B0E14))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_base()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(rgb(0xFBBF24))
                                .child(format!("{n}")),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(58.0))
                    .overflow_hidden()
                    .line_clamp(2)
                    .when(has_title, |d| {
                        d.text_xl().font_weight(gpui::FontWeight::BOLD).text_color(rgb(0xF8FAFC))
                    })
                    .when(!has_title, |d| d.text_lg().text_color(rgb(0x94A3B8)))
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .h(px(22.0))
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
                                    .text_base()
                                    .text_color(rgb(0xA8B5C7))
                                    .child(note),
                            )
                            // own spot in the bottom row: never over the name, the digit or the programme
                            .when(archive, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_2()
                                        .rounded_full()
                                        .bg(rgb(0x059669))
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(rgb(0xFFFFFF))
                                        .child("Архив"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(px(5.0))
                            .w_full()
                            .rounded_full()
                            .bg(rgb(0x0B0E14))
                            .when(frac > 0.0, |d| {
                                d.child(div().h_full().w(relative(frac)).rounded_full().bg(rgb(0x38BDF8)))
                            }),
                    ),
            )
            ;
        div()
            .id(("home-tile", row * 100 + col))
            .relative()
            .flex_shrink_0()
            .w(px(tile_w))
            .h(px(TILE_H))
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

    pub(super) fn render_home(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let empty = self.channels.is_empty();
        let mut buttons: Vec<gpui::AnyElement> = Vec::new();
        if self.watch_started.is_some() {
            buttons.push(self.bar_button("Вернуться к просмотру", Box::new(|t| t.leave_home()), cx));
        }
        if !empty {
            buttons.push(self.bar_button(
                "Все каналы",
                Box::new(|t| {
                    t.active_view = ActiveView::Player;
                    t.sidebar_visible = true;
                    if let Some(id) = t.selected_channel_id {
                        t.tune_channel_by_id(id);
                    }
                }),
                cx,
            ));
        }
        buttons.push(self.bar_button(
            "Настройки",
            Box::new(|t| {
                t.settings_return = ActiveView::Home;
                t.active_view = ActiveView::Settings;
            }),
            cx,
        ));
        let bar = self.top_bar("Главная", buttons, cx);

        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(bar)
            .when(
                self.import_in_progress.load(Ordering::SeqCst) || self.home_notice.is_some(),
                |d| {
                    d.child(
                        div()
                            .px_8()
                            .pb_3()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xFBBF24))
                            .child(if self.import_in_progress.load(Ordering::SeqCst) {
                                "Загружаем каналы и телепрограмму, это может занять минуту…".to_string()
                            } else {
                                self.home_notice.clone().unwrap_or_default()
                            }),
                    )
                },
            )
            .child(if empty {
                self.render_first_run(cx)
            } else {
                let max_y = f32::from(self.home_scroll.max_offset().y);
                let view_h = f32::from(self.home_scroll.bounds().size.height);
                let can_scroll = max_y > 4.0 && view_h > 0.0;
                let tile_w = home::grid_layout(self.last_win_w).1;
                let scroller = div()
                    .id("home-scroll")
                    .track_scroll(&self.home_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .min_w_0()
                    .pl_8()
                    .pr(px(64.0))
                    .pb_8()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(self.home_rows.iter().enumerate().map(|(r, row)| {
                        let accent = row_accent(row.title);
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_3()
                            // Each shelf sits on its own softly tinted panel with an accent colour.
                            .p_5()
                            .rounded_3xl()
                            .bg(gpui::rgba((accent << 8) | 0x12))
                            .border_1()
                            .border_color(gpui::rgba((accent << 8) | 0x30))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_4()
                                    .child(
                                        div()
                                            .w(px(8.0))
                                            .h(px(30.0))
                                            .rounded_full()
                                            .bg(rgb(accent)),
                                    )
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(accent))
                                            .child(row.title),
                                    )
                                    .when(!row.hint.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_lg()
                                                .text_color(rgb(0x94A3B8))
                                                .child(row.hint),
                                        )
                                    })
                                    .when(row.reshuffle, |d| {
                                        d.child(
                                            div()
                                                .px_5()
                                                .py_2()
                                                .rounded_full()
                                                .bg(rgb(0x1B2434))
                                                .hover(|s| s.bg(rgb(0x273244)))
                                                .text_base()
                                                .text_color(rgb(0xE2E8F0))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, _, cx| {
                                                        this.home_seed = this.home_seed.wrapping_add(1);
                                                        this.rebuild_home();
                                                        cx.notify();
                                                    }),
                                                )
                                                .child("Показать другие"),
                                        )
                                    }),
                            )
                            .child(self.render_grid(r, row, tile_w, cx))
                    }));
                // Scrollable content must look scrollable: a visible bar and a hint while more is below.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(scroller)
                    .when(can_scroll, |d| d.child(self.scroll_controls(&self.home_scroll, cx)))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_first_run(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // Low windows (540 px) must still show both buttons with their hints.
        let low = self.last_win_h < 700.0;
        // One main way (filled, with a light frame: Enter presses it) and one spare way (outlined).
        let way = |label: &'static str, hint: &'static str, main: bool, handler: Box<dyn Fn(&mut Self)>, cx: &mut Context<Self>| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w_full()
                        .h(px(if low { 60.0 } else { 76.0 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_2xl()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0xFFFFFF))
                        .cursor_pointer()
                        .when(main, |d| {
                            d.bg(rgb(0x2563EB)).border_4().border_color(rgb(0x93C5FD)).hover(|s| s.bg(rgb(0x3B82F6)))
                        })
                        .when(!main, |d| {
                            d.border_2().border_color(rgb(0x64748B)).hover(|s| s.bg(rgb(0x1E2738)).border_color(rgb(0xC0C8D2)))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                handler(this);
                                cx.notify();
                            }),
                        )
                        .child(label),
                )
                .child(div().text_lg().text_center().text_color(rgb(HINT)).child(hint))
        };
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .px_8()
            .child(
                div()
                    .w_full()
                    .max_w(px(820.0))
                    .when(low, |d| d.px_8().py_5()).when(!low, |d| d.p_10())
                    .rounded_2xl()
                    .bg(rgb(0x111620))
                    .border_1()
                    .border_color(rgb(0x1F2735))
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(low, |d| d.gap_3()).when(!low, |d| d.gap_6())
                    .child(
                        div()
                            .text_size(px(if low { 30.0 } else { 40.0 }))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Добро пожаловать"),
                    )
                    .child(
                        div()
                            .text_xl()
                            .text_center()
                            .text_color(rgb(HINT))
                            .child("Чтобы смотреть телевизор, добавьте список каналов. Ссылку на него даёт ваш провайдер."),
                    )
                    .child(way(
                        "Добавить каналы с телефона",
                        "Наведите камеру телефона на код и вставьте ссылку",
                        true,
                        Box::new(|t| t.open_phone_setup()),
                        cx,
                    ))
                    .child(way(
                        "Ввести ссылку вручную",
                        "Если ссылка уже есть на этом компьютере",
                        false,
                        Box::new(|t| {
                            t.settings_return = ActiveView::Home;
                            t.active_view = ActiveView::Settings;
                        }),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn flag_value(&self, key: &str) -> bool {
        let c = &self.home_cfg;
        match key {
            "home_resume" => c.resume,
            "home_favorites" => c.favorites,
            "home_typical" => c.typical,
            "home_frequent" => c.frequent,
            "home_new" => c.new,
            "home_facts" => c.facts,
            "stats_enabled" => c.stats,
            "start_on_home" => c.start_on_home,
            _ => false,
        }
    }

    /// One settings line for a stored on/off option.
    fn flag_row(&self, key: &'static str, title: &'static str, hint: &'static str, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.switch_row(
            title,
            hint,
            self.flag_value(key),
            cx.listener(move |this, _, _, cx| {
                this.toggle_flag(key);
                cx.notify();
            }),
        )
    }

    /// A title, a short explanation and a big switch (green = on). The whole line is the button.
    pub(super) fn switch_row(
        &self,
        title: &'static str,
        hint: &'static str,
        on: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        div()
            .min_h(px(64.0))
            .px_3()
            .py_2()
            .rounded_xl()
            .hover(|s| s.bg(rgb(0x161D29)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_lg().text_color(rgb(0xF8FAFC)).child(title))
                    .when(!hint.is_empty(), |d| {
                        d.child(div().text_base().text_color(rgb(HINT)).child(hint))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(110.0))
                            .text_right()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if on { rgb(0x6EE7B7) } else { rgb(HINT) })
                            .child(if on { "Включено" } else { "Выключено" }),
                    )
                    .child(
                        div()
                            .w(px(84.0))
                            .h(px(48.0))
                            .p(px(4.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .when(on, |d| d.justify_end())
                            .bg(if on { rgb(0x059669) } else { rgb(0x475569) })
                            .child(div().w(px(40.0)).h(px(40.0)).rounded_full().bg(rgb(0xF8FAFC))),
                    ),
            )
            .into_any_element()
    }

    /// Settings card: what the home screen shows, start-up behaviour, statistics.
    pub(super) fn render_home_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        settings_card("Главная страница")
            .child(self.flag_row("start_on_home", "При запуске открывать главную", "Если выключить, сразу включится последний канал", cx))
            .child(self.flag_row("home_resume", "Продолжить", "Последний канал и недосмотренные передачи", cx))
            .child(self.flag_row("home_favorites", "Избранное", "", cx))
            .child(self.flag_row("home_typical", "Обычно в это время вы смотрите", "", cx))
            .child(self.flag_row("home_frequent", "Чаще всего вы смотрите", "", cx))
            .child(self.flag_row("home_new", "Попробуйте новое", "Каналы, которые вы ещё не смотрели", cx))
            .child(self.flag_row("home_facts", "Интересные факты о просмотре", "Плитка с вашей статистикой на главной", cx))
            .child(self.flag_row("stats_enabled", "Запоминать, что вы смотрите", "Нужно для рядов выше. Хранится только на этом устройстве", cx))
            .child(
                div().pt_2().flex().child(big_btn(
                    "Очистить историю просмотров",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.clear_statistics();
                        cx.notify();
                    }),
                )),
            )
            .into_any_element()
    }


    /// Scroll controls that work with a mouse that only clicks (wheels are often unreliable):
    /// big up/down buttons and a bar that can be clicked and dragged. Put it inside a `relative`
    /// container next to the scrollable element that uses `handle`.
    pub(super) fn scroll_controls(&self, handle: &ScrollHandle, cx: &mut Context<Self>) -> gpui::AnyElement {
        let max_y = f32::from(handle.max_offset().y);
        let off_y = -f32::from(handle.offset().y);
        let view_h = f32::from(handle.bounds().size.height);
        if max_y <= 4.0 || view_h <= 0.0 {
            return div().into_any_element();
        }
        let button_h = 44.0;
        let track_h = (view_h - 2.0 * button_h - 16.0).max(40.0);
        let thumb_h = (track_h * view_h / (view_h + max_y)).clamp(36.0, track_h);
        let thumb_top = (off_y / max_y).clamp(0.0, 1.0) * (track_h - thumb_h).max(0.0);
        let page = (view_h * 0.8).max(200.0);

        let arrow = |label: &'static str, dy: f32, can: bool, cx: &mut Context<Self>| {
            let h = handle.clone();
            div()
                .w(px(44.0))
                .h(px(button_h))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_2xl()
                .font_weight(gpui::FontWeight::BOLD)
                .bg(if can { rgb(0x2563EB) } else { rgb(0x1B2434) })
                .text_color(if can { rgb(0xFFFFFF) } else { rgb(0x475569) })
                .when(can, |d| d.cursor_pointer().hover(|s| s.bg(rgb(0x3B82F6))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        scroll_by(&h, dy);
                        cx.notify();
                    }),
                )
                .child(label)
        };
        let (h_down, h_move) = (handle.clone(), handle.clone());
        // Track: click anywhere to jump there, press and drag to move (wide for a shaky mouse).
        let track = div()
            .w(px(28.0))
            .h(px(track_h))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    scroll_to_pointer(&h_down, f32::from(ev.position.y), track_h, thumb_h, button_h);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    scroll_to_pointer(&h_move, f32::from(ev.position.y), track_h, thumb_h, button_h);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(14.0))
                    .h_full()
                    .rounded_full()
                    .bg(rgb(0x161D29))
                    .child(
                        div()
                            .absolute()
                            .top(px(thumb_top))
                            .w_full()
                            .h(px(thumb_h))
                            .rounded_full()
                            .bg(rgb(0x94A3B8)),
                    ),
            );
        div()
            .absolute()
            .top_0()
            .right(px(4.0))
            .h(px(view_h))
            .block_mouse_except_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(arrow("▲", -page, off_y > 4.0, cx))
            .child(track)
            .child(arrow("▼", page, off_y < max_y - 4.0, cx))
            .into_any_element()
    }
}

fn scroll_by(h: &ScrollHandle, dy: f32) {
    let max = f32::from(h.max_offset().y);
    let target = (-f32::from(h.offset().y) + dy).clamp(0.0, max);
    h.set_offset(gpui::point(px(0.0), px(-target)));
}

/// Moves the content so the bar's thumb is centred on the pointer.
fn scroll_to_pointer(h: &ScrollHandle, pointer_y: f32, track_h: f32, thumb_h: f32, button_h: f32) {
    let max = f32::from(h.max_offset().y);
    let top = f32::from(h.bounds().origin.y) + button_h + 8.0;
    let span = (track_h - thumb_h).max(1.0);
    let frac = ((pointer_y - top - thumb_h / 2.0) / span).clamp(0.0, 1.0);
    h.set_offset(gpui::point(px(0.0), px(-frac * max)));
}

impl IptiviApp {
    /// One section of tiles: a grid that wraps onto new lines by window width (no sideways
    /// scrolling). The side padding leaves room for the lifted focused tile and its shadow.
    fn render_grid(&self, r: usize, row: &HomeRow, tile_w: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(home::GRID_GAP))
            .px(px(LIFT + 2.0))
            .py(px(LIFT + 2.0))
            .children(row.tiles.iter().enumerate().map(|(c, tile)| self.home_tile_view(r, c, tile, tile_w, cx)))
            .into_any_element()
    }
}

impl IptiviApp {
    /// The statistics tile: one fact at a time, a click shows the next one.
    fn home_info_tile(&self, row: usize, col: usize, focused: bool, tile_w: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let n = self.home_facts.len().max(1);
        let day = (Self::now_ts() / 86_400) as usize;
        let fact = self.home_facts.get((day + self.home_fact_idx) % n);
        let (title, body) = fact
            .map(|f| (f.title.to_string(), f.body.clone()))
            .unwrap_or_default();
        let inner = div()
            .absolute()
            .when(focused, |d| {
                d.top(px(-LIFT)).left(px(-LIFT)).w(px(tile_w + 2.0 * LIFT)).h(px(TILE_H + 2.0 * LIFT)).shadow_lg()
            })
            .when(!focused, |d| d.top_0().left_0().w(px(tile_w)).h(px(TILE_H)))
            .p_4()
            .rounded_2xl()
            .bg(if focused { rgb(0x1D4ED8) } else { rgb(0x1E3A8A) })
            .border_2()
            .border_color(if focused { rgb(0x93C5FD) } else { rgb(0x2563EB) })
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(0xBFDBFE))
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .pt_2()
                    .overflow_hidden()
                    .line_clamp(4)
                    .text_xl()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(body),
            )
            .child(
                div()
                    .text_base()
                    .text_color(rgb(0xBFDBFE))
                    .child(if n > 1 { "Нажмите: ещё факт" } else { "" }),
            );
        div()
            .id(("home-tile", row * 100 + col))
            .relative()
            .flex_shrink_0()
            .w(px(tile_w))
            .h(px(TILE_H))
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
}


/// Accent colour of a home shelf: the shelves differ by colour, the tiles inside stay calm.
fn row_accent(title: &str) -> u32 {
    if title.starts_with("Продолжить") {
        0x38BDF8
    } else if title.starts_with("Избранное") {
        0xFBBF24
    } else if title.starts_with("Обычно") {
        0xA78BFA
    } else if title.starts_with("Чаще") {
        0x34D399
    } else if title.starts_with("Попробуйте") {
        0xF472B6
    } else {
        0x94A3B8
    }
}
