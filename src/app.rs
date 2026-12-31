mod archive;
mod bar_info;
mod bar_layout;
mod bar_timeline;
mod bottom_bar;
mod captions;
mod catalog_view;
mod chrome;
mod drawer;
mod epg_view;
mod habits;
mod home_tiles;
mod home_view;
mod import;
mod keys;
mod marquee;
mod phone_view;
mod playback;
mod render;
mod report_view;
mod reserve_mode;
pub(crate) mod scale;
mod scroll;
mod state;
pub(crate) use import::{MAX_M3U_BYTES, MAX_XMLTV_BYTES, open_location_reader};
mod seek;
mod settings_form;
mod settings_size;
mod settings_view;
mod sidebar;
use bar_layout::{BarLayout, BarWants};
use seek::{LiveButton, SeekState, format_signed_delta, seek_amounts};
mod textfield;
mod volume;
use catalog_view::{HINT, big_btn, choice_btn, settings_card};

/// Height of the player bar: the line of words (28) + the timeline (44, a click zone) + the buttons (68).
const BOTTOM_BAR_H: f32 = 140.0;
/// The panel stays at least this long after the last action (seconds).
const OSD_MIN_SECS: i64 = 8;
/// Height of one channel row in the left list (the same for all rows); the card is 6 px shorter.
const CHANNEL_ROW_H: f32 = 78.0;
/// Caption grey: light enough to read on the dark background.
const CAPTION: u32 = crate::theme::TEXT_MUTED;

use crate::catchup::{build_catchup_url, build_catchup_url_at};
use crate::db::Database;
use crate::icons;
use crate::logger;
use crate::logos::{LogoCache, default_cache_dir};
use crate::models::{Channel, EpgProgram, PlaylistSource};
use crate::player::{MpvEngine, X11VideoSurface};
use crate::search::{GroupFilter, extract_groups, filter_channel_indices, picker_after_edit, search_everywhere};

/// One row of the channel list: a section title ("В избранном · 2") or a channel (position in `cached_filtered`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListRow {
    Header(&'static str, usize),
    Channel(usize),
}
use crate::textedit;
use chrono::{DateTime, Local, Utc};
use flate2::read::GzDecoder;
use gpui::{
    App, Context, FocusHandle, Focusable, IntoElement, KeyDownEvent, MouseButton, Render, ScrollHandle, ScrollStrategy,
    SharedString, UniformListScrollHandle, Window, div, img, prelude::*, px, relative, rgb, svg, uniform_list,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
enum ActiveView {
    Home,
    Phone,
    Player,
    EpgGrid,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum FocusedInput {
    None,
    Search,
    CatalogName,
    M3uInput,
    XmltvInput,
    XtreamServer,
    XtreamUser,
    XtreamPass,
}

pub struct IptiviApp {
    db: Arc<Mutex<Database>>,
    logo_cache: Arc<LogoCache>,
    mpv: Option<Arc<MpvEngine>>,
    x11_surface: Option<X11VideoSurface>,
    channels: Vec<Channel>,
    cached_initials: Vec<String>,
    cached_groups: Vec<(String, usize)>,
    cached_filtered: Vec<usize>,
    /// What the channel list draws: section titles and positions in `cached_filtered`.
    cached_rows: Vec<ListRow>,
    /// A typed query searches the whole catalog (true) or only the open group / favorites (false).
    search_everywhere: bool,
    sources: Vec<PlaylistSource>,
    hidden_groups: HashSet<String>,
    group_filter: GroupFilter,
    sidebar_visible: bool,
    show_group_picker: bool,
    search_query: String,
    active_view: ActiveView,
    focused_input: FocusedInput,
    input_cursor: usize,
    /// Other end of the selection in the focused field (the cursor is the moving end).
    selection_anchor: Option<usize>,
    /// Horizontal scroll of the focused field in pixels (see `textfield`).
    input_scroll: std::rc::Rc<std::cell::Cell<f32>>,
    field_geoms: textfield::Geoms,
    field_dragging: bool,
    m3u_input: String,
    xmltv_input: String,
    xtream_server: String,
    xtream_user: String,
    xtream_pass: String,
    status_msg: String,
    selected_channel_id: Option<i64>,
    prev_channel_id: Option<i64>,
    channel_num_buf: String,
    channel_num_deadline: Option<std::time::Instant>,
    epg_window: HashMap<String, Vec<EpgProgram>>,
    channel_epg: Vec<EpgProgram>,
    epg_offset_hours: i64,
    epg_scroll_handle: UniformListScrollHandle,
    channels_scroll_handle: UniformListScrollHandle,
    /// The channel row under the pointer (its long lines run, see `marquee.rs`).
    hover_channel: Option<i64>,
    /// Developer view `player-pause`: press pause by itself at this moment.
    dev_pause_at: Option<std::time::Instant>,
    /// `--view player-zap`: next channel after ~8 s (to film the switch).
    dev_zap_at: Option<std::time::Instant>,
    inspected_epg: Option<(i64, String, EpgProgram, Option<String>)>,
    osd_visible: bool,
    /// Full screen: the channel list slid over the picture from the left edge.
    drawer_open: bool,
    /// The list was opened by the pointer at the left edge (then it closes when the pointer leaves).
    drawer_hover: bool,
    was_fullscreen: bool,
    osd_hide_at_ts: Option<i64>,
    last_osd_mouse_at: std::time::Instant,
    /// The last key press: the blurred picture for the next switch is made only while somebody is active.
    last_key_at: std::time::Instant,
    last_buffering: bool,
    last_reconnecting: bool,
    fullscreen: bool,
    paused: bool,
    screen_lock: crate::screenlock::ScreenLock,
    is_playing_archive: bool,
    hover_scrubber_frac: Option<f32>,
    /// The pointer is on the player bar: the panel does not fade.
    bar_hovered: bool,
    muted: bool,
    volume: i64,
    hwdec_mode: String,
    auto_refresh_hours: u32,
    /// Reserve viewing (see `reserve.rs`, `app/reserve_mode.rs`): the saved choice, the one for this channel
    /// only, and the state of the stream that is on screen.
    reserve_minutes: u32,
    reserve_temp: Option<u32>,
    reserve_filling: bool,
    reserve_fill_since: Option<std::time::Instant>,
    reserve_samples: std::collections::VecDeque<(f64, f64)>,
    reserve_trend: crate::reserve::Trend,
    reserve_stalls: crate::reserve::StallWindow,
    reserve_grace_until: std::time::Instant,
    reserve_offer: bool,
    reserve_declined: Option<(i64, std::time::Instant)>,
    reserve_last_log: std::time::Instant,
    reserve_epoch: std::time::Instant,
    reserve_last_sec: u64,
    /// Developer view `player-reserve`: a made-up reserve depth for looking at the screens.
    reserve_dev_secs: Option<u64>,
    show_osd_on_switch: bool,
    last_maintenance_ts: i64,
    last_cleanup_ts: i64,
    last_auto_refresh_try: i64,
    /// Short message for the viewer (why a rewind is not possible, etc.) with its expiry time.
    hint: Option<(String, i64)>,
    /// Wall-clock second where the running archive stream began (stream position 0).
    archive_start_ts: Option<i64>,
    /// Wall-clock end of the archive programme; in the future while it is still on air,
    /// and then nothing past `now` can be played.
    archive_end_ts: i64,
    /// Channel url and programme of the running archive (for "continue watching" and "from the start").
    archive_ctx: Option<(String, EpgProgram)>,
    /// Filled by the background search for a working archive address (see `app/archive.rs`).
    archive_ready: Arc<Mutex<Option<archive::ArchiveReady>>>,
    archive_gen: Arc<std::sync::atomic::AtomicU64>,
    archive_pending: bool,
    /// How far behind the real clock the LIVE picture is (seconds). Live HLS starts at the
    /// beginning of its 60 s window, so the picture is ~50 s old; rewinds count from the picture.
    live_latency: i64,
    /// Wall-clock time where the running live stream started (position 0), when known.
    live_anchor: Option<i64>,
    live_gen: Arc<std::sync::atomic::AtomicU64>,
    /// Live, without a recording: where the picture was (and when) as the viewer left the live edge by a
    /// pause or a rewind in the buffer. None = at the edge. See `behind_live_secs`.
    live_mark: Option<(f64, std::time::Instant)>,
    /// What the live button showed at the last tick (a change asks for a redraw).
    live_button_seen: seek::LiveButton,
    /// Developer views (`IPTIVI_BEHIND=<seconds>` with `--view player*`): pretend to be that far behind live.
    behind_dev_secs: Option<i64>,
    live_anchor_slot: Arc<Mutex<Option<(String, i64)>>>,
    /// Big clock over the video after a rewind: until when, and whether it is on screen.
    big_time_until: i64,
    big_time_shown: bool,
    /// A rewind that is still being opened: (wanted moment, when it was asked). Presses in a
    /// row add up from it instead of from the old stream that keeps playing meanwhile.
    archive_target: Option<(i64, i64)>,
    /// When the pause started and which wall-clock moment was on screen then.
    pause_started_ts: Option<i64>,
    paused_at_wall: Option<i64>,
    last_archive_wall: i64,
    archive_retry_ts: i64,
    /// After a rewind inside the buffer: (position before, seconds asked, when).
    seek_check: Option<(f64, f64, std::time::Instant)>,
    home_cfg: home_view::HomeConfig,
    home_rows: Vec<home_view::HomeRow>,
    home_focus: (usize, usize),
    home_seed: u64,
    home_facts: Vec<crate::home::Fact>,
    /// Programme guide: the list takes the whole screen (no video), for reading long titles.
    epg_expanded: bool,
    /// Window size from the last frame (layout decisions that `&self` code needs).
    last_win_w: f32,
    last_win_h: f32,
    /// UI scale actually in force: auto(height) x viewer's choice, capped by the width (`app/scale.rs`).
    ui_k: f32,
    /// Viewer's multiplier 1.0..2.0 (saved), and the `--ui-scale` override that is never saved.
    ui_scale: f32,
    ui_scale_override: Option<f32>,
    /// Settings: keep the panel on screen; less motion (no spinner, no marquee).
    keep_panel: bool,
    reduce_motion: bool,
    /// Settings: the long lists (groups, keys) and the login form are folded until asked for.
    settings_groups_open: bool,
    settings_keys_open: bool,
    xtream_open: bool,
    add_form_open: bool,
    home_fact_idx: usize,
    home_scroll: ScrollHandle,
    /// What is being watched now (counted in the statistics after two minutes).
    watch_started: Option<home_view::WatchSession>,
    logos_dirty: Arc<AtomicBool>,
    last_epg_refresh_ts: i64,
    last_resume_save: i64,
    /// Where the settings screen returns to.
    settings_return: ActiveView,
    settings_scroll: ScrollHandle,
    /// Guide: the programme (id) whose full description is open in place of the list.
    epg_desc_open: Option<i64>,
    epg_desc_scroll: ScrollHandle,
    /// Id of the catalog (source) whose channels are on screen.
    active_catalog: Option<i64>,
    /// Name field of the add/edit form and the catalog being edited (None = adding a new one).
    catalog_name_input: String,
    editing_catalog: Option<i64>,
    /// The running load was started by the viewer (not by the automatic refresh).
    import_manual: bool,
    /// Catalog whose "delete" was pressed once (confirmed by a second press within 5 s).
    pending_delete: Option<(i64, i64)>,
    pending_delete_name: String,
    /// Until when (unix seconds) a second press of "Очистить историю просмотров" counts as confirmed.
    pending_clear_stats: Option<i64>,
    /// The first-run hint was shown and closed.
    intro_seen: bool,
    cursor_hidden: bool,
    /// What the captions over the picture looked like when last sent (see `captions.rs`).
    caption_key: String,
    /// Black bars around the picture (top, bottom) and when they were last asked of mpv.
    caption_margins: (Option<[u32; 6]>, std::time::Instant),
    /// The window is in front (the pointer may be hidden only then).
    window_active: bool,
    /// The provider's server did not answer the last check: no internet.
    offline: bool,
    /// Something the person should know and cannot fix in the player (old list, full disk, no video engine).
    care_note: Option<String>,
    net_probe: Arc<AtomicU8>,
    last_net_check: std::time::Instant,
    /// A line in the settings screen: what went wrong or what is happening.
    settings_notice: Option<String>,
    /// The problem report: written by a thread, picked up on the tick, shown in the settings.
    report_slot: Arc<Mutex<Option<report_view::ReportResult>>>,
    report_busy: Arc<AtomicBool>,
    report_result: Option<report_view::ReportResult>,
    /// "Open folder" runs in a thread too: (worked, words for the settings card).
    open_slot: Arc<Mutex<Option<(bool, String)>>>,
    open_note: Option<(bool, String)>,
    phone_setup: Option<crate::phone_setup::PhoneSetup>,
    phone_qr: Option<phone_view::QrGrid>,
    phone_error: Option<String>,
    /// A link came from the phone: the phone screen now shows the loading and its result.
    phone_received: bool,
    /// One line for the home screen: result of the last playlist loading.
    home_notice: Option<String>,
    focus_handle: FocusHandle,
    import_in_progress: Arc<AtomicBool>,
    /// 0 = reading the channel list, 1 = loading the guide (shown while a list loads).
    import_stage: Arc<std::sync::atomic::AtomicU8>,
    import_started: Option<std::time::Instant>,
    /// When the picture stopped to wait for data (to say so when it takes too long).
    buffering_since: Option<std::time::Instant>,
    import_result: Arc<Mutex<Option<Result<String, String>>>>,
    _single_guard: Option<crate::single_instance::SingleInstanceGuard>,
    raise_requested: Arc<AtomicBool>,
    pending_raise: bool,
}

impl IptiviApp {
    pub fn stop_player(&mut self) {
        self.commit_pending_delete();
        if let Some(m) = &self.mpv {
            m.stop_and_wait();
        }
        if self.cursor_hidden
            && let Some(s) = &self.x11_surface
        {
            s.set_cursor_hidden(false);
        }
        if let Some(m) = &self.mpv {
            m.stop();
        }
    }

    fn try_create_x11_surface(window: &Window) -> Option<X11VideoSurface> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Xlib(h) => X11VideoSurface::new(h.window as u32, 280, 0, 640, 480).ok(),
            RawWindowHandle::Xcb(h) => X11VideoSurface::new(h.window.get(), 280, 0, 640, 480).ok(),
            _ => None,
        }
    }

    fn sidebar_width_for_window(win_w: f32, k: f32) -> f32 {
        let wide = k * if win_w >= 1600.0 {
            470.0
        } else if win_w >= 1024.0 {
            420.0
        } else if win_w >= 780.0 {
            380.0
        } else {
            270.0
        };
        // A big interface scale must not eat the window: the right side keeps at least 55 %.
        if k > 1.2 { wide.min(win_w * 0.45) } else { wide }
    }

    /// A pixel size that grows with the UI scale: use it for fixed sizes instead of `px(..)`.
    pub(crate) fn u(&self, v: f32) -> gpui::Pixels {
        px(v * self.ui_k)
    }

    /// Player bar height in logical px (whole pixels: the video window below/above it is cut to match).
    fn bar_h(&self) -> f32 {
        (BOTTOM_BAR_H * self.ui_k).round()
    }

    fn epg_is_expanded(&self) -> bool {
        // Also when a big interface scale leaves under 900 scale-1 px: card and list then get the full width.
        self.epg_expanded || self.last_win_w < 1000.0 || self.last_win_w / self.ui_k < 900.0
    }

    /// Guide rows with two-line titles: only in the wide "Вся программа" view (narrow windows need the room).
    fn epg_tall_rows(&self) -> bool {
        self.epg_expanded && self.last_win_w >= 1000.0
    }

    /// Guide screen: the 16:9 video in the top-left corner of the right column (logical px).
    /// The programme card takes the rest of that row; it keeps at least 340 px.
    fn epg_video_size(win_w: f32, win_h: f32, sidebar_w: f32, k: f32) -> (f32, f32) {
        let col_w = (win_w - sidebar_w).max(200.0);
        let stage_h = (win_h - (BOTTOM_BAR_H * k).round()).max(200.0);
        let mut h = (stage_h * 0.36).clamp(150.0 * k, 420.0 * k);
        let mut w = h * 16.0 / 9.0;
        let max_w = (col_w - 340.0 * k).max(col_w * 0.5);
        if w > max_w {
            w = max_w;
            h = w * 9.0 / 16.0;
        }
        (w.floor(), h.floor())
    }

    /// Sidebar width as it is drawn now (0 when hidden or in full screen).
    fn sidebar_px(&self, win_w: f32) -> f32 {
        if self.fullscreen || !self.sidebar_visible {
            0.0
        } else {
            Self::sidebar_width_for_window(win_w, self.ui_k)
        }
    }

    /// Width of the channel drawer over the picture (full screen only, 0 when closed).
    fn drawer_px(&self, win_w: f32) -> f32 {
        if self.fullscreen && self.drawer_open && self.active_view == ActiveView::Player {
            Self::sidebar_width_for_window(win_w, self.ui_k)
        } else {
            0.0
        }
    }

    fn sync_video_bounds(&self, window: &Window) {
        let Some(surface) = &self.x11_surface else {
            return;
        };
        if matches!(
            self.active_view,
            ActiveView::Settings | ActiveView::Home | ActiveView::Phone
        ) || (self.active_view == ActiveView::EpgGrid && self.epg_is_expanded())
        {
            surface.set_bounds(0, 0, 1, 1, false, (0, 0));
            return;
        }
        let vp = window.viewport_size();
        let scale = window.scale_factor();
        let win_w_logical = f32::from(vp.width);
        let win_h_logical = f32::from(vp.height);
        let win_w = (win_w_logical * scale) as i32;
        let win_h = (win_h_logical * scale) as i32;
        let sidebar_logical = self.sidebar_px(win_w_logical);
        let sidebar_w = (sidebar_logical * scale) as i32;
        let (vw, vh) = if self.active_view == ActiveView::EpgGrid {
            // Must match the box drawn in render() for the guide screen.
            let (w, h) = Self::epg_video_size(win_w_logical, win_h_logical, sidebar_logical, self.ui_k);
            ((w * scale).max(1.0) as u32, (h * scale).max(1.0) as u32)
        } else {
            let bottom_h = if self.fullscreen {
                0
            } else {
                (self.bar_h() * scale) as i32
            };
            ((win_w - sidebar_w).max(1) as u32, (win_h - bottom_h).max(1) as u32)
        };
        // In full screen the control bar is drawn over the picture while the controls are shown.
        let clip = if self.fullscreen && self.osd_visible && self.active_view != ActiveView::EpgGrid {
            (self.bar_h() * scale) as u32
        } else {
            0
        };
        let clip_left = (self.drawer_px(win_w_logical) * scale) as u32;
        surface.set_bounds(sidebar_w, 0, vw, vh, true, (clip, clip_left));
    }

    fn now_ts() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    fn rebuild_all_caches(&mut self) {
        self.cached_initials = self.channels.iter().map(|c| channel_initials(&c.name)).collect();
        self.cached_groups = extract_groups(&self.channels);
        self.rebuild_filtered_cache();
    }

    /// A query on the channel list searches the whole catalog (favorites first, then the rest), like the
    /// search in Apple TV; "only here" limits it to the open group or the favorites.
    fn search_in_sections(&self) -> bool {
        !self.search_query.trim().is_empty() && self.search_everywhere && !self.show_group_picker
    }

    fn rebuild_filtered_cache(&mut self) {
        self.cached_rows.clear();
        if self.search_in_sections() {
            let (found, favs) = search_everywhere(&self.channels, &self.hidden_groups, &self.search_query);
            if favs > 0 {
                self.cached_rows.push(ListRow::Header("В избранном", favs));
            }
            self.cached_rows.extend((0..favs).map(ListRow::Channel));
            if found.len() > favs {
                self.cached_rows.push(ListRow::Header("Все каналы", found.len() - favs));
            }
            self.cached_rows.extend((favs..found.len()).map(ListRow::Channel));
            self.cached_filtered = found;
        } else {
            self.cached_filtered = filter_channel_indices(
                &self.channels,
                &self.hidden_groups,
                &self.group_filter,
                &self.search_query,
            );
            self.cached_rows
                .extend((0..self.cached_filtered.len()).map(ListRow::Channel));
        }
    }

    /// The row of the list that shows position `list_idx` of `cached_filtered` (section titles are rows too).
    fn row_of(&self, list_idx: usize) -> usize {
        self.cached_rows
            .iter()
            .position(|r| *r == ListRow::Channel(list_idx))
            .unwrap_or(list_idx)
    }

    fn refresh_epg_window(&mut self) {
        let now = Self::now_ts();
        let start = now - 3600;
        let end = now + 4 * 3600;
        if let Ok(guard) = self.db.lock()
            && let Ok(map) = guard.get_epg_window(&[], start, end)
        {
            self.epg_window = map;
        }
        self.refresh_channel_epg();
    }

    fn refresh_channel_epg(&mut self) {
        let Some(ch) = self
            .selected_channel_id
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
        else {
            self.channel_epg.clear();
            return;
        };
        let shift_secs = (ch.tvg_shift_hours as i64) * 3600;
        let today_local = Local::now().date_naive();
        let target_date = today_local + chrono::Duration::days(self.epg_offset_hours);
        let day_start = target_date
            .and_hms_opt(0, 0, 0)
            .and_then(|ndt| ndt.and_local_timezone(Local).single())
            .map(|dt| dt.timestamp() - shift_secs)
            .unwrap_or_else(|| Self::now_ts() - 86_400);
        let day_end = day_start + 86_400;

        if let Ok(guard) = self.db.lock() {
            self.channel_epg = guard
                .get_epg_for_channel(&ch.tvg_id, day_start, day_end)
                .unwrap_or_default();
        }
        if self.epg_offset_hours == 0 && !self.channel_epg.is_empty() {
            let now = Self::now_ts();
            let target_idx = self
                .channel_epg
                .iter()
                .position(|p| p.start_ts + shift_secs <= now && p.end_ts + shift_secs > now)
                .or_else(|| self.channel_epg.iter().position(|p| p.start_ts + shift_secs > now))
                .unwrap_or(self.channel_epg.len().saturating_sub(1));
            // The top of a row sits exactly at the top of the list, so no row is cut in half;
            // two earlier programmes stay visible above the current one.
            self.epg_scroll_handle
                .scroll_to_item(target_idx.saturating_sub(2), ScrollStrategy::Top);
        } else {
            self.epg_scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn current_and_next(&self, ch: &Channel) -> (Option<&EpgProgram>, Option<&EpgProgram>, u8) {
        let now = Self::now_ts();
        let Some(list) = self.epg_window.get(&ch.tvg_id) else {
            return (None, None, 0);
        };
        let mut current = None;
        let mut next = None;
        for p in list {
            if p.start_ts <= now && p.end_ts > now {
                current = Some(p);
            } else if p.start_ts > now && next.is_none() {
                next = Some(p);
            }
        }
        let pct = if let Some(c) = current {
            let dur = (c.end_ts - c.start_ts).max(1);
            let elapsed = (now - c.start_ts).clamp(0, dur);
            ((elapsed * 100) / dur) as u8
        } else {
            0
        };
        (current, next, pct)
    }

    /// Shows the panel for `secs` (never less than `OSD_MIN_SECS`); it does not fade while the pointer is on
    /// it, on a pause, or with "Не прятать панель" (`panel_held`).
    fn trigger_auto_osd(&mut self, secs: i64) {
        self.osd_visible = true;
        let secs = if self.panel_held() {
            3600
        } else {
            secs.max(OSD_MIN_SECS)
        };
        self.osd_hide_at_ts = Some(Self::now_ts() + secs);
    }

    fn commit_channel_number(&mut self) {
        self.channel_num_deadline = None;
        let raw = std::mem::take(&mut self.channel_num_buf);
        let Ok(num) = raw.parse::<usize>() else {
            return;
        };
        if num == 0 {
            return;
        }
        let target_id = if let Some(&idx) = self.cached_filtered.get(num - 1) {
            Some(self.channels[idx].id)
        } else {
            self.channels.get(num - 1).map(|c| c.id)
        };
        if let Some(id) = target_id {
            self.tune_channel_by_id(id);
        }
    }

    fn apply_xtream_login(&mut self) {
        let base = self.xtream_server.trim().trim_end_matches('/');
        let user = self.xtream_user.trim();
        let pass = self.xtream_pass.trim();
        if base.is_empty() || user.is_empty() || pass.is_empty() {
            self.status_msg = "Заполните сервер, логин и пароль".to_string();
            return;
        }
        let normalized_base = if base.starts_with("http://") || base.starts_with("https://") {
            base.to_string()
        } else {
            format!("http://{base}")
        };
        let (user, pass) = (pct_encode(user), pct_encode(pass));
        self.m3u_input = format!("{normalized_base}/get.php?username={user}&password={pass}&type=m3u_plus&output=ts");
        self.xmltv_input = format!("{normalized_base}/xmltv.php?username={user}&password={pass}");
        self.start_import();
    }

    fn toggle_favorite(&mut self, channel_id: i64) {
        if let Some(ch) = self.channels.iter_mut().find(|c| c.id == channel_id) {
            ch.is_favorite = !ch.is_favorite;
            if let Ok(guard) = self.db.lock() {
                let _ = guard.set_favorite(ch.id, &ch.url, ch.is_favorite);
            }
        }
        if self.group_filter == GroupFilter::Favorites {
            self.rebuild_filtered_cache();
        }
    }

    fn toggle_group_hidden(&mut self, group: &str) {
        let currently_hidden = self.hidden_groups.contains(group);
        if currently_hidden {
            self.hidden_groups.remove(group);
        } else {
            self.hidden_groups.insert(group.to_string());
        }
        if let Ok(guard) = self.db.lock() {
            let _ = guard.set_group_hidden(group, !currently_hidden);
        }
        self.rebuild_filtered_cache();
    }

    fn selected_channel_ref(&self) -> Option<&Channel> {
        self.selected_channel_id
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
    }

    /// Adds the channel being watched to the favorites, or removes it (key S, button in the bar).
    fn toggle_current_favorite(&mut self) {
        let Some(ch) = self.selected_channel_ref() else {
            self.show_hint("Сначала включите какой-нибудь канал");
            return;
        };
        let (id, name, was) = (ch.id, ch.name.clone(), ch.is_favorite);
        self.toggle_favorite(id);
        self.show_hint(&if was {
            format!("«{name}» убран из избранного. Вернуть — клавиша S или звезда")
        } else {
            format!("«{name}» добавлен в избранное")
        });
    }

    /// "Where is this channel in the list?": clears the search, opens the list and scrolls to it.
    fn locate_selected_channel(&mut self) {
        let Some(ch) = self.selected_channel() else {
            self.show_hint("Сначала включите какой-нибудь канал");
            return;
        };
        self.search_query.clear();
        self.show_group_picker = false;
        self.sidebar_visible = true;
        self.drawer_open = self.fullscreen;
        self.drawer_hover = false;
        // There is no "all channels" list: the channel is shown in its own group.
        self.group_filter = GroupFilter::Group(ch.group_title.clone());
        self.rebuild_filtered_cache();
        match self.cached_filtered.iter().position(|&i| self.channels[i].id == ch.id) {
            Some(idx) => {
                self.channels_scroll_handle
                    .scroll_to_item(self.row_of(idx), ScrollStrategy::Center);
                self.show_hint(&format!("Канал «{}» найден в колонке «Каналы»", ch.name));
            }
            None => self.show_hint("Этого канала нет в открытом списке"),
        }
    }

    fn close_settings(&mut self) {
        let back = std::mem::replace(&mut self.settings_return, ActiveView::Player);
        if back == ActiveView::Home {
            self.open_home();
        } else {
            self.active_view = ActiveView::Player;
        }
    }

    fn show_hint(&mut self, text: &str) {
        self.hint = Some((text.to_string(), Self::now_ts() + 8));
        self.trigger_auto_osd(8);
    }

    /// The picture has been waiting for data for a long time: say what to do instead of a silent spinner.
    fn slow_wait(&self) -> bool {
        self.last_buffering && self.buffering_since.is_some_and(|t| t.elapsed().as_secs() >= 12)
    }

    fn active_hint(&self, now: i64) -> Option<&str> {
        self.hint
            .as_ref()
            .filter(|(_, until)| *until > now)
            .map(|(t, _)| t.as_str())
    }

    fn selected_channel(&self) -> Option<Channel> {
        self.selected_channel_id
            .and_then(|id| self.channels.iter().find(|c| c.id == id))
            .cloned()
    }

    /// The "channel name on screen" switch in the settings (saved; the panel itself still shows on mouse
    /// move, pause, trouble and rewind whatever this says).
    fn toggle_osd(&mut self) {
        self.show_osd_on_switch = !self.show_osd_on_switch;
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("show_osd_on_switch", &self.show_osd_on_switch.to_string());
        }
    }

    fn set_auto_refresh_hours(&mut self, hours: u32) {
        self.auto_refresh_hours = hours;
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("auto_refresh_hours", &hours.to_string());
        }
    }

    /// Switches between the normal and the weak-computer mode at once: video output, decoder and
    /// buffers are decided when libmpv starts, so the engine is rebuilt and the channel re-tuned.
    fn set_decode_mode(&mut self, hwdec: &str) {
        if self.hwdec_mode == hwdec {
            return;
        }
        self.hwdec_mode = hwdec.to_string();
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("hwdec", hwdec);
        }
        let wid = self.x11_surface.as_ref().map(|s| s.window_id());
        if let Some(old) = self.mpv.take() {
            // The old engine must be completely gone before a new one draws into the same window.
            old.stop_and_wait();
            let timeshift_mb = old.timeshift_max_mb();
            drop(old);
            match MpvEngine::new(wid, hwdec, timeshift_mb) {
                Ok(engine) => {
                    engine.set_volume(self.volume);
                    if self.muted {
                        engine.toggle_mute();
                    }
                    self.mpv = Some(Arc::new(engine));
                    self.caption_key.clear();
                }
                Err(e) => logger::log_error(&format!("libmpv re-init failed: {e}")),
            }
        }
        self.last_buffering = false;
        self.last_reconnecting = false;
        // The new engine knows nothing of a one-channel reserve: it ends here (the saved choice stays).
        self.reserve_temp = None;
        if let Some(id) = self.selected_channel_id {
            self.tune_channel_by_id(id);
        }
        self.status_msg = if self.mpv.is_none() {
            "Не удалось переключить режим: видеодвижок не запустился".to_string()
        } else if hwdec == "no" {
            "Включён режим для слабого компьютера: занимает меньше памяти".to_string()
        } else {
            "Включён обычный режим".to_string()
        };
    }

    fn adjust_volume(&mut self, delta: i64) {
        self.volume = (self.volume + delta).clamp(0, 150);
        if let Some(m) = &self.mpv {
            m.set_volume(self.volume);
        }
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("volume", &self.volume.to_string());
        }
    }

    fn toggle_mute(&mut self) {
        if let Some(m) = &self.mpv {
            self.muted = m.toggle_mute();
            if let Ok(guard) = self.db.lock() {
                let _ = guard.save_setting("muted", if self.muted { "true" } else { "false" });
            }
        }
    }

    fn field_ref(&self, f: &FocusedInput) -> Option<&String> {
        match f {
            FocusedInput::Search => Some(&self.search_query),
            FocusedInput::CatalogName => Some(&self.catalog_name_input),
            FocusedInput::M3uInput => Some(&self.m3u_input),
            FocusedInput::XmltvInput => Some(&self.xmltv_input),
            FocusedInput::XtreamServer => Some(&self.xtream_server),
            FocusedInput::XtreamUser => Some(&self.xtream_user),
            FocusedInput::XtreamPass => Some(&self.xtream_pass),
            FocusedInput::None => None,
        }
    }

    fn field_mut(&mut self, f: &FocusedInput) -> Option<&mut String> {
        match f {
            FocusedInput::Search => Some(&mut self.search_query),
            FocusedInput::CatalogName => Some(&mut self.catalog_name_input),
            FocusedInput::M3uInput => Some(&mut self.m3u_input),
            FocusedInput::XmltvInput => Some(&mut self.xmltv_input),
            FocusedInput::XtreamServer => Some(&mut self.xtream_server),
            FocusedInput::XtreamUser => Some(&mut self.xtream_user),
            FocusedInput::XtreamPass => Some(&mut self.xtream_pass),
            FocusedInput::None => None,
        }
    }

    /// Ставит фокус в поле, курсор — в конец текста, выделения нет.
    fn focus_input(&mut self, which: FocusedInput) {
        self.input_cursor = self.field_ref(&which).map_or(0, |s| textedit::end(s));
        if self.focused_input != which {
            self.input_scroll.set(0.0);
        }
        self.selection_anchor = None;
        self.field_dragging = false;
        self.focused_input = which;
    }

    /// Применяет правку к сфокусированному полю; `f` получает текст, курсор и якорь выделения,
    /// возвращает новый курсор. После правки выделения нет.
    fn edit_focused_sel(&mut self, f: impl FnOnce(&mut String, usize, Option<usize>) -> usize) {
        let which = self.focused_input.clone();
        let (cur, anchor) = (self.input_cursor, self.selection_anchor.take());
        if let Some(new) = self.field_mut(&which).map(|s| f(s, cur, anchor)) {
            self.input_cursor = new;
            if which == FocusedInput::Search {
                // The first letter leaves the group picker: the circle and the list then count the same thing.
                self.show_group_picker = picker_after_edit(self.show_group_picker, &self.search_query);
                self.rebuild_filtered_cache();
            }
        }
    }

    fn edit_focused(&mut self, f: impl FnOnce(&mut String, usize) -> usize) {
        self.edit_focused_sel(|s, c, _| f(s, c));
    }

    /// Выделенный текст сфокусированного поля (пароль не отдаётся).
    fn selected_text(&self) -> Option<String> {
        if self.focused_input == FocusedInput::XtreamPass {
            return None;
        }
        let v = self.field_ref(&self.focused_input)?;
        textedit::selection(v, self.input_cursor, self.selection_anchor).map(|r| textedit::selected(v, r))
    }

    fn paste_into_focused(&mut self, raw: &str) {
        // The fields hold one short line (a name or an address): the first line, no control
        // characters, at most 8 KiB. A huge clipboard (any program can fill it) must not freeze the window.
        let first = raw.lines().next().unwrap_or("");
        let clean: String = first.chars().filter(|c| !c.is_control()).take(8192).collect();
        let clean = clean.as_str();
        self.edit_focused_sel(|s, c, a| textedit::insert_sel(s, c, a, clean));
    }

    fn clear_focused(&mut self) {
        self.edit_focused(|s, _| {
            s.clear();
            0
        });
    }

    fn format_hhmm(ts: i64) -> String {
        DateTime::<Utc>::from_timestamp(ts, 0)
            .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_string())
    }
}

impl Focusable for IptiviApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Start of the notice after a successful import (the phone screen tells success from failure by it).
pub(crate) const IMPORT_OK: &str = "Готово.";

fn channel_badge_color(name: &str) -> u32 {
    const PALETTE: [u32; 6] = [
        0x1D4ED8, // cobalt
        0x0F766E, // teal
        0x7C3AED, // violet
        0xB45309, // amber
        0xBE123C, // rose
        0x0369A1, // sky
    ];
    let sum: usize = name.bytes().map(|b| b as usize).sum();
    PALETTE[sum % PALETTE.len()]
}

fn channel_initials(name: &str) -> String {
    let chars: Vec<char> = name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect();
    if chars.is_empty() {
        name.chars().take(2).collect::<String>().to_uppercase()
    } else {
        chars.into_iter().collect::<String>().to_uppercase()
    }
}

/// Rough number of wrapped lines for `chars` letters of about `char_px` width in a `width` px box
/// (a little extra for words that do not fit at a line end).
fn est_lines(chars: usize, char_px: f32, width: f32) -> usize {
    if chars == 0 {
        return 0;
    }
    let per_line = (width.max(1.0) / char_px.max(1.0) * 0.9).floor().max(1.0) as usize;
    chars.div_ceil(per_line)
}

/// The name a list gets when nobody typed one (used by the console import too).
pub(crate) fn default_catalog_name(loc: &str) -> String {
    catalog_view::catalog_name_from_location(loc)
}

/// Percent-encodes a value for a web address (a password with `&`, `#` or `%` must not break the link).
fn pct_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Second line of the player bar when the guide has nothing: the status text, else the group.
/// Never repeats the channel's name (it is already the first line).
fn subtitle_fallback(status: &str, group: &str, name: &str) -> String {
    let same = |t: &str| t.trim().is_empty() || t.trim() == name || t.contains(name);
    if !same(status) {
        status.to_string()
    } else if !same(group) {
        group.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod app_tests {
    use super::{est_lines, pct_encode, subtitle_fallback};

    #[test]
    fn line_estimate_grows_with_text() {
        assert_eq!(est_lines(0, 10.0, 1000.0), 0);
        // 1000 px / 10 px * 0.9 = about 90 letters a line.
        assert_eq!(est_lines(80, 10.0, 1000.0), 1);
        assert_eq!(est_lines(100, 10.0, 1000.0), 2);
        assert_eq!(est_lines(400, 10.0, 1000.0), 5);
    }

    #[test]
    fn second_line_never_repeats_the_name() {
        assert_eq!(subtitle_fallback("Канал: Первый", "Новости", "Первый"), "Новости");
        assert_eq!(subtitle_fallback("", "Первый", "Первый"), "");
        assert_eq!(
            subtitle_fallback("Пауза: можно перемотать назад", "Новости", "Первый"),
            "Пауза: можно перемотать назад"
        );
        assert_eq!(subtitle_fallback("  ", "", "Первый"), "");
    }

    #[test]
    fn passwords_with_special_characters_are_encoded() {
        assert_eq!(pct_encode("a&b#c%d e"), "a%26b%23c%25d%20e");
        assert_eq!(pct_encode("Ab-1_.~"), "Ab-1_.~");
        assert_eq!(pct_encode("пароль"), "%D0%BF%D0%B0%D1%80%D0%BE%D0%BB%D1%8C");
    }
}
