//! Home screen: big tiles in rows (continue, favorites, "usually at this time",
//! "often watched", "try something new"), viewing statistics and "continue watching".
//! The statistics rules live in `crate::home` (pure, tested); this file connects them to the UI.

use super::*;
use crate::home::{self, KEEP_DAYS, MIN_WATCH_SECS, Shelf};
use crate::models::ResumeEntry;
use chrono::Timelike;

const ROW_LEN: usize = 10;
const FAVORITES_LEN: usize = 14;
/// Focused tile grows by this share of its size on every side (about 7 % in all: the tvOS lift).
const LIFT: f32 = 0.035;
/// Room around a grid for the lifted tile and its shadow.
const GRID_PAD: f32 = 12.0;
/// Captions inside tiles: light enough to read from the sofa.
const CAPTION: u32 = 0xC0C8D2;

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
        Self {
            url: url.to_string(),
            last_tick: now,
            secs: 0,
            saved: 0,
            row: None,
        }
    }
}

pub(super) struct HomeTile {
    channel_id: i64,
    /// An information tile (statistics), not a channel.
    info: bool,
    /// Caption on the tile ("Осталось 38 мин", "12 раз", "Только что началась").
    note: String,
    resume: Option<ResumeEntry>,
    /// Number key that opens this tile (favorites 1-9).
    digit: Option<usize>,
}

pub(super) struct HomeRow {
    kind: Shelf,
    title: String,
    /// Short explanation shown under the tiles (never next to the title).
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
        let from_watch = matches!(self.active_view, ActiveView::Player | ActiveView::EpgGrid);
        self.active_view = ActiveView::Home;
        self.refresh_epg_window();
        self.rebuild_home();
        // Back from watching: the focus stands on the tile the viewer left, not on the first one.
        if let (true, Some(id)) = (from_watch, self.selected_channel_id) {
            let found = self
                .home_rows
                .iter()
                .enumerate()
                .find_map(|(r, row)| row.tiles.iter().position(|t| t.channel_id == id).map(|c| (r, c)));
            if let Some(pos) = found {
                self.home_focus = pos;
                self.home_scroll.scroll_to_item(pos.0);
            }
        }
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
        let by_url: HashMap<&str, &Channel> = self.channels.iter().map(|c| (c.url.as_str(), c)).collect();
        let mut rows: Vec<HomeRow> = Vec::new();
        let mut shown: HashSet<i64> = HashSet::new();

        if cfg.resume {
            let mut tiles = Vec::new();
            if let Some(ch) = self
                .selected_channel_id
                .and_then(|id| self.channels.iter().find(|c| c.id == id))
            {
                let mut t = Self::tile(ch.id);
                if let (Some(p), _, _) = self.current_and_next(ch) {
                    t.note = home::left_words(p.end_ts + ch.tvg_shift_hours as i64 * 3600 - now);
                }
                tiles.push(t);
            }
            for r in resumes {
                if let Some(ch) = by_url.get(r.channel_url.as_str()) {
                    let mut t = Self::tile(ch.id);
                    t.note = home::left_words(r.prog_end - r.prog_start - r.pos_secs);
                    t.resume = Some(r);
                    tiles.push(t);
                }
            }
            if !tiles.is_empty() {
                rows.push(HomeRow {
                    kind: Shelf::Resume,
                    title: "Продолжить".into(),
                    hint: "",
                    tiles,
                    reshuffle: false,
                });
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
                rows.push(HomeRow {
                    kind: Shelf::Favorites,
                    title: "Избранное".into(),
                    hint: "Цифра на клавиатуре сразу включает канал",
                    tiles,
                    reshuffle: false,
                });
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
                rows.push(HomeRow {
                    kind: Shelf::Typical,
                    title: format!("В {hour}:00 вы обычно смотрите"),
                    hint: "",
                    tiles,
                    reshuffle: false,
                });
            }
        }

        let frequent_urls = home::top_urls(&home::frequent_scores(&log, now), ROW_LEN + 4);
        if cfg.frequent && cfg.stats {
            let tiles = tiles_for(frequent_urls.clone(), &mut shown);
            let url_of: HashMap<i64, &str> = self.channels.iter().map(|c| (c.id, c.url.as_str())).collect();
            let tiles: Vec<HomeTile> = tiles
                .into_iter()
                .take(ROW_LEN)
                .map(|mut t| {
                    let url = url_of.get(&t.channel_id).copied().unwrap_or("");
                    t.note = home::times_words(log.iter().filter(|w| w.0 == url).count());
                    t
                })
                .collect();
            if !tiles.is_empty() {
                rows.push(HomeRow {
                    kind: Shelf::Frequent,
                    title: "Чаще всего вы смотрите".into(),
                    hint: "",
                    tiles,
                    reshuffle: false,
                });
            }
        }

        if cfg.new {
            // Prefer groups the viewer already likes; never hidden groups; explain why each is offered.
            let liked: HashSet<&str> = frequent_urls
                .iter()
                .filter_map(|u| by_url.get(u.as_str()))
                .map(|c| c.group_title.as_str())
                .collect();
            let visible =
                |c: &&Channel| !self.hidden_groups.contains(&c.group_title) && !c.is_favorite && !shown.contains(&c.id);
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
                rows.push(HomeRow {
                    kind: Shelf::New,
                    title: "Попробуйте новое".into(),
                    hint: "Каналы, которые вы ещё не смотрели",
                    tiles,
                    reshuffle: true,
                });
            }
        }

        // An information tile instead of one more channel: facts about the viewer and the catalog.
        let tz = i64::from(Local::now().offset().local_minus_utc());
        let with_archive = self.channels.iter().filter(|c| c.has_archive()).count();
        let name_of = |u: &str| by_url.get(u).map(|c| c.name.clone());
        self.home_facts = home::facts(&log, now, tz, &name_of, self.channels.len(), with_archive);
        if cfg.facts && !self.home_facts.is_empty() {
            let mut info = Self::tile(0);
            info.info = true;
            // a calm block of its own at the end: facts are not channels
            rows.push(HomeRow {
                kind: Shelf::Facts,
                title: "Ваш просмотр".into(),
                hint: "",
                tiles: vec![info],
                reshuffle: false,
            });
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
                    .and_then(|g| {
                        g.get_epg_for_channel(&c.tvg_id, r.prog_start - 1, r.prog_start + 1)
                            .ok()
                    })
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
                let (cols, tile_w) = home::grid_layout(self.last_win_w, self.ui_k);
                let sizes: Vec<(usize, usize)> = self
                    .home_rows
                    .iter()
                    .map(|r| (r.tiles.len(), self.shelf_layout(r.kind, cols, tile_w).0))
                    .collect();
                self.home_focus = home::move_focus(&sizes, (row, col), key);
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
        let (pos, dur, _) = self
            .mpv
            .as_ref()
            .map(|m| m.playback_progress())
            .unwrap_or((0.0, 0.0, 0.0));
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

    pub(super) fn render_home(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let empty = self.channels.is_empty();
        let mut buttons: Vec<gpui::AnyElement> = Vec::new();
        if self.watch_started.is_some() {
            buttons.push(self.bar_button("Вернуться к просмотру", Box::new(|t| t.leave_home()), cx));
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
                (self.import_in_progress.load(Ordering::SeqCst) && (self.import_manual || empty))
                    || self.home_notice.is_some(),
                |d| {
                    d.child(
                        div()
                            .px_8()
                            .pb_3()
                            .child(if self.import_in_progress.load(Ordering::SeqCst) {
                                self.loading_banner()
                            } else {
                                div()
                                    .text_lg()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xFBBF24))
                                    .child(self.home_notice.clone().unwrap_or_default())
                                    .into_any_element()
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
                let layout = home::grid_layout(self.last_win_w, self.ui_k);
                let scroller = div()
                    .id("home-scroll")
                    .track_scroll(&self.home_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .min_w_0()
                    .pl_8()
                    .pr(self.u(64.0))
                    .pb_8()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(self.home_rows.iter().enumerate().map(|(r, row)| {
                        let (accent, icon) = shelf_look(row.kind);
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            // Each shelf sits on its own softly tinted panel; the colour is only an accent.
                            .p_5()
                            .rounded_3xl()
                            .bg(gpui::rgba((accent << 8) | 0x10))
                            .border_1()
                            .border_color(gpui::rgba((accent << 8) | 0x28))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        svg()
                                            .data(icon)
                                            .size(self.u(30.0))
                                            .flex_shrink_0()
                                            .text_color(rgb(accent)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .text_2xl()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(rgb(0xF8FAFC))
                                            .child(row.title.clone()),
                                    )
                                    .when(row.reshuffle, |d| {
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_5()
                                                .py_2p5()
                                                .rounded_full()
                                                .bg(rgb(0x1B2434))
                                                .hover(|s| s.bg(rgb(0x273244)))
                                                .text_lg()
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
                            .child(self.render_grid(r, row, layout, cx))
                            // the explanation goes under the tiles, never next to the title
                            .when(!row.hint.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(self.u(GRID_PAD))
                                        .text_base()
                                        .text_color(rgb(0xB4BECB))
                                        .child(row.hint),
                                )
                            })
                    }));
                // Scrollable content must look scrollable: a visible bar and a hint while more is below.
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(scroller)
                    .when(can_scroll, |d| {
                        d.child(self.scroll_controls_snap(&self.home_scroll, true, cx))
                    })
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_first_run(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        // Low windows (540 px) must still show both buttons with their hints.
        let low = self.last_win_h < 700.0;
        // One main way (filled, with a light frame: Enter presses it) and one spare way (outlined).
        let way = |label: &'static str,
                   hint: &'static str,
                   main: bool,
                   handler: Box<dyn Fn(&mut Self)>,
                   cx: &mut Context<Self>| {
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w_full()
                        .h(self.u(if low { 60.0 } else { 76.0 }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_2xl()
                        .text_2xl()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0xFFFFFF))
                        .cursor_pointer()
                        .when(main, |d| {
                            d.bg(rgb(0x2563EB))
                                .border_4()
                                .border_color(rgb(0x93C5FD))
                                .hover(|s| s.bg(rgb(0x3B82F6)))
                        })
                        .when(!main, |d| {
                            d.border_2()
                                .border_color(rgb(0x64748B))
                                .hover(|s| s.bg(rgb(0x1E2738)).border_color(rgb(0xC0C8D2)))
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
                    .max_w(self.u(820.0))
                    .when(low, |d| d.px_8().py_5())
                    .when(!low, |d| d.p_10())
                    .rounded_2xl()
                    .bg(rgb(0x111620))
                    .border_1()
                    .border_color(rgb(0x1F2735))
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(low, |d| d.gap_3())
                    .when(!low, |d| d.gap_6())
                    .child(
                        div()
                            .text_size(self.u(if low { 30.0 } else { 40.0 }))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Добро пожаловать"),
                    )
                    .child(
                        div().text_xl().text_center().text_color(rgb(HINT)).child(
                            "Чтобы смотреть телевизор, добавьте список каналов. Ссылку на него даёт ваш провайдер.",
                        ),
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
    fn flag_row(
        &self,
        key: &'static str,
        title: &'static str,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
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
            .min_h(self.u(64.0))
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
                            .w(self.u(110.0))
                            .text_right()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if on { rgb(0x6EE7B7) } else { rgb(HINT) })
                            .child(if on { "Включено" } else { "Выключено" }),
                    )
                    .child(
                        div()
                            .w(self.u(84.0))
                            .h(self.u(48.0))
                            .p(self.u(4.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .when(on, |d| d.justify_end())
                            .bg(if on { rgb(0x059669) } else { rgb(0x475569) })
                            .child(div().w(self.u(40.0)).h(self.u(40.0)).rounded_full().bg(rgb(0xF8FAFC))),
                    ),
            )
            .into_any_element()
    }

    /// Settings card: what the home screen shows, start-up behaviour, statistics.
    pub(super) fn render_home_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        settings_card("Главная страница")
            .child(self.flag_row(
                "start_on_home",
                "При запуске открывать главную",
                "Если выключить, сразу включится последний канал",
                cx,
            ))
            .child(self.flag_row(
                "home_resume",
                "Продолжить",
                "Последний канал и недосмотренные передачи",
                cx,
            ))
            .child(self.flag_row("home_favorites", "Избранное", "", cx))
            .child(self.flag_row("home_typical", "Обычно в это время вы смотрите", "", cx))
            .child(self.flag_row("home_frequent", "Чаще всего вы смотрите", "", cx))
            .child(self.flag_row("home_new", "Попробуйте новое", "Каналы, которые вы ещё не смотрели", cx))
            .child(self.flag_row(
                "home_facts",
                "Интересные факты о просмотре",
                "Плитка с вашей статистикой на главной",
                cx,
            ))
            .child(self.flag_row(
                "stats_enabled",
                "Запоминать, что вы смотрите",
                "Нужно для рядов выше. Хранится только на этом устройстве",
                cx,
            ))
            .child(div().pt_2().flex().child(big_btn(
                "Очистить историю просмотров",
                false,
                cx.listener(|this, _, _, cx| {
                    this.clear_statistics();
                    cx.notify();
                }),
            )))
            .into_any_element()
    }

    /// Scroll controls that work with a mouse that only clicks (wheels are often unreliable):
    /// big up/down buttons and a bar that can be clicked and dragged. Put it inside a `relative`
    /// container next to the scrollable element that uses `handle`.
    pub(super) fn scroll_controls(&self, handle: &ScrollHandle, cx: &mut Context<Self>) -> gpui::AnyElement {
        self.scroll_controls_snap(handle, false, cx)
    }

    /// Same, but with `snap` the arrows stop at the tops of the children (whole shelves).
    /// Only the snapping (home) controls grow with the interface scale: other screens reserve a
    /// fixed 52 px for them. shortcut: pass the scale explicitly once those screens scale their margin.
    pub(super) fn scroll_controls_snap(
        &self,
        handle: &ScrollHandle,
        snap: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.scroll_controls_with(handle, snap, 0.0, cx)
    }

    /// For lists of equal rows: the arrows move by whole rows (`pitch` px), so no row is cut in half.
    pub(super) fn scroll_controls_rows(
        &self,
        handle: &ScrollHandle,
        pitch: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.scroll_controls_with(handle, false, pitch, cx)
    }

    fn scroll_controls_with(
        &self,
        handle: &ScrollHandle,
        snap: bool,
        pitch: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let k = self.ui_k;
        let max_y = f32::from(handle.max_offset().y);
        let off_y = -f32::from(handle.offset().y);
        let view_h = f32::from(handle.bounds().size.height);
        if max_y <= 4.0 || view_h <= 0.0 {
            return div().into_any_element();
        }
        let button_h = 44.0 * k;
        // the column gap is `gap_2` (rem), so it follows the interface scale on every screen
        let gap = 8.0 * self.ui_k;
        let track_h = (view_h - 2.0 * button_h - 2.0 * gap).max(40.0);
        let thumb_h = (track_h * view_h / (view_h + max_y)).clamp(36.0, track_h);
        let thumb_top = (off_y / max_y).clamp(0.0, 1.0) * (track_h - thumb_h).max(0.0);
        let page = (view_h * 0.8).max(200.0);

        let arrow = |label: &'static str, dy: f32, can: bool, cx: &mut Context<Self>| {
            let h = handle.clone();
            div()
                .w(px(button_h))
                .h(px(button_h))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_2xl()
                .font_weight(gpui::FontWeight::BOLD)
                .bg(if can { rgb(0x334155) } else { rgb(0x1B2434) })
                .text_color(if can { rgb(0xFFFFFF) } else { rgb(0x475569) })
                .when(can, |d| d.cursor_pointer().hover(|s| s.bg(rgb(0x475569))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        if pitch > 0.0 {
                            rows_by(&h, dy, pitch);
                        } else if snap {
                            snap_by(&h, dy);
                        } else {
                            scroll_by(&h, dy);
                        }
                        cx.notify();
                    }),
                )
                .child(label)
        };
        let (h_down, h_move) = (handle.clone(), handle.clone());
        // Track: click anywhere to jump there, press and drag to move (wide for a shaky mouse).
        let track = div()
            .w(px(28.0 * k))
            .h(px(track_h))
            .flex_shrink_0()
            .flex()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    scroll_to_pointer(&h_down, f32::from(ev.position.y), track_h, thumb_h, button_h + gap);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |_, ev: &gpui::MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    scroll_to_pointer(&h_move, f32::from(ev.position.y), track_h, thumb_h, button_h + gap);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(14.0 * k))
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

/// Scrolls by whole rows of `pitch` px and lands exactly on a row top.
fn rows_by(h: &ScrollHandle, dy: f32, pitch: f32) {
    let max = f32::from(h.max_offset().y);
    let off = -f32::from(h.offset().y);
    let rows = (dy.abs() / pitch).floor().max(1.0);
    let target = if dy > 0.0 {
        ((off / pitch).floor() + rows) * pitch
    } else {
        ((off / pitch).ceil() - rows) * pitch
    };
    h.set_offset(gpui::point(px(0.0), px(-target.clamp(0.0, max))));
}

fn scroll_by(h: &ScrollHandle, dy: f32) {
    let max = f32::from(h.max_offset().y);
    let target = (-f32::from(h.offset().y) + dy).clamp(0.0, max);
    h.set_offset(gpui::point(px(0.0), px(-target)));
}

/// Scrolls by about `dy` but stops at the top of a child, so a shelf is never cut through its title.
fn snap_by(h: &ScrollHandle, dy: f32) {
    let top = f32::from(h.bounds().origin.y);
    let tops: Vec<f32> = (0..)
        .map_while(|i| h.bounds_for_item(i))
        .map(|b| f32::from(b.origin.y) - top)
        .collect();
    let off = -f32::from(h.offset().y);
    let max = f32::from(h.max_offset().y);
    let target = home::snap_scroll(&tops, off, dy.abs(), max, dy > 0.0);
    h.set_offset(gpui::point(px(0.0), px(-target)));
}

/// Moves the content so the bar's thumb is centred on the pointer.
fn scroll_to_pointer(h: &ScrollHandle, pointer_y: f32, track_h: f32, thumb_h: f32, above: f32) {
    let max = f32::from(h.max_offset().y);
    let top = f32::from(h.bounds().origin.y) + above;
    let span = (track_h - thumb_h).max(1.0);
    let frac = ((pointer_y - top - thumb_h / 2.0) / span).clamp(0.0, 1.0);
    h.set_offset(gpui::point(px(0.0), px(-frac * max)));
}

impl IptiviApp {
    fn shelf_layout(&self, kind: Shelf, cols: usize, tile_w: f32) -> (usize, f32, f32) {
        home::shelf_layout(kind, cols, tile_w, self.ui_k, self.last_win_h < 640.0)
    }

    /// One section of tiles: a grid that wraps onto new lines by window width (no sideways
    /// scrolling). Every shelf has its own tile shape; the padding leaves room for the lifted tile.
    fn render_grid(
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

/// Accent colour and icon of a home shelf: the shape of the tiles tells the shelves apart,
/// the colour is only a quiet accent.
fn shelf_look(kind: Shelf) -> (u32, &'static [u8]) {
    match kind {
        Shelf::Resume => (0x38BDF8, icons::PLAY),
        Shelf::Favorites => (0xFBBF24, icons::STAR_FULL),
        Shelf::Typical => (0xA78BFA, icons::GUIDE),
        Shelf::Frequent => (0x34D399, icons::ALL_TV),
        Shelf::New => (0xF472B6, icons::SEARCH),
        Shelf::Facts => (0x94A3B8, icons::TV),
    }
}
