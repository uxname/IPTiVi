mod archive;
mod captions;
mod catalog_view;
mod chrome;
mod habits;
mod home_view;
mod marquee;
mod phone_view;
mod textfield;
mod volume;
use catalog_view::{HINT, big_btn, choice_btn, settings_card};

/// Height of the player bar: timeline row + one row with the captions and the buttons.
const BOTTOM_BAR_H: f32 = 108.0;
/// Height of one channel row in the left list (the same for all rows); the card is 6 px shorter.
const CHANNEL_ROW_H: f32 = 78.0;
/// Caption grey: light enough to read on the dark background.
const CAPTION: u32 = 0xC0C8D2;

use crate::catchup::{build_catchup_url, build_catchup_url_at};
use crate::db::Database;
use crate::icons;
use crate::logger;
use crate::logos::{LogoCache, default_cache_dir};
use crate::models::{Channel, EpgProgram, PlaylistSource};
use crate::player::{MpvEngine, X11VideoSurface};
use crate::search::{GroupFilter, extract_groups, filter_channel_indices};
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
    inspected_epg: Option<(i64, String, EpgProgram, Option<String>)>,
    osd_visible: bool,
    osd_hide_at_ts: Option<i64>,
    last_osd_mouse_at: std::time::Instant,
    last_buffering: bool,
    last_reconnecting: bool,
    fullscreen: bool,
    paused: bool,
    is_playing_archive: bool,
    hover_scrubber_frac: Option<f32>,
    muted: bool,
    volume: i64,
    hwdec_mode: String,
    auto_refresh_hours: u32,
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
    /// UI scale: 1.0 up to a 720 px high window, growing to 1.5 at 1080 (a TV is read from 3 m).
    ui_k: f32,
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
    net_probe: Arc<AtomicU8>,
    last_net_check: std::time::Instant,
    /// A line in the settings screen: what went wrong or what is happening.
    settings_notice: Option<String>,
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
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        db: Arc<Mutex<Database>>,
        single_guard: Option<crate::single_instance::SingleInstanceGuard>,
        init_view: Option<&'static str>,
    ) -> Self {
        let raise_requested = single_guard
            .as_ref()
            .map(|g| g.raise_flag())
            .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        let (channels, sources, hidden_groups, settings, home_cfg, active_catalog) = {
            let guard = db.lock().unwrap();
            let srcs = guard.list_sources().unwrap_or_default();
            let saved: Option<i64> = guard.get_setting("active_catalog").and_then(|v| v.parse().ok());
            let active = saved
                .filter(|id| srcs.iter().any(|s| s.id == *id))
                .or_else(|| srcs.first().map(|s| s.id));
            let chs = guard.load_channels(active).unwrap_or_default();
            let hidden = guard.load_hidden_groups().unwrap_or_default();
            let st = guard.load_settings();
            guard.prune_watch_log(Self::now_ts() - crate::home::KEEP_DAYS * 86_400);
            let cfg = home_view::HomeConfig::load(&guard);
            (chs, srcs, hidden, st, cfg, active)
        };

        // Dev views must not be covered by the first-run hint.
        let intro_seen = init_view.is_some() || db.lock().ok().and_then(|g| g.get_setting("intro_seen")).is_some();

        // Try creating an X11 child window for zero-copy libmpv embedding
        let x11_surface = Self::try_create_x11_surface(window);
        let wid = x11_surface.as_ref().map(|s| s.window_id());

        let mpv = match MpvEngine::new(wid, &settings.hwdec, settings.timeshift_max_mb) {
            Ok(engine) => {
                engine.set_volume(settings.volume as i64);
                if settings.muted {
                    engine.toggle_mute();
                }
                Some(Arc::new(engine))
            }
            Err(e) => {
                logger::log_error(&format!("libmpv init failed: {e}"));
                None
            }
        };

        let logo_cache = Arc::new(LogoCache::new(default_cache_dir(), 50));
        {
            let lc = Arc::clone(&logo_cache);
            std::thread::spawn(move || lc.sweep_unsafe());
        }
        let selected_channel_id = settings
            .last_channel_id
            .filter(|id| channels.iter().any(|c| c.id == *id))
            .or_else(|| channels.first().map(|c| c.id));

        let has_favorites = channels.iter().any(|c| c.is_favorite);
        let (init_filter, init_group_picker) = if has_favorites {
            (GroupFilter::Favorites, false)
        } else {
            (GroupFilter::All, true)
        };

        let now = Self::now_ts();
        let mut app = Self {
            db,
            logo_cache,
            mpv,
            x11_surface,
            channels,
            cached_initials: Vec::new(),
            cached_groups: Vec::new(),
            cached_filtered: Vec::new(),
            sources,
            hidden_groups,
            group_filter: init_filter,
            sidebar_visible: true,
            show_group_picker: init_group_picker,
            search_query: String::new(),
            active_view: match init_view {
                Some("epg") => ActiveView::EpgGrid,
                Some("settings")
                | Some("settings-all")
                | Some("settings-groups")
                | Some("settings-form")
                | Some("settings-form-long") => ActiveView::Settings,
                Some("home") => ActiveView::Home,
                Some("player" | "player-pause" | "player-full") => ActiveView::Player,
                _ if home_cfg.start_on_home => ActiveView::Home,
                _ => ActiveView::Player,
            },
            focused_input: FocusedInput::None,
            input_cursor: 0,
            selection_anchor: None,
            input_scroll: Default::default(),
            field_geoms: Default::default(),
            field_dragging: false,
            m3u_input: String::new(),
            xmltv_input: String::new(),
            xtream_server: String::new(),
            xtream_user: String::new(),
            xtream_pass: String::new(),
            status_msg: "Откройте настройки, чтобы добавить список каналов".to_string(),
            selected_channel_id,
            prev_channel_id: None,
            channel_num_buf: String::new(),
            channel_num_deadline: None,
            epg_window: HashMap::new(),
            channel_epg: Vec::new(),
            epg_offset_hours: 0,
            epg_scroll_handle: UniformListScrollHandle::new(),
            channels_scroll_handle: UniformListScrollHandle::new(),
            hover_channel: None,
            dev_pause_at: None,
            inspected_epg: None,
            osd_visible: false,
            osd_hide_at_ts: None,
            last_osd_mouse_at: std::time::Instant::now() - Duration::from_secs(10),
            last_buffering: false,
            last_reconnecting: false,
            fullscreen: false,
            paused: false,
            is_playing_archive: false,
            hover_scrubber_frac: None,
            muted: settings.muted,
            volume: settings.volume as i64,
            hwdec_mode: settings.hwdec,
            auto_refresh_hours: settings.auto_refresh_hours,
            last_maintenance_ts: now,
            last_cleanup_ts: now,
            last_auto_refresh_try: 0,
            hint: None,
            archive_start_ts: None,
            archive_end_ts: 0,
            archive_ctx: None,
            archive_ready: Arc::new(Mutex::new(None)),
            archive_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            archive_pending: false,
            live_latency: 40,
            live_anchor: None,
            live_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            live_anchor_slot: Arc::new(Mutex::new(None)),
            big_time_until: 0,
            big_time_shown: false,
            archive_target: None,
            pause_started_ts: None,
            paused_at_wall: None,
            last_archive_wall: 0,
            archive_retry_ts: 0,
            seek_check: None,
            home_cfg,
            home_rows: Vec::new(),
            home_facts: Vec::new(),
            epg_expanded: false,
            last_win_w: 1280.0,
            last_win_h: 720.0,
            ui_k: 1.0,
            settings_groups_open: false,
            settings_keys_open: false,
            xtream_open: false,
            add_form_open: false,
            home_fact_idx: 0,
            home_focus: (0, 0),
            home_seed: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(1),
            home_scroll: ScrollHandle::new(),
            watch_started: None,
            logos_dirty: Arc::new(AtomicBool::new(false)),
            last_epg_refresh_ts: 0,
            last_resume_save: 0,
            settings_return: ActiveView::Player,
            settings_scroll: ScrollHandle::new(),
            epg_desc_open: None,
            epg_desc_scroll: ScrollHandle::new(),
            active_catalog,
            catalog_name_input: String::new(),
            editing_catalog: None,
            import_manual: false,
            pending_delete: None,
            pending_delete_name: String::new(),
            intro_seen,
            cursor_hidden: false,
            caption_key: String::new(),
            caption_margins: (None, std::time::Instant::now() - Duration::from_secs(5)),
            window_active: true,
            offline: false,
            net_probe: habits::new_probe(),
            last_net_check: std::time::Instant::now() - Duration::from_secs(60),
            settings_notice: None,
            phone_setup: None,
            phone_qr: None,
            phone_error: None,
            phone_received: false,
            home_notice: None,
            focus_handle: cx.focus_handle(),
            import_in_progress: Arc::new(AtomicBool::new(false)),
            import_stage: Arc::new(std::sync::atomic::AtomicU8::new(0)),
            import_started: None,
            buffering_since: None,
            import_result: Arc::new(Mutex::new(None)),
            _single_guard: single_guard,
            raise_requested,
            pending_raise: false,
        };

        app.rebuild_all_caches();
        app.refresh_epg_window();
        app.fix_default_catalog_names();
        if app.db.lock().map(|g| g.is_temporary()).unwrap_or(false) {
            app.home_notice = Some(
                "Не удалось открыть файл с данными. Плеер работает, но список каналов добавить и сохранить настройки сейчас нельзя."
                    .to_string(),
            );
        } else if app
            .db
            .lock()
            .ok()
            .and_then(|g| g.get_setting("db_recovered"))
            .is_some_and(|v| !v.is_empty())
        {
            app.home_notice = Some(
                "Файл с данными был повреждён и отложен в сторону. Создан новый: добавьте список каналов заново (Настройки)."
                    .to_string(),
            );
            if let Ok(g) = app.db.lock() {
                let _ = g.save_setting("db_recovered", "");
            }
        }
        if init_view == Some("settings-all") {
            // Developer view: every folded part of the settings opened at once.
            app.settings_groups_open = true;
            app.settings_keys_open = true;
            app.add_form_open = true;
            app.xtream_open = true;
        }
        // Developer views for checking screens by eye; they change nothing in the database.
        if init_view == Some("settings-groups") {
            app.settings_groups_open = true;
            app.settings_keys_open = true;
            // Card 1 is "Просмотр": the groups are inside it.
            app.settings_scroll.scroll_to_item(1);
        }
        if init_view == Some("settings-form") {
            app.add_form_open = true;
            app.settings_scroll.scroll_to_item(1);
        }
        if init_view == Some("settings-form-long") {
            // Invented long address, caret in the middle and a selection: to look at the field.
            app.add_form_open = true;
            app.settings_scroll.scroll_to_item(1);
            app.m3u_input = format!(
                "http://example.test/playlists/{}/playlist.m3u8",
                "0123456789abcdef".repeat(8)
            );
            app.catalog_name_input = "Мои каналы".to_string();
            app.focused_input = FocusedInput::M3uInput;
            app.input_cursor = 120;
            app.selection_anchor = Some(100);
        }
        if matches!(init_view, Some("phone-loading" | "home-loading")) {
            // A list is "loading" (nothing is really downloaded): to look at the waiting screen.
            app.import_in_progress.store(true, Ordering::SeqCst);
            app.import_started = Some(std::time::Instant::now());
            app.import_manual = true;
            if init_view == Some("phone-loading") {
                app.phone_received = true;
                app.active_view = ActiveView::Phone;
            } else {
                app.rebuild_home();
            }
        } else if let Some(v @ ("phone-done" | "phone-error")) = init_view {
            // The phone screen right after a link came: the typical success or failure text.
            app.phone_received = true;
            app.home_notice = Some(if v == "phone-done" {
                format!("{IMPORT_OK} Добавлено каналов: 245. Телепрограмма загружена.")
            } else {
                "Ошибка загрузки (прежний список сохранён): сервер не ответил за 30 секунд".to_string()
            });
            app.active_view = ActiveView::Phone;
        } else if init_view == Some("phone") {
            app.open_phone_setup();
        } else if app.active_view == ActiveView::Home {
            app.rebuild_home();
        } else if let Some(id) = app.selected_channel_id {
            app.tune_channel_by_id(id);
            // Developer views for looking at the picture: paused after a few seconds / full screen.
            if init_view == Some("player-pause") {
                app.dev_pause_at = Some(std::time::Instant::now() + Duration::from_secs(8));
            }
            if init_view == Some("player-full") {
                window.toggle_fullscreen();
                app.trigger_auto_osd(3600);
            }
        }

        // Periodic background poll: only redraws UI when data changed or every 10s for EPG progress
        cx.spawn(async move |this, cx| {
            let mut ticks: u32 = 0;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                ticks = ticks.wrapping_add(1);
                let ok = this.update(cx, |app, cx| {
                    let raise_now = app.raise_requested.swap(false, Ordering::SeqCst);
                    if raise_now {
                        app.pending_raise = true;
                        cx.activate(true);
                    }
                    let imported = app.poll_import_result();
                    app.maybe_run_maintenance();
                    app.track_watch();
                    let delete_expired = match app.pending_delete {
                        Some((_, until)) if until < Self::now_ts() => {
                            app.commit_pending_delete();
                            true
                        }
                        _ => false,
                    };
                    if app.dev_pause_at.is_some_and(|t| std::time::Instant::now() >= t) {
                        app.dev_pause_at = None;
                        app.toggle_pause();
                    }
                    let net_changed = app.poll_net();
                    app.sync_cursor();
                    let archive_ready = app.poll_archive_ready();
                    app.track_archive();
                    if app.active_view != ActiveView::Phone && app.phone_setup.is_some() {
                        // Left the screen by any key: the page must stop answering at once.
                        app.phone_setup = None;
                        app.phone_qr = None;
                    }
                    let phone_got = app.poll_phone_setup();
                    let tick_now = Self::now_ts();
                    if app.is_playing_archive && tick_now - app.last_resume_save >= 10 {
                        app.last_resume_save = tick_now;
                        app.save_resume_now();
                    }
                    // The "now/next" data covers a few hours only; keep it fresh (also fixes stale guides).
                    if tick_now - app.last_epg_refresh_ts >= 600 {
                        app.last_epg_refresh_ts = tick_now;
                        app.refresh_epg_window();
                    }
                    let logos_ready = app.logos_dirty.swap(false, Ordering::SeqCst);

                    let mut osd_changed = false;
                    if let Some(hide_ts) = app.osd_hide_at_ts {
                        if Self::now_ts() >= hide_ts {
                            app.osd_hide_at_ts = None;
                            app.osd_visible = false;
                            osd_changed = true;
                        }
                    }

                    let mut num_committed = false;
                    if let Some(deadline) = app.channel_num_deadline {
                        if std::time::Instant::now() >= deadline {
                            app.commit_channel_number();
                            num_committed = true;
                        }
                    }

                    let mut stream_changed = false;
                    if let Some(mpv) = &app.mpv {
                        let snap = mpv.snapshot();
                        // A lost stream starts again from a new place: the old anchor is wrong until measured again.
                        if snap.reconnecting && !app.last_reconnecting {
                            app.live_anchor = None;
                        }
                        if app.last_reconnecting && !snap.reconnecting && !app.is_playing_archive {
                            if let Some(ch) = app.selected_channel() {
                                app.probe_live_anchor(&ch);
                            }
                        }
                        if snap.buffering != app.last_buffering || snap.reconnecting != app.last_reconnecting {
                            if snap.buffering && !app.last_buffering {
                                app.buffering_since = Some(std::time::Instant::now());
                            } else if !snap.buffering {
                                app.buffering_since = None;
                            }
                            app.last_buffering = snap.buffering;
                            app.last_reconnecting = snap.reconnecting;
                            stream_changed = true;
                            if snap.reconnecting || snap.buffering {
                                app.trigger_auto_osd(4);
                            }
                        }
                    }

                    let playing_seekable = app.is_playing_archive
                        && app.mpv.as_ref().map(|m| m.playback_progress().1 > 1.0).unwrap_or(false);
                    if imported
                        || net_changed
                        || delete_expired
                        || archive_ready
                        || phone_got
                        || logos_ready
                        || raise_now
                        || osd_changed
                        || num_committed
                        || stream_changed
                        || playing_seekable
                        || ticks % 20 == 0
                    {
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        app
    }

    pub fn stop_player(&mut self) {
        self.commit_pending_delete();
        if let Some(m) = &self.mpv {
            m.stop_and_wait();
        }
        if self.cursor_hidden {
            if let Some(s) = &self.x11_surface {
                s.set_cursor_hidden(false);
            }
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
        k * if win_w >= 1600.0 {
            470.0
        } else if win_w >= 1024.0 {
            420.0
        } else if win_w >= 780.0 {
            380.0
        } else {
            270.0
        }
    }

    /// The guide is a full-screen list when asked for, and always in a narrow window.
    /// Interface scale for a window height (rem-based sizes follow it through `set_rem_size`).
    pub(crate) fn ui_scale(win_h: f32) -> f32 {
        (win_h / 720.0).clamp(1.0, 1.5)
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
        self.epg_expanded || self.last_win_w < 1000.0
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

    fn sync_video_bounds(&self, window: &Window) {
        let Some(surface) = &self.x11_surface else {
            return;
        };
        if matches!(
            self.active_view,
            ActiveView::Settings | ActiveView::Home | ActiveView::Phone
        ) || (self.active_view == ActiveView::EpgGrid && self.epg_is_expanded())
        {
            surface.set_bounds(0, 0, 1, 1, false, 0);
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
        surface.set_bounds(sidebar_w, 0, vw, vh, true, clip);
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

    fn rebuild_filtered_cache(&mut self) {
        self.cached_filtered = filter_channel_indices(
            &self.channels,
            &self.hidden_groups,
            &self.group_filter,
            &self.search_query,
        );
    }

    fn refresh_epg_window(&mut self) {
        let now = Self::now_ts();
        let start = now - 3600;
        let end = now + 4 * 3600;
        if let Ok(guard) = self.db.lock() {
            if let Ok(map) = guard.get_epg_window(&[], start, end) {
                self.epg_window = map;
            }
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

    fn trigger_auto_osd(&mut self, secs: i64) {
        self.osd_visible = true;
        self.osd_hide_at_ts = Some(Self::now_ts() + secs.max(1));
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

    fn tune_channel_by_id(&mut self, channel_id: i64) {
        let Some(ch) = self.channels.iter().find(|c| c.id == channel_id).cloned() else {
            return;
        };
        if self.selected_channel_id != Some(channel_id) {
            if let Some(old_id) = self.selected_channel_id {
                self.prev_channel_id = Some(old_id);
            }
        }
        self.save_resume_now();
        self.cancel_archive_search();
        self.selected_channel_id = Some(channel_id);
        self.paused = false;
        self.pause_started_ts = None;
        self.paused_at_wall = None;
        self.is_playing_archive = false;
        self.archive_start_ts = None;
        self.archive_ctx = None;
        self.watch_started = Some(home_view::WatchSession::new(&ch.url, Self::now_ts()));
        self.inspected_epg = None;
        self.last_buffering = false;
        self.last_reconnecting = false;
        self.refresh_channel_epg();
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("last_channel_id", &channel_id.to_string());
        }
        if let Some(mpv) = &self.mpv {
            mpv.play_debounced(ch.url.clone());
            self.probe_live_anchor(&ch);
        }
        self.trigger_auto_osd(5);
        if !ch.tvg_logo.is_empty() {
            let cache = Arc::clone(&self.logo_cache);
            let logo_url = ch.tvg_logo.clone();
            std::thread::spawn(move || {
                let _ = cache.fetch_and_cache(&logo_url);
            });
        }
        // The name is already shown in the bar; a stale message must not linger either.
        self.status_msg.clear();
    }

    fn step_channel(&mut self, delta: isize) {
        if self.cached_filtered.is_empty() {
            return;
        }
        let cur_idx = self
            .selected_channel_id
            .and_then(|id| self.cached_filtered.iter().position(|&idx| self.channels[idx].id == id))
            .unwrap_or(0);
        let len = self.cached_filtered.len() as isize;
        let next_idx = ((cur_idx as isize + delta).rem_euclid(len)) as usize;
        let next_id = self.channels[self.cached_filtered[next_idx]].id;
        self.tune_channel_by_id(next_id);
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

    fn toggle_pause(&mut self) {
        let Some(mpv) = self.mpv.clone() else {
            return;
        };
        let now = Self::now_ts();
        if !self.paused {
            // Remember which moment of the broadcast was on screen: a long pause is continued from it.
            self.pause_started_ts = Some(now);
            self.paused_at_wall = Some(if self.is_playing_archive {
                self.archive_wall_pos().unwrap_or(now)
            } else {
                // The picture on screen is older than the clock by the live latency.
                self.live_picture_wall(now)
            });
            self.paused = mpv.toggle_pause_timeshift();
            self.status_msg = "Пауза: можно перемотать назад".to_string();
            return;
        }
        let elapsed = now - self.pause_started_ts.take().unwrap_or(now);
        let at_wall = self.paused_at_wall.take();
        let (_, _, buffered) = mpv.playback_progress();
        self.paused = mpv.toggle_pause_timeshift();
        self.status_msg = "Воспроизведение".to_string();
        let (Some(ch), Some(at)) = (self.selected_channel(), at_wall) else {
            return;
        };
        let has_archive = ch.has_archive();
        if self.is_playing_archive {
            // The provider's playlist is a moving window: after a long pause open it again at the same moment.
            if elapsed >= 30 {
                let prog = self.programme_at(&ch, at);
                self.open_archive(&ch, &prog, at);
                self.show_hint("Продолжаем с того места, где вы остановились");
            }
        } else if elapsed >= 15 && (buffered as i64) < elapsed - 2 {
            if has_archive {
                // The live buffer cannot hold such a pause, the archive can.
                // Opened directly: `seek_to_wall` would call this moment "live" (the picture stood still).
                let prog = self.programme_at(&ch, at);
                self.open_archive(&ch, &prog, at);
                self.show_hint("Продолжаем с места паузы, из архива");
            } else {
                self.show_hint(&format!(
                    "Пауза была долгой: сохранилось только {} с, потом включится прямой эфир (архива у канала нет)",
                    buffered as i64
                ));
            }
        }
    }

    /// How many seconds "back"/"forward" can really move now (None = not possible).
    fn current_seek_amounts(&self) -> (Option<i64>, Option<i64>) {
        let Some(ch) = self.selected_channel_ref() else {
            return (None, None);
        };
        let now = Self::now_ts();
        let wall = self.archive_wall_pos();
        let range = self.mpv.as_ref().and_then(|m| {
            let pos = m.playback_progress().0;
            m.seekable_range()
                .map(|(s, e)| ((pos - s).max(0.0), (e - pos).max(0.0)))
        });
        let state = SeekState {
            archive: self.is_playing_archive,
            paused: self.paused,
            has_archive: ch.has_archive(),
            behind_live: wall.map(|w| self.live_picture_wall(now) - w),
            retention_left: match (wall, ch.catchup_days) {
                (Some(w), d) if d > 0 => Some(w - (now - i64::from(d) * 86_400)),
                _ => None,
            },
            buffer_back: range.map(|r| r.0),
            buffer_forward: range.map(|r| r.1),
        };
        seek_amounts(&state, 15)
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
            format!("«{name}» убран из избранного")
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
        // There is no "all channels" list: the channel is shown in its own group.
        self.group_filter = GroupFilter::Group(ch.group_title.clone());
        self.rebuild_filtered_cache();
        match self.cached_filtered.iter().position(|&i| self.channels[i].id == ch.id) {
            Some(idx) => {
                self.channels_scroll_handle.scroll_to_item(idx, ScrollStrategy::Center);
                self.show_hint(&format!("Канал «{}» найден в списке слева", ch.name));
            }
            None => self.show_hint("Этого канала нет в открытом каталоге"),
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

    fn toggle_osd(&mut self) {
        self.osd_visible = !self.osd_visible;
        self.osd_hide_at_ts = None;
    }

    fn start_import(&mut self) {
        let m3u_loc = self.m3u_input.trim().to_string();
        let xml_loc = self.xmltv_input.trim().to_string();
        if m3u_loc.is_empty() && xml_loc.is_empty() {
            self.settings_notice = Some("Укажите адрес списка каналов (или телепрограммы)".to_string());
            return;
        }
        let acceptable = |loc: &str| {
            loc.is_empty() || crate::phone_setup::valid_location(loc) || std::path::Path::new(loc).is_file()
        };
        if !acceptable(&m3u_loc) || !acceptable(&xml_loc) {
            self.settings_notice =
                Some("Адрес должен начинаться с http:// или https://, либо указывать на существующий файл".to_string());
            return;
        }
        let editing = self.editing_catalog;
        // Adding the same address again would silently rename the existing list.
        if editing.is_none() && !m3u_loc.is_empty() && self.sources.iter().any(|s| s.m3u_location == m3u_loc) {
            self.settings_notice =
                Some("Такой список уже добавлен. Чтобы поменять его, нажмите «Изменить» рядом с ним".to_string());
            return;
        }
        let name = {
            let typed = self.catalog_name_input.trim();
            if !typed.is_empty() {
                typed.to_string()
            } else {
                let taken: Vec<String> = self
                    .sources
                    .iter()
                    .filter(|s| Some(s.id) != editing)
                    .map(|s| s.name.clone())
                    .collect();
                catalog_view::unique_name(&catalog_view::catalog_name_from_location(&m3u_loc), &taken)
            }
        };
        self.settings_notice = None;
        self.import_manual = true;
        if self
            .import_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.status_msg = "Загрузка уже выполняется в фоне...".to_string();
            return;
        }
        self.status_msg = "Идёт потоковая загрузка в фоне...".to_string();
        self.import_started = Some(std::time::Instant::now());
        self.import_stage.store(0, Ordering::Relaxed);
        let stage = Arc::clone(&self.import_stage);
        let db = Arc::clone(&self.db);
        let result_slot = Arc::clone(&self.import_result);
        let in_progress = Arc::clone(&self.import_in_progress);

        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<String, String> {
                let mut msg_parts = Vec::new();
                let mut auto_epg: Option<String> = None;

                // Own connection: the UI-thread connection stays free during the download.
                let mut idb = db.lock().map_err(|_| "DB lock error".to_string())?.reopen()?;

                let mut import_sid = 0i64;
                if !m3u_loc.is_empty() {
                    let reader = open_location_reader(&m3u_loc, MAX_M3U_BYTES)?;
                    // Editing: the new address is saved only now that it answered, so a typo
                    // never replaces a working link.
                    if let Some(id) = editing {
                        idb.update_source(id, &name, &m3u_loc, &xml_loc)?;
                    }
                    let sid = idb.upsert_source(&name, &m3u_loc, &xml_loc, Self::now_ts())?;
                    import_sid = sid;
                    let (count, epg_hdr) = idb.import_m3u_atomic(sid, reader)?;
                    auto_epg = epg_hdr;
                    msg_parts.push(format!("Добавлено каналов: {count}"));
                }

                let effective_xml = if !xml_loc.is_empty() { Some(xml_loc) } else { auto_epg };
                if let Some(epg) = effective_xml {
                    stage.store(1, Ordering::Relaxed);
                    let reader = open_location_reader(&epg, MAX_XMLTV_BYTES)?;
                    let _programmes = idb.import_xmltv_atomic(import_sid, reader)?;
                    msg_parts.push("Телепрограмма загружена".to_string());
                }

                Ok(format!("{}.", msg_parts.join(". ")))
            }))
            .unwrap_or_else(|_| Err("Внутренняя ошибка при загрузке списка".to_string()));
            release_free_memory();

            if let Err(ref e) = res {
                logger::log_error(&format!("Import failed: {e}"));
            } else if let Ok(ref msg) = res {
                logger::log_info(msg);
            }

            in_progress.store(false, Ordering::SeqCst);
            if let Ok(mut slot) = result_slot.lock() {
                *slot = Some(res);
            }
        });
    }

    fn poll_import_result(&mut self) -> bool {
        let taken = self.import_result.lock().ok().and_then(|mut slot| slot.take());
        let Some(res) = taken else {
            return false;
        };
        match res {
            Ok(msg) => {
                let manual = std::mem::take(&mut self.import_manual);
                self.status_msg = msg;
                if let Ok(guard) = self.db.lock() {
                    self.sources = guard.list_sources().unwrap_or_default();
                }
                if let Some((pid, _)) = self.pending_delete {
                    self.sources.retain(|s| s.id != pid);
                }
                // Only the viewer's own load switches the catalog and goes to the dashboard;
                // an automatic refresh must not move anybody away from what they are doing.
                let loaded = self.m3u_input.trim().to_string();
                let target = manual
                    .then(|| {
                        self.sources
                            .iter()
                            .find(|s| !loaded.is_empty() && s.m3u_location == loaded)
                            .map(|s| s.id)
                    })
                    .flatten();
                let on_phone = self.active_view == ActiveView::Phone;
                match target {
                    Some(id) if self.active_catalog != Some(id) => self.set_active_catalog(id),
                    _ => self.reload_channels(),
                }
                // The phone screen stays: it shows "Список добавлен" and its own "Готово" button.
                if on_phone {
                    self.active_view = ActiveView::Phone;
                } else if manual && self.active_view == ActiveView::Settings {
                    self.open_home();
                } else if self.active_view == ActiveView::Home {
                    self.rebuild_home();
                }
                // A refresh in the background is silent: nobody asked for it, so no "Готово" banner.
                if manual || on_phone {
                    self.home_notice = Some(format!("{IMPORT_OK} {}", self.status_msg));
                    self.settings_notice = Some(self.status_msg.clone());
                }
                if manual {
                    self.add_form_open = false;
                    // The form must not keep the old link: it contains the secret key.
                    self.editing_catalog = None;
                    self.catalog_name_input.clear();
                    self.m3u_input.clear();
                    self.xmltv_input.clear();
                }
            }
            Err(err) => {
                let manual = std::mem::take(&mut self.import_manual);
                self.status_msg = format!("Ошибка загрузки (прежний список сохранён): {err}");
                // A failed background refresh is not shown: the old list works and the next try is automatic.
                if manual || self.active_view == ActiveView::Phone {
                    self.home_notice = Some(self.status_msg.clone());
                    self.settings_notice = Some(self.status_msg.clone());
                }
            }
        }
        true
    }

    /// Runs periodic EPG cleanup (every 6h on a background thread) and checks
    /// if any playlist source is due for auto-refresh (guarded against concurrent runs).
    fn maybe_run_maintenance(&mut self) {
        let now = Self::now_ts();
        if now - self.last_maintenance_ts < 60 {
            return;
        }
        self.last_maintenance_ts = now;

        if now - self.last_cleanup_ts >= 6 * 3600 && now > 7 * 86_400 {
            self.last_cleanup_ts = now;
            let db = Arc::clone(&self.db);
            std::thread::spawn(move || {
                if let Ok(guard) = db.lock() {
                    let _ = guard.cleanup_old_epg(now - 7 * 86_400);
                }
            });
        }

        if self.auto_refresh_hours == 0 || self.import_in_progress.load(Ordering::SeqCst) {
            return;
        }
        // After a failed attempt (bad internet) wait 15 minutes instead of retrying every minute.
        if now - self.last_auto_refresh_try < 900 {
            return;
        }
        let interval_secs = (self.auto_refresh_hours as i64) * 3600;
        let due_source = self
            .sources
            .iter()
            // A clock that was far in the future once must not stop refreshing for good.
            .find(|s| now - s.updated_at >= interval_secs || s.updated_at > now + 86_400)
            .cloned();

        if let Some(src) = due_source {
            if self
                .import_in_progress
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            self.import_manual = false; // a refresh in the background shows no banner
            let db = Arc::clone(&self.db);
            let result_slot = Arc::clone(&self.import_result);
            let in_progress = Arc::clone(&self.import_in_progress);
            let m3u_loc = src.m3u_location.clone();
            let xml_loc = src.xmltv_location.clone();
            let src_name = src.name.clone();
            self.last_auto_refresh_try = now;
            logger::log_info(&format!("Auto-refreshing playlist: {}", logger::redact_url(&m3u_loc)));
            std::thread::spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<String, String> {
                    let mut idb = db.lock().map_err(|_| "DB lock error".to_string())?.reopen()?;
                    let reader = open_location_reader(&m3u_loc, MAX_M3U_BYTES)?;
                    let sid = idb.upsert_source(&src_name, &m3u_loc, &xml_loc, Self::now_ts())?;
                    let (count, auto_epg) = idb.import_m3u_atomic(sid, reader)?;
                    let effective_xml = if !xml_loc.is_empty() { Some(xml_loc) } else { auto_epg };
                    if let Some(epg) = effective_xml {
                        let r = open_location_reader(&epg, MAX_XMLTV_BYTES)?;
                        let _ = idb.import_xmltv_atomic(sid, r)?;
                    }
                    Ok(format!("Автообновление завершено (каналов: {count})"))
                }))
                .unwrap_or_else(|_| Err("Внутренняя ошибка при автообновлении".to_string()));
                if let Err(ref e) = res {
                    logger::log_error(&format!("Auto-refresh failed: {e}"));
                }
                in_progress.store(false, Ordering::SeqCst);
                if let Ok(mut slot) = result_slot.lock() {
                    *slot = Some(res);
                }
            });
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

    fn handle_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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
                        self.edit_focused_sel(|s, c, a| textedit::backspace_sel(s, c, a));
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
                    self.focused_input = FocusedInput::None;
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
                    if let Some(ch) = &event.keystroke.key_char {
                        if !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt {
                            self.edit_focused_sel(|s, c, a| textedit::insert_sel(s, c, a, ch));
                            cx.notify();
                            return;
                        }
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
            "up" | "pageup" => self.step_channel(-1),
            "down" | "pagedown" => self.step_channel(1),
            "left" => match self.current_seek_amounts().0 {
                Some(n) => self.seek_back(n),
                None => self.show_hint("Дальше назад перемотать нельзя: у этого канала нет записи"),
            },
            "right" => match self.current_seek_amounts().1 {
                Some(n) => self.seek_forward(n),
                None => self.show_hint("Вперёд перемотать нельзя"),
            },
            "s" => self.toggle_current_favorite(),
            "backspace" | "b" => {
                if let Some(prev) = self.prev_channel_id {
                    self.tune_channel_by_id(prev);
                }
            }
            "enter" => {
                if !self.channel_num_buf.is_empty() {
                    self.commit_channel_number();
                } else if self.osd_visible {
                    self.osd_visible = false;
                    self.osd_hide_at_ts = None;
                } else {
                    self.trigger_auto_osd(5);
                }
            }
            "space" => self.toggle_pause(),
            "f" => {
                self.fullscreen = !self.fullscreen;
                window.toggle_fullscreen();
                self.trigger_auto_osd(5);
            }
            "g" => {
                self.active_view = if self.active_view == ActiveView::EpgGrid {
                    self.epg_offset_hours = 0;
                    ActiveView::Player
                } else {
                    self.refresh_epg_window();
                    ActiveView::EpgGrid
                };
            }
            "i" => self.toggle_osd(),
            "m" => self.toggle_mute(),
            "/" => {
                self.focus_input(FocusedInput::Search);
            }
            "h" => self.open_home(),
            "+" | "=" | "plus" | "equal" => self.adjust_volume(10),
            "-" | "minus" => self.adjust_volume(-10),
            "c" => self.cycle_catalog(),
            "l" => self.locate_selected_channel(),
            "escape" => {
                if self.active_view == ActiveView::Phone {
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
                    window.toggle_fullscreen();
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn format_hhmm(ts: i64) -> String {
        DateTime::<Utc>::from_timestamp(ts, 0)
            .map(|dt| dt.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_string())
    }
}

/// Frees memory that glibc keeps after big imports (matters on small machines).
pub(crate) fn release_free_memory() {
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Opens a file or http(s) URL. Network errors are retried a few times; a download
/// may last as long as it keeps making progress (no total time limit, only a stall limit).
/// Most bytes (after gzip) read from one playlist / guide source. Real lists are tens of MB;
/// the limits keep a broken or hostile source from filling memory or the disk.
pub(crate) const MAX_M3U_BYTES: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_XMLTV_BYTES: u64 = 512 * 1024 * 1024;

/// Fails (does not just end) when more than `left` bytes are read: a cut-off list must never
/// be taken for a smaller complete one.
struct LimitedRead<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for LimitedRead<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(out)?;
        if n as u64 > self.left {
            return Err(std::io::Error::other("источник слишком большой"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

pub(crate) fn open_location_reader(loc: &str, max_bytes: u64) -> Result<Box<dyn BufRead + Send>, String> {
    let raw_reader: Box<dyn Read + Send> = if loc.starts_with("http://") || loc.starts_with("https://") {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(crate::net::tls())
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut last_err = String::new();
        let mut resp = None;
        for attempt in 0..3u64 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(2 * attempt));
            }
            match agent.get(loc).call() {
                Ok(r) => {
                    resp = Some(r);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        let resp = resp.ok_or_else(|| format!("Нет связи с сервером ({last_err})"))?;
        Box::new(resp.into_body().into_reader())
    } else {
        let file = File::open(PathBuf::from(loc)).map_err(|e| format!("File open error ({loc}): {e}"))?;
        Box::new(file)
    };

    let mut buf = BufReader::with_capacity(64 * 1024, raw_reader);
    let is_gzip = buf
        .fill_buf()
        .map(|b| b.len() >= 2 && b[0] == 0x1f && b[1] == 0x8b)
        .unwrap_or(false)
        || loc.ends_with(".gz");

    // The limit counts what is read AFTER unpacking, so a small gzip bomb is stopped too.
    if is_gzip {
        Ok(Box::new(BufReader::with_capacity(
            64 * 1024,
            LimitedRead {
                inner: GzDecoder::new(buf),
                left: max_bytes,
            },
        )))
    } else {
        Ok(Box::new(BufReader::with_capacity(
            64 * 1024,
            LimitedRead {
                inner: buf,
                left: max_bytes,
            },
        )))
    }
}

impl Focusable for IptiviApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for IptiviApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.pending_raise) {
            window.activate();
            cx.activate(true);
        }
        self.last_win_w = f32::from(window.viewport_size().width);
        self.last_win_h = f32::from(window.viewport_size().height);
        self.ui_k = Self::ui_scale(self.last_win_h);
        window.set_rem_size(px(16.0 * self.ui_k));
        self.fullscreen = window.is_fullscreen();
        self.window_active = window.is_window_active();
        self.sync_cursor();
        self.sync_video_bounds(window);
        self.sync_captions(window);

        let selected_id = self.selected_channel_id;
        let selected_channel = selected_id.and_then(|id| self.channels.iter().find(|c| c.id == id));

        let (now_prog, _, prog_pct) = selected_channel
            .map(|ch| self.current_and_next(ch))
            .unwrap_or((None, None, 0));

        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        let (epg_video_w, epg_video_h) = Self::epg_video_size(win_w, win_h, self.sidebar_px(win_w), self.ui_k);

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0B0E14))
            .text_color(rgb(0xF0F6FC))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .when(
                        !self.fullscreen
                            && self.sidebar_visible
                            && !matches!(
                                self.active_view,
                                ActiveView::Home | ActiveView::Phone | ActiveView::Settings
                            ),
                        |root| root.child(self.render_sidebar(win_w, cx)),
                    )
                    .child(match self.active_view {
                        ActiveView::Home => self.render_home(cx),
                        ActiveView::Phone => self.render_phone_setup(cx),
                        ActiveView::Player => self.render_video_stage(selected_channel, cx),
                        ActiveView::EpgGrid => div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .when(!self.epg_is_expanded(), |d| {
                                // Top row: the video (same box as sync_video_bounds) and the programme card.
                                d.child(
                                    div()
                                        .h(px(epg_video_h))
                                        .w_full()
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .child(
                                            div()
                                                .w(px(epg_video_w))
                                                .h_full()
                                                .flex_shrink_0()
                                                .flex()
                                                .child(self.render_video_stage(selected_channel, cx)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h_full()
                                                .p_3()
                                                .flex()
                                                .child(self.render_epg_card(selected_channel, cx)),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .child(self.render_epg_grid(selected_channel, win_w, cx)),
                            )
                            .into_any_element(),
                        ActiveView::Settings => self.render_settings_view(cx),
                    }),
            )
            .when_some(
                (!matches!(
                    self.active_view,
                    ActiveView::Home | ActiveView::Phone | ActiveView::Settings
                ) && !(self.active_view == ActiveView::EpgGrid && self.epg_is_expanded())
                    && (!self.fullscreen || self.osd_visible))
                    .then(|| {
                        self.render_bottom_bar(selected_channel, now_prog, prog_pct, win_w, cx)
                            .into_any_element()
                    }),
                |root, bar| {
                    let overlay = self.fullscreen;
                    root.child(
                        div()
                            .w_full()
                            .when(overlay, |d| d.absolute().bottom_0().left_0().occlude())
                            .on_mouse_move(cx.listener(move |this, _ev: &gpui::MouseMoveEvent, _, cx| {
                                // Keep the controls while the pointer is on them.
                                if overlay && this.last_osd_mouse_at.elapsed() >= Duration::from_millis(700) {
                                    this.last_osd_mouse_at = std::time::Instant::now();
                                    this.trigger_auto_osd(4);
                                    cx.notify();
                                }
                            }))
                            .child(bar),
                    )
                },
            )
            .when_some(self.undo_bar(cx), |r, b| r.child(b))
            .when_some(self.offline_bar(), |r, b| r.child(b))
            .when(self.intro_visible(), |r| r.child(self.intro_overlay(cx)))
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

impl IptiviApp {
    fn render_sidebar(&self, win_w: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar_w = Self::sidebar_width_for_window(win_w, self.ui_k);
        let compact_list = win_w < 1024.0;
        // Wide enough for the word "Настройки" under its icon (grows with the text).
        let rail_w = self.ui_k
            * if win_w >= 900.0 {
                88.0
            } else if win_w >= 780.0 {
                78.0
            } else {
                66.0
            };
        let search_focused = self.focused_input == FocusedInput::Search;
        let active_group_label = match &self.group_filter {
            GroupFilter::Group(g) => Some(g.clone()),
            _ => None,
        };
        let filtered_count = self.cached_filtered.len();

        let is_fav_tab = self.group_filter == GroupFilter::Favorites && !self.show_group_picker;
        let is_groups_tab = self.show_group_picker || active_group_label.is_some();

        div()
            .w(px(sidebar_w))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_row()
            .bg(rgb(0x111620))
            .border_r_1()
            .border_color(rgb(0x1F2735))
            .child(
                // Modern vertical navigation rail (Favorites -> Groups -> Settings)
                div()
                    .w(px(rail_w))
                    .h_full()
                    .py_3()
                    .px_0p5()
                    .bg(rgb(0x0D1119))
                    .border_r_1()
                    .border_color(rgb(0x1F2735))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(div().pb_2().child(self.brand(false)))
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
                                    .text_color(rgb(0xF1F5F9))
                                    .child(if self.show_group_picker {
                                        "Группы каналов".to_string()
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
                                        .bg(rgb(0x1B2332))
                                        .border_1()
                                        .border_color(rgb(0x273244))
                                        .text_base()
                                        .text_color(rgb(0xCBD5E1))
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
                                .bg(rgb(0x0B0E14))
                                .border_1()
                                .border_color(if search_focused { rgb(0x38BDF8) } else { rgb(0x232C3B) })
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
                                .child(svg().data(icons::SEARCH).size(self.u(20.0)).text_color(rgb(0x64748B)))
                                .child(
                                    self.field_mouse(FocusedInput::Search, cx)
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_base()
                                        .cursor_text()
                                        .child(self.text_field(
                                            &FocusedInput::Search,
                                            "Поиск канала...",
                                            rgb(0xF8FAFC),
                                            rgb(0x64748B),
                                        )),
                                )
                                .when(!self.search_query.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .w(self.u(22.0))
                                            .h(self.u(22.0))
                                            .rounded_full()
                                            .bg(rgb(0x1E293B))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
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
                                                svg().data(icons::CLOSE).size(self.u(12.0)).text_color(rgb(0xC0C8D2)),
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
                                .bg(rgb(0x1E3A5F))
                                .border_1()
                                .border_color(rgb(0x38BDF8))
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
                                    div()
                                        .w(self.u(24.0))
                                        .h(self.u(24.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(0x2563EB)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.group_filter = GroupFilter::All;
                                                this.show_group_picker = true;
                                                this.rebuild_filtered_cache();
                                                cx.notify();
                                            }),
                                        )
                                        .child(svg().data(icons::CLOSE).size(self.u(14.0)).text_color(rgb(0xE2E8F0))),
                                ),
                        )
                    })
                    .child(if self.show_group_picker {
                        let q_lower = self.search_query.trim().to_lowercase();
                        div()
                            .flex_1()
                            .id("groups-picker-scroll")
                            .overflow_y_scroll()
                            .px_3()
                            .pb_2()
                            .children(
                                self.cached_groups
                                    .iter()
                                    .filter(|(g, _)| {
                                        !self.hidden_groups.contains(g)
                                            && (q_lower.is_empty() || g.to_lowercase().contains(&q_lower))
                                    })
                                    .map(|(gname, count)| {
                                        let g_select = gname.clone();
                                        let is_cur = self.group_filter == GroupFilter::Group(gname.clone());
                                        div()
                                            .h(self.u(52.0))
                                            .px_3p5()
                                            .mb_1p5()
                                            .rounded_xl()
                                            .cursor_pointer()
                                            .bg(if is_cur { rgb(0x1E3A5F) } else { rgb(0x161D29) })
                                            .hover(|s| s.bg(rgb(0x1E293B)))
                                            .border_1()
                                            .border_color(if is_cur { rgb(0x38BDF8) } else { rgb(0x1F2735) })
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
                                                div().text_base().text_color(rgb(0xC0C8D2)).child(format!("{count}")),
                                            )
                                    }),
                            )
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
                                    .text_color(rgb(0x64748B)),
                            )
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xE2E8F0))
                                    .child("В избранном пока пусто"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xC0C8D2))
                                    .child("Нажмите ☆ на любом канале, чтобы добавить его сюда."),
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
                        let count = self.cached_filtered.len();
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
                                            .map(|list_idx| {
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
                                                        .bg(if is_sel { rgb(0x1E3A5F) } else { rgb(0x161D29) })
                                                        // The focus ring: bright for the chosen channel, softer under the pointer.
                                                        .hover(|s| s.bg(rgb(0x1E293B)).border_color(rgb(0x7DD3FC)))
                                                        .border_2()
                                                        .border_color(if is_sel {
                                                            rgb(0x38BDF8)
                                                        } else {
                                                            rgb(0x1F2735)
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
                                                                    rgb(0x0F172A)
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
                                                                    div().flex().items_baseline().gap_2().child(
                                                                        div()
                                                                            .flex_1()
                                                                            .min_w_0()
                                                                            .text_lg()
                                                                            .font_weight(gpui::FontWeight::BOLD)
                                                                            .text_color(if is_sel {
                                                                                rgb(0xFFFFFF)
                                                                            } else {
                                                                                rgb(0xF1F5F9)
                                                                            })
                                                                            .child(this.running_line(
                                                                                window,
                                                                                format!("rl-name-{ch_id}"),
                                                                                ch.name.clone(),
                                                                                name_avail,
                                                                                18.0 * k,
                                                                                true,
                                                                                28.0 * k,
                                                                                run,
                                                                            )),
                                                                    ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap_2()
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .text_base()
                                                                                .text_color(if is_sel {
                                                                                    rgb(0xBAE6FD)
                                                                                } else {
                                                                                    rgb(CAPTION)
                                                                                })
                                                                                .child(this.running_line(
                                                                                    window,
                                                                                    format!("rl-sub-{ch_id}"),
                                                                                    subtitle,
                                                                                    name_avail
                                                                                        - if has_archive {
                                                                                            62.0 * k
                                                                                        } else {
                                                                                            0.0
                                                                                        },
                                                                                    16.0 * k,
                                                                                    false,
                                                                                    24.0 * k,
                                                                                    run,
                                                                                )),
                                                                        )
                                                                        // Quiet mark: this channel keeps recordings to rewind.
                                                                        .when(has_archive, |d| {
                                                                            d.child(
                                                                                div()
                                                                                    .flex_shrink_0()
                                                                                    .text_sm()
                                                                                    .font_weight(
                                                                                        gpui::FontWeight::SEMIBOLD,
                                                                                    )
                                                                                    .text_color(rgb(0x6EE7B7))
                                                                                    .child("Архив"),
                                                                            )
                                                                        }),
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
                                                                .hover(|s| s.bg(rgb(0x273244)))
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
                                                                            rgb(0xF59E0B)
                                                                        } else {
                                                                            rgb(0x3A4658)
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
                                                                    .bg(rgb(0x0B0E14))
                                                                    .child(
                                                                        div()
                                                                            .h_full()
                                                                            .w(relative(fill_w))
                                                                            .rounded_full()
                                                                            .bg(rgb(0x38BDF8)),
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

    fn render_video_stage(&self, selected: Option<&Channel>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let info = if let Some(ch) = selected {
            if self.x11_surface.is_some() {
                String::new()
            } else {
                format!("Воспроизведение в окне mpv: {}", ch.name)
            }
        } else {
            "Выберите канал слева или нажмите ⚙ внизу, чтобы добавить список каналов.".to_string()
        };

        div()
            .flex_1()
            .h_full()
            .bg(rgb(0x05070A))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    if event.click_count >= 2 {
                        this.fullscreen = !this.fullscreen;
                        window.toggle_fullscreen();
                        this.trigger_auto_osd(5);
                    } else {
                        this.trigger_auto_osd(4);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, _ev: &gpui::MouseMoveEvent, _, cx| {
                if !this.osd_visible || this.last_osd_mouse_at.elapsed() >= Duration::from_millis(700) {
                    this.last_osd_mouse_at = std::time::Instant::now();
                    this.trigger_auto_osd(4);
                    cx.notify();
                }
            }))
            .when(!info.is_empty(), |d| {
                d.child(
                    div()
                        .px_6()
                        .py_4()
                        .rounded_xl()
                        .bg(rgb(0x111620))
                        .border_1()
                        .border_color(rgb(0x1F2735))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xF0F6FC))
                                .child("iptivi — готов к работе"),
                        )
                        .child(div().text_sm().text_color(rgb(0xC0C8D2)).child(info)),
                )
            })
            .into_any_element()
    }

    /// The programme the guide shows in its card: the one clicked, else the one on air.
    fn epg_inspected(&self, ch: &Channel) -> Option<EpgProgram> {
        self.inspected_epg
            .as_ref()
            .filter(|(id, _, _, _)| *id == ch.id)
            .map(|(_, _, p, _)| p.clone())
            .or_else(|| self.current_and_next(ch).0.cloned())
            .or_else(|| self.channel_epg.first().cloned())
    }

    /// Guide card: time, title, description and the "С начала" / "В эфир" buttons.
    fn render_epg_card(&self, selected: Option<&Channel>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(ch) = selected else {
            return div().into_any_element();
        };
        let expanded = self.epg_is_expanded();
        let card = div()
            .flex_1()
            .min_w_0()
            .when(!expanded, |d| d.h_full())
            .p_4()
            .rounded_xl()
            .bg(rgb(0x111620))
            .border_1()
            .border_color(rgb(0x1F2735))
            .flex()
            .flex_col()
            .gap_1p5()
            .overflow_hidden();
        let Some(prog) = self.epg_inspected(ch) else {
            return card
                .justify_center()
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(CAPTION))
                        .child("Для этого канала нет телепрограммы."),
                )
                .into_any_element();
        };
        let now = Self::now_ts();
        let shift = (ch.tvg_shift_hours as i64) * 3600;
        let (p_start, p_end) = (prog.start_ts + shift, prog.end_ts + shift);
        let is_live = p_start <= now && p_end > now;
        let is_past = p_end <= now;
        let ch_id = ch.id;
        let can_restart =
            (is_live && ch.has_archive()) || (is_past && build_catchup_url_at(ch, &prog, 0, now).is_some());
        // "В эфир" only when the live picture of this programme is not what is on screen already.
        let show_live = is_live && (self.selected_channel_id != Some(ch_id) || self.is_playing_archive || self.paused);
        let note = if is_past && !can_restart {
            Some("Запись этой передачи недоступна".to_string())
        } else if is_live && !ch.has_archive() {
            Some("У этого канала нет архива: назад перематывать нельзя".to_string())
        } else if p_start > now {
            Some(format!("Начнётся в {}", Self::format_hhmm(p_start)))
        } else {
            None
        };
        let desc = if prog.description.is_empty() {
            "Описания нет.".to_string()
        } else {
            prog.description.clone()
        };
        let prog_restart = prog.clone();
        // Description: as many whole lines as fit (at most 4); a longer text opens in place of the list.
        let k = self.ui_k;
        let win_w = self.last_win_w;
        let sidebar_w = self.sidebar_px(win_w);
        let (video_w, video_h) = Self::epg_video_size(win_w, self.last_win_h, sidebar_w, k);
        let text_w = if expanded {
            win_w - sidebar_w - 64.0 * k - 2.0
        } else {
            win_w - sidebar_w - video_w - 56.0 * k - 2.0
        };
        let has_buttons = can_restart || show_live;
        let desc_total = est_lines(prog.description.chars().count(), 8.8 * k, text_w);
        let desc_lines = if expanded {
            if self.last_win_h >= 700.0 { 4 } else { 2 }
        } else {
            let title_lines = est_lines(prog.title.chars().count(), 12.0 * k, text_w).min(2);
            let used = 35.0 * k
                + title_lines as f32 * 38.0 * k
                + note.as_ref().map_or(0.0, |n| {
                    est_lines(n.chars().count(), 7.7 * k, text_w) as f32 * 23.0 * k + 6.0 * k
                })
                + if has_buttons { 50.0 * k } else { 0.0 };
            let inner_h = video_h - 56.0 * k - 2.0;
            let fit = |h: f32| ((h / (26.0 * k)).floor().max(0.0) as usize).min(4);
            let all = fit(inner_h - used);
            // A longer text also needs the row with "Читать полностью".
            if desc_total > all {
                fit(inner_h - used - 34.0 * k)
            } else {
                all
            }
        };
        let desc_more = desc_total > desc_lines;
        let prog_id = prog.id;
        let desc_open = self.epg_desc_open == Some(prog_id);
        card.child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0x38BDF8))
                        .child(format!("{} – {}", Self::format_hhmm(p_start), Self::format_hhmm(p_end))),
                )
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(CAPTION))
                        .child(format!("{} мин", ((p_end - p_start) / 60).max(1))),
                )
                // The full channel name (the list on the left may cut a long one).
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_base()
                        .text_color(rgb(CAPTION))
                        .child(format!("· {}", ch.name)),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .overflow_hidden()
                .line_clamp(2)
                .text_xl()
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(0xF8FAFC))
                .child(prog.title.clone()),
        )
        .when(desc_lines > 0, |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .line_clamp(desc_lines)
                    .text_ellipsis()
                    .text_base()
                    .text_color(rgb(CAPTION))
                    .when(desc_more, |d| {
                        d.cursor_pointer().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_epg_description(prog_id);
                                cx.notify();
                            }),
                        )
                    })
                    .child(desc),
            )
        })
        // Its own row under the text: a time row is too narrow for it on a big screen.
        .when(desc_more || desc_open, |d| {
            d.child(
                div().flex_shrink_0().flex().child(
                    div()
                        .ml(self.u(-8.0))
                        .px_2()
                        .py_0p5()
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x1E293B)))
                        .whitespace_nowrap()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(0x38BDF8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.toggle_epg_description(prog_id);
                                cx.notify();
                            }),
                        )
                        .child(if desc_open {
                            "Свернуть описание"
                        } else {
                            "Читать полностью ›"
                        }),
                ),
            )
        })
        // Keeps the note and the buttons at the bottom of the card.
        .when(!expanded, |d| d.child(div().flex_1().min_h_0()))
        .when_some(note, |d, n| {
            d.child(div().flex_shrink_0().text_sm().text_color(rgb(CAPTION)).child(n))
        })
        .when(can_restart || show_live, |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(can_restart, |d| {
                        d.child(self.strip_btn(
                            "С начала",
                            Some(icons::REWIND_15),
                            !show_live,
                            cx.listener(move |this, _, _, cx| {
                                if is_live && !this.is_playing_archive {
                                    // Same as the old "С начала передачи" of the player bar.
                                    this.restart_programme();
                                } else {
                                    this.start_archive_by_id(ch_id, &prog_restart, 0);
                                }
                                this.epg_offset_hours = 0;
                                this.active_view = ActiveView::Player;
                                cx.notify();
                            }),
                        ))
                    })
                    .when(show_live, |d| {
                        d.child(self.strip_btn(
                            "В эфир",
                            Some(icons::PLAY),
                            true,
                            cx.listener(move |this, _, _, cx| {
                                this.tune_channel_by_id(ch_id);
                                this.epg_offset_hours = 0;
                                this.active_view = ActiveView::Player;
                                cx.notify();
                            }),
                        ))
                    }),
            )
        })
        .into_any_element()
    }

    /// Open / close the full description of a programme (it replaces the guide list).
    fn toggle_epg_description(&mut self, prog_id: i64) {
        if self.epg_desc_open == Some(prog_id) {
            self.epg_desc_open = None;
        } else {
            self.epg_desc_open = Some(prog_id);
            self.epg_desc_scroll.set_offset(gpui::Point::default());
        }
    }

    /// Full description of the inspected programme, in place of the guide list; buttons scroll it.
    fn render_epg_description_sheet(&self, prog: &EpgProgram, cx: &mut Context<Self>) -> gpui::AnyElement {
        let prog_id = prog.id;
        div()
            .flex_1()
            .min_h_0()
            .p_4()
            .rounded_xl()
            .bg(rgb(0x111620))
            .border_1()
            .border_color(rgb(0x1F2735))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .line_clamp(2)
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(prog.title.clone()),
                    )
                    .child(self.strip_btn(
                        "Свернуть описание",
                        Some(icons::CLOSE),
                        true,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_epg_description(prog_id);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .pr(self.u(52.0))
                    .child(
                        div()
                            .id("epg-description-full")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.epg_desc_scroll)
                            .text_lg()
                            .text_color(rgb(0xE2E8F0))
                            .child(prog.description.clone()),
                    )
                    .child(self.scroll_controls(&self.epg_desc_scroll, cx)),
            )
            .into_any_element()
    }

    /// 44 px high button of the guide (days, close, card actions); `active` = blue main action.
    fn strip_btn(
        &self,
        label: &'static str,
        icon_data: Option<&'static [u8]>,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(44.0))
            .flex_shrink_0()
            .px_3()
            .rounded_lg()
            .flex()
            .items_center()
            .gap_2()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2332) })
            .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
            .border_1()
            .border_color(if active { rgb(0x38BDF8) } else { rgb(0x273244) })
            .text_color(if active { rgb(0xFFFFFF) } else { rgb(0xE2E8F0) })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .when_some(icon_data, |d, i| {
                d.child(
                    svg()
                        .data(i)
                        .size(self.u(18.0))
                        .text_color(if active { rgb(0xFFFFFF) } else { rgb(0xCBD5E1) }),
                )
            })
            .child(SharedString::from(label))
    }

    fn render_epg_grid(&self, selected: Option<&Channel>, win_w: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let now = Self::now_ts();
        let Some(ch) = selected else {
            return div()
                .flex_1()
                .h_full()
                .bg(rgb(0x0B0E14))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_base()
                        .text_color(rgb(0xC0C8D2))
                        .child("Выберите канал слева, чтобы посмотреть его телепрограмму."),
                )
                .into_any_element();
        };

        let ch_owned = ch.clone();
        let shift_secs = (ch.tvg_shift_hours as i64) * 3600;
        let expanded = self.epg_is_expanded();
        let inspector_prog = self.epg_inspected(ch);
        let _ = win_w;

        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0B0E14))
            .px_4()
            .pt_1()
            .pb_3()
            .gap_2()
            .child(
                // Day switcher, "whole guide" and close: one row of 44 px buttons (wraps in a narrow window).
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(self.strip_btn("Позавчера", None, self.epg_offset_hours == -2, cx.listener(|this, _, _, cx| {
                        this.epg_offset_hours = -2;
                        this.refresh_channel_epg();
                        cx.notify();
                    })))
                    .child(self.strip_btn("Вчера", None, self.epg_offset_hours == -1, cx.listener(|this, _, _, cx| {
                        this.epg_offset_hours = -1;
                        this.refresh_channel_epg();
                        cx.notify();
                    })))
                    .child(self.strip_btn("Сегодня", None, self.epg_offset_hours == 0, cx.listener(|this, _, _, cx| {
                        this.epg_offset_hours = 0;
                        this.refresh_channel_epg();
                        cx.notify();
                    })))
                    .child(self.strip_btn("Завтра", None, self.epg_offset_hours == 1, cx.listener(|this, _, _, cx| {
                        this.epg_offset_hours = 1;
                        this.refresh_channel_epg();
                        cx.notify();
                    })))
                    .child(div().flex_1())
                    .when(self.last_win_w >= 1000.0, |d| {
                        d.child(self.strip_btn(
                            if self.epg_expanded { "Показать видео" } else { "Во всё окно" },
                            Some(icons::GUIDE),
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.epg_expanded = !this.epg_expanded;
                                cx.notify();
                            }),
                        ))
                    })
                    .child(self.strip_btn(
                        "Закрыть",
                        Some(icons::CLOSE),
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.epg_offset_hours = 0;
                            this.epg_desc_open = None;
                            this.active_view = ActiveView::Player;
                            cx.notify();
                        }),
                    )),
            )
            // Without the video the card sits above the list.
            .when(expanded, |d| d.child(div().flex_shrink_0().flex().child(self.render_epg_card(Some(ch), cx))))
            .child(if let Some(p) = inspector_prog.as_ref().filter(|p| self.epg_desc_open == Some(p.id)) {
                self.render_epg_description_sheet(p, cx)
            } else if self.channel_epg.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_base()
                    .text_color(rgb(CAPTION))
                    .child("Для этого канала нет телепрограммы на этот день. Ссылку на телепрограмму можно добавить в настройках.")
                    .into_any_element()
            } else {
                let count = self.channel_epg.len();
                let inspected_id = inspector_prog.as_ref().map(|p| p.id);
                let epg_base = self.epg_scroll_handle.0.borrow().base_handle.clone();
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .pr(self.u(52.0))
                    .child(
                        uniform_list(
                            "channel-epg-scroll",
                            count,
                            cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                                range
                                    .map(|i| {
                                        let p = &this.channel_epg[i];
                                        let p_start = p.start_ts + shift_secs;
                                        let p_end = p.end_ts + shift_secs;
                                        let is_live = p_start <= now && p_end > now;
                                        let is_past = p_end <= now;
                                        let is_selected = inspected_id == Some(p.id);
                                        let has_arch = is_past
                                            && build_catchup_url(&ch_owned, p, now).is_some();
                                        let dur_mins = ((p_end - p_start) / 60).max(1);
                                        let time_str = format!(
                                            "{} – {}",
                                            Self::format_hhmm(p_start),
                                            Self::format_hhmm(p_end)
                                        );
                                        let prog_clone = p.clone();
                                        let ch_name_clone = ch_owned.name.clone();
                                        let ch_id = ch_owned.id;
                                        let arch_url_0 = if has_arch {
                                            build_catchup_url(&ch_owned, p, now)
                                        } else {
                                            None
                                        };
                                        let live_pct = if is_live {
                                            let dur = (p_end - p_start).max(1);
                                            let el = (now - p_start).clamp(0, dur);
                                            (el as f32 / dur as f32).clamp(0.03, 1.0)
                                        } else {
                                            0.0
                                        };

                                        div()
                                            .h(this.u(if this.epg_tall_rows() { 76.0 } else { 58.0 }))
                                            .pb_1p5()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .px_3p5()
                                                    .rounded_xl()
                                                    .cursor_pointer()
                                                    .bg(if is_selected {
                                                        rgb(0x1E3A5F)
                                                    } else if is_live {
                                                        rgb(0x172554)
                                                    } else {
                                                        rgb(0x111620)
                                                    })
                                                    .hover(|s| s.bg(rgb(0x1E293B)))
                                                    .border_1()
                                                    .border_color(if is_selected {
                                                        rgb(0x38BDF8)
                                                    } else if is_live {
                                                        rgb(0x2563EB)
                                                    } else {
                                                        rgb(0x1F2735)
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _: &gpui::MouseDownEvent, _, cx| {
                                                            this.inspected_epg = Some((
                                                                ch_id,
                                                                ch_name_clone.clone(),
                                                                prog_clone.clone(),
                                                                arch_url_0.clone(),
                                                            ));
                                                            // The first click starts playback (no second click needed).
                                                            let leave = this.epg_is_expanded();
                                                            if arch_url_0.is_some() {
                                                                this.start_archive_by_id(ch_id, &prog_clone, 0);
                                                            } else if is_live {
                                                                this.tune_channel_by_id(ch_id);
                                                            } else if is_past {
                                                                this.show_hint("У этой передачи нет записи в архиве");
                                                            } else {
                                                                this.show_hint("Эта передача ещё не началась");
                                                            }
                                                            if leave && (arch_url_0.is_some() || is_live) {
                                                                this.epg_offset_hours = 0;
                                                                this.active_view = ActiveView::Player;
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(this.u(150.0))
                                                            .flex_shrink_0()
                                                            .flex()
                                                            .flex_col()
                                                            .child(
                                                                div()
                                                                    .text_lg()
                                                                    .font_weight(gpui::FontWeight::BOLD)
                                                                    .whitespace_nowrap()
                                                                    .text_color(if is_live {
                                                                        rgb(0x38BDF8)
                                                                    } else {
                                                                        rgb(0xF1F5F9)
                                                                    })
                                                                    .child(time_str),
                                                            )
                                                            .when(this.epg_tall_rows(), |d| {
                                                                d.child(
                                                                    div()
                                                                        .text_sm()
                                                                        .text_color(rgb(CAPTION))
                                                                        .child(format!("{dur_mins} мин")),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .flex()
                                                            .flex_col()
                                                            .gap_1()
                                                            .child(
                                                                div()
                                                                    .overflow_hidden()
                                                                    .when(this.epg_tall_rows(), |d| d.line_clamp(2))
                                                                    .when(!this.epg_tall_rows(), |d| d.whitespace_nowrap().text_ellipsis())
                                                                    .text_base()
                                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                    .child(p.title.clone()),
                                                            )
                                                            .when(is_live, |d| {
                                                                d.child(
                                                                    div()
                                                                        .h(this.u(4.0))
                                                                        .w_full()
                                                                        .rounded_full()
                                                                        .bg(rgb(0x0B0E14))
                                                                        .child(
                                                                            div()
                                                                                .h_full()
                                                                                .w(relative(live_pct))
                                                                                .rounded_full()
                                                                                .bg(rgb(0x38BDF8)),
                                                                        ),
                                                                )
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px_2p5()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .text_base()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .bg(if is_live {
                                                                rgb(0x2563EB)
                                                            } else if has_arch {
                                                                rgb(0x064E3B)
                                                            } else {
                                                                rgb(0x1B2332)
                                                            })
                                                            .text_color(if is_live {
                                                                rgb(0xFFFFFF)
                                                            } else if has_arch {
                                                                rgb(0x34D399)
                                                            } else {
                                                                rgb(0xA8B3C2)
                                                            })
                                                            .child(if is_live {
                                                                "В эфире"
                                                            } else if has_arch {
                                                                "Архив"
                                                            } else if is_past {
                                                                "Прошла"
                                                            } else {
                                                                "Скоро"
                                                            }),
                                                    ),
                                            )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.epg_scroll_handle)
                        .size_full(),
                    )
                    .child(self.scroll_controls_rows(&epg_base, self.u(if self.epg_tall_rows() { 76.0 } else { 58.0 }).into(), cx))
                    .into_any_element()
            })
            .into_any_element()
    }

    fn render_settings_view(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let form_shown = self.sources.is_empty() || self.editing_catalog.is_some() || self.add_form_open;
        let weak = self.hwdec_mode == "no";
        // Many thrown-away frames on the channel now playing: the computer does not keep up.
        let stutters = !weak && self.mpv.as_ref().is_some_and(|m| m.dropped_frames() > 100);
        let shown_groups = self
            .cached_groups
            .iter()
            .filter(|(g, _)| !self.hidden_groups.contains(g))
            .count();
        let auto = self.auto_refresh_hours != 0;
        let auto_text = match self.auto_refresh_hours {
            6 => "Каждые 6 часов".to_string(),
            24 => "Раз в день".to_string(),
            72 => "Раз в 3 дня".to_string(),
            168 => "Раз в неделю".to_string(),
            h => format!("Каждые {h} ч."),
        };

        let viewing = settings_card("Просмотр")
            .child(self.switch_row(
                "Название канала на экране",
                "При переключении канала показывать его название и передачу поверх картинки",
                self.osd_visible,
                cx.listener(|this, _, _, cx| {
                    this.toggle_osd();
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_lg().text_color(rgb(0xE2E8F0)).child("Режим картинки"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(choice_btn("Обычный", !weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("auto-copy");
                                cx.notify();
                            })))
                            .child(choice_btn("Экономный", weak, cx.listener(|t, _, _, cx| {
                                t.set_decode_mode("no");
                                cx.notify();
                            }))),
                    )
                    .child(div().text_base().text_color(rgb(HINT)).child(
                        "Если картинка тормозит или дёргается — выберите «Экономный». Он бережёт память старого компьютера.",
                    ))
                    .when(stutters, |d| {
                        d.child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xFBBF24))
                                .child("Сейчас картинка подтормаживает. Попробуйте «Экономный»."),
                        )
                    }),
            )
            .when(!self.cached_groups.is_empty(), |d| {
                d.child(self.disclosure_row(
                    "Группы каналов",
                    format!("Показано {shown_groups} из {}. Лишние группы можно спрятать", self.cached_groups.len()),
                    self.settings_groups_open,
                    cx.listener(|this, _, _, cx| {
                        this.settings_groups_open = !this.settings_groups_open;
                        cx.notify();
                    }),
                ))
                .when(self.settings_groups_open, |d| d.child(self.render_groups_list(cx)))
            });

        let refresh = settings_card("Обновление списка каналов")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(choice_btn(
                        "Автоматически",
                        auto,
                        cx.listener(|t, _, _, cx| {
                            if t.auto_refresh_hours == 0 {
                                t.set_auto_refresh_hours(24);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(choice_btn(
                        "Вручную",
                        !auto,
                        cx.listener(|t, _, _, cx| {
                            t.set_auto_refresh_hours(0);
                            cx.notify();
                        }),
                    )),
            )
            .child(div().text_base().text_color(rgb(HINT)).child(if auto {
                format!("{auto_text} плеер сам загрузит свежий список каналов и телепрограмму.")
            } else {
                "Список сам не меняется. Чтобы обновить, нажмите «Изменить» у списка, затем «Сохранить и обновить»."
                    .to_string()
            }));

        let keys = settings_card("Помощь")
            .child(self.disclosure_row(
                "Клавиши",
                "Какие кнопки клавиатуры что делают".to_string(),
                self.settings_keys_open,
                cx.listener(|this, _, _, cx| {
                    this.settings_keys_open = !this.settings_keys_open;
                    cx.notify();
                }),
            ))
            .when(self.settings_keys_open, |d| {
                d.children(
                    [
                        ("↑ ↓", "следующий и предыдущий канал"),
                        ("0–9", "набрать номер канала"),
                        ("←", "назад на 15 секунд (в эфире нужен архив у канала)"),
                        ("→", "вперёд на 15 секунд (только в записи, в будущее нельзя)"),
                        ("Пробел", "пауза; во время паузы можно перемотать назад"),
                        ("F", "на весь экран и обратно"),
                        ("M", "выключить и включить звук"),
                        ("+ и −", "громче и тише"),
                        ("G", "программа передач"),
                        ("S", "добавить текущий канал в избранное или убрать"),
                        ("L", "найти текущий канал в списке"),
                        ("C", "следующий список каналов"),
                        ("B", "вернуться на прошлый канал"),
                        ("/", "поиск канала"),
                        ("В поле", "← → Home End Delete — править текст в поле"),
                        ("Esc", "закрыть экран или выйти из полного экрана"),
                    ]
                    .into_iter()
                    .map(|(key, what)| {
                        div()
                            .flex()
                            .gap_4()
                            .text_lg()
                            .child(
                                div()
                                    .w(self.u(90.0))
                                    .flex_shrink_0()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xF8FAFC))
                                    .child(key),
                            )
                            .child(div().flex_1().min_w_0().text_color(rgb(HINT)).child(what))
                    }),
                )
            });

        let scroller = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .id("settings-scroll")
            .track_scroll(&self.settings_scroll)
            .overflow_y_scroll()
            .bg(rgb(0x0B0E14))
            .pl_8()
            .pb_8()
            .pr(self.u(64.0))
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            // Child 0 is the lists card and child 1 the form: `begin_edit_catalog` scrolls to it.
            .child(self.render_catalogs_settings(cx))
            .when(form_shown, |d| d.child(self.render_catalog_form(cx)))
            .child(viewing)
            .child(refresh)
            .child(self.render_home_settings(cx))
            .child(keys);
        let close = self.bar_button("Назад", Box::new(|t| t.close_settings()), cx);
        let bar = self.top_bar("Настройки", vec![close], cx);
        let controls = self.scroll_controls(&self.settings_scroll, cx);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(rgb(0x0B0E14))
            .child(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(scroller)
                    .child(controls),
            )
            .into_any_element()
    }

    /// A link field with big "paste" and "clear" buttons; the middle mouse button pastes too.
    fn link_field(
        &self,
        label: &'static str,
        which: FocusedInput,
        placeholder: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let focused = self.focused_input == which;
        let (w3, w4) = (which.clone(), which.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_lg().text_color(rgb(0xE2E8F0)).child(label))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .items_center()
                    .child(
                        self.field_mouse(which.clone(), cx)
                            .flex_1()
                            .min_w(self.u(280.0))
                            .min_h(self.u(56.0))
                            .px_4()
                            .py_3()
                            .rounded_xl()
                            .bg(rgb(0x0B0E14))
                            .border_2()
                            .border_color(if focused { rgb(0x38BDF8) } else { rgb(0x334155) })
                            .text_lg()
                            .overflow_hidden()
                            .cursor_text()
                            .child(self.text_field(&which, placeholder, rgb(0xF8FAFC), rgb(0xA8B5C7))),
                    )
                    .child(big_btn(
                        "Вставить",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.focus_input(w3.clone());
                            if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                                this.paste_into_focused(&text);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(big_btn(
                        "Очистить",
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.focus_input(w4.clone());
                            this.clear_focused();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    /// The card for adding a list by hand or changing one.
    fn render_catalog_form(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let loading = self.import_in_progress.load(Ordering::SeqCst);
        settings_card(if self.editing_catalog.is_some() {
            "Изменить список каналов"
        } else {
            "Ввести ссылку вручную"
        })
        .when(loading || self.settings_notice.is_some(), |d| {
            d.child(if loading {
                self.loading_banner()
            } else {
                div()
                    .text_lg()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(
                        if self.settings_notice.as_deref().is_some_and(|n| {
                            n.starts_with("Готово") || n.starts_with("Добавлено") || n.starts_with("Автообновление")
                        }) {
                            rgb(0x86EFAC)
                        } else {
                            rgb(0xFCA5A5)
                        },
                    )
                    .child(self.settings_notice.clone().unwrap_or_default())
                    .into_any_element()
            })
        })
        .child(self.link_field(
            "Ссылка на список каналов (или путь к файлу)",
            FocusedInput::M3uInput,
            "Нажмите сюда и вставьте ссылку (Ctrl+V)",
            cx,
        ))
        .child(self.link_field(
            "Ссылка на телепрограмму (необязательно)",
            FocusedInput::XmltvInput,
            "Обычно не нужна: программа приходит вместе со списком",
            cx,
        ))
        .child(self.link_field(
            "Название списка (необязательно)",
            FocusedInput::CatalogName,
            "Например: Дом",
            cx,
        ))
        .child(div().flex().child(big_btn(
            if self.xtream_open {
                "Скрыть вход по логину и паролю"
            } else {
                "Провайдер дал логин и пароль?"
            },
            false,
            cx.listener(|this, _, _, cx| {
                this.xtream_open = !this.xtream_open;
                cx.notify();
            }),
        )))
        .when(self.xtream_open, |d| {
            d.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(rgb(0x161D29))
                    .child(
                        div()
                            .text_base()
                            .text_color(rgb(HINT))
                            .child("Заполните, если провайдер дал логин и пароль вместо ссылки:"),
                    )
                    .child(self.link_field(
                        "Адрес сервера",
                        FocusedInput::XtreamServer,
                        "Например: http://tv.example.com:8080",
                        cx,
                    ))
                    .child(self.link_field("Логин", FocusedInput::XtreamUser, "Логин от провайдера", cx))
                    .child(self.link_field("Пароль", FocusedInput::XtreamPass, "Пароль от провайдера", cx))
                    .child(div().flex().child(big_btn(
                        "Войти по логину и паролю",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.apply_xtream_login();
                            cx.notify();
                        }),
                    ))),
            )
        })
        .child(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(big_btn(
                    if self.editing_catalog.is_some() {
                        "Сохранить и обновить"
                    } else {
                        "Добавить и загрузить"
                    },
                    true,
                    cx.listener(|this, _, _, cx| {
                        this.focused_input = FocusedInput::None;
                        this.start_import();
                        cx.notify();
                    }),
                ))
                .when(!self.sources.is_empty(), |d| {
                    d.child(big_btn(
                        "Отмена",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.add_form_open = false;
                            this.cancel_edit_catalog();
                            cx.notify();
                        }),
                    ))
                })
                .when_some(self.editing_catalog, |d, id| {
                    let confirm =
                        matches!(self.pending_delete, Some((pid, until)) if pid == id && until >= Self::now_ts());
                    d.child(
                        big_btn(
                            if confirm {
                                "Нажмите ещё раз, чтобы удалить"
                            } else {
                                "Удалить список"
                            },
                            confirm,
                            cx.listener(move |this, _, _, cx| {
                                this.request_delete_catalog(id);
                                cx.notify();
                            }),
                        )
                        .when(confirm, |b| b.bg(rgb(0xB91C1C)).hover(|s| s.bg(rgb(0xDC2626)))),
                    )
                }),
        )
        .when(!self.status_msg.is_empty(), |d| {
            d.child(div().text_base().text_color(rgb(HINT)).child(self.status_msg.clone()))
        })
        .into_any_element()
    }

    fn render_bottom_bar(
        &self,
        selected: Option<&Channel>,
        now_p: Option<&EpgProgram>,
        pct: u8,
        win_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Unified timeline: shows playback/seek position, buffered region, and hover preview on one bar.
        let now_wall_ts = Self::now_ts();
        let (mut pos_s, mut dur_s, cache_dur) = self
            .mpv
            .as_ref()
            .map(|m| m.playback_progress())
            .unwrap_or((0.0, 0.0, 0.0));
        // Archive: show the position inside the PROGRAMME (not inside the short stream window).
        let archive_shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
        let archive_view = match (&self.archive_ctx, self.archive_start_ts) {
            (Some((_, p)), Some(st)) if self.is_playing_archive => {
                let (ps, pe) = (p.start_ts + archive_shift, p.end_ts + archive_shift);
                Some((ps, pe, st + pos_s as i64))
            }
            _ => None,
        };
        if let Some((ps, pe, wall)) = archive_view {
            dur_s = (pe - ps).max(1) as f64;
            pos_s = ((wall - ps) as f64).clamp(0.0, dur_s);
        }
        let archive_ps = archive_view.map(|v| v.0).unwrap_or(0);
        let archive_wall = archive_view.map(|v| v.2);
        let is_seekable = archive_view.is_some() && dur_s > 1.0;
        let has_arch = selected.map(|c| c.has_archive()).unwrap_or(false);
        let live_seek_prog = if !is_seekable {
            now_p.cloned().zip(selected.cloned())
        } else {
            None
        };
        let can_seek_timeline = is_seekable || live_seek_prog.is_some();
        // Right edge of what may be selected: archive of a programme still on air stops at "now".
        let seek_limit_frac = if is_seekable && self.archive_end_ts > now_wall_ts {
            ((now_wall_ts - archive_ps - 3) as f64 / dur_s).clamp(0.0, 1.0) as f32
        } else {
            1.0
        };

        let (scrubber_frac, buf_frac) = if is_seekable {
            let s = (pos_s / dur_s).clamp(0.0, 1.0) as f32;
            (s, s)
        } else if let Some(p) = now_p {
            let shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
            let p_start = p.start_ts + shift;
            let p_end = p.end_ts + shift;
            let p_dur = (p_end - p_start).max(1) as f64;
            let play_ts = if self.paused && cache_dur > 1.0 {
                (now_wall_ts as f64 - cache_dur).max(p_start as f64)
            } else {
                now_wall_ts as f64
            };
            let s = ((play_ts - p_start as f64) / p_dur).clamp(0.0, 1.0) as f32;
            let b = ((play_ts + cache_dur - p_start as f64) / p_dur).clamp(s as f64, 1.0) as f32;
            (s, b)
        } else {
            let s = (pct as f32 / 100.0).clamp(0.0, 1.0);
            (s, s)
        };
        // Zones of the bar (fractions of the bar): [0, zone_from) the past that cannot be reached,
        // [zone_from, scrubber) reachable past, [scrubber, zone_to] reachable "ahead" (the part
        // of an archive up to "now", or what a pause has stored), the rest is the future.
        let (zone_from, zone_to, live_p_dur) = if is_seekable {
            (0.0, seek_limit_frac, dur_s)
        } else if let Some(p) = now_p {
            let p_dur = ((p.end_ts - p.start_ts).max(1)) as f64;
            let from = if has_arch {
                0.0
            } else {
                let back = self
                    .mpv
                    .as_ref()
                    .and_then(|m| m.seekable_range())
                    .map_or(0.0, |(st, _)| (pos_s - st).max(0.0));
                (scrubber_frac as f64 - back / p_dur).max(0.0) as f32
            };
            (from, buf_frac.max(scrubber_frac), p_dur)
        } else {
            (0.0, scrubber_frac, 1.0)
        };
        let zone_from = zone_from.min(scrubber_frac);
        let wall_clock = Local::now().format("%H:%M").to_string();
        let (mode_pill_label, mode_pill_bg) = if self.last_reconnecting {
            ("НЕТ СВЯЗИ", rgb(0xDC2626))
        } else if self.last_buffering {
            ("ЖДЁМ...", rgb(0xD97706))
        } else if self.is_playing_archive {
            ("АРХИВ", rgb(0x059669))
        } else if self.paused {
            ("ПАУЗА", rgb(0xD97706))
        } else {
            ("ЭФИР", rgb(0x0284C7))
        };
        let shift = selected.map(|c| (c.tvg_shift_hours as i64) * 3600).unwrap_or(0);
        let left_time_label = if let Some(w) = archive_wall {
            DateTime::from_timestamp(w, 0)
                .map(|d| d.with_timezone(&Local).format("%H:%M:%S").to_string())
                .unwrap_or_default()
        } else if let Some(p) = now_p {
            Self::format_hhmm(p.start_ts + shift)
        } else {
            wall_clock.clone()
        };
        let right_time_label = if is_seekable {
            Self::format_hhmm(archive_ps + dur_s as i64)
        } else if let Some(p) = now_p {
            Self::format_hhmm(p.end_ts + shift)
        } else {
            String::new()
        };
        let hover_label = self.hover_scrubber_frac.and_then(|hf| {
            if is_seekable && hf > seek_limit_frac {
                Some("Ещё не показали".to_string())
            } else if is_seekable {
                let target = archive_ps + (hf as f64 * dur_s) as i64;
                let delta_s = target - archive_wall.unwrap_or(target);
                Some(format!(
                    "{} ({})",
                    Self::format_hhmm(target),
                    format_signed_delta(delta_s)
                ))
            } else if let Some(p) = now_p {
                let p_start = p.start_ts + shift;
                let p_end = p.end_ts + shift;
                let p_dur = (p_end - p_start).max(1);
                let target_ts = p_start + (hf as f64 * p_dur as f64) as i64;
                let delta_s = target_ts - now_wall_ts;
                if !has_arch {
                    // Only what the buffer holds can be reached; the rest of the past has no archive.
                    if hf < zone_from {
                        return Some("Архива нет".to_string());
                    }
                    if hf > zone_to {
                        return Some("Ещё не показали".to_string());
                    }
                } else if delta_s > -5 {
                    return Some("Ещё не показали".to_string());
                }
                Some(format!(
                    "{} ({})",
                    Self::format_hhmm(target_ts),
                    format_signed_delta(delta_s)
                ))
            } else {
                None
            }
        });
        let compact = win_w < 900.0;
        let can_return_live = self.is_playing_archive || self.paused;
        let (back_n, forward_n) = self.current_seek_amounts();
        let (can_back, can_forward) = (back_n.is_some(), forward_n.is_some());
        let _ = has_arch;
        let selected_id = selected.map(|c| c.id);
        // Fixed geometry so cursor X maps 1:1 to timeline & floating tooltip
        // Left: px_4 (16) + badge (92) + gap_2 (8) + left_time (72) + gap_2 (8) = 196
        // Right: gap_2 (8) + right_time (122) + px_4 (16) = 146
        // (all of it times the UI scale: rem paddings and u() sizes grow together)
        let k = self.ui_k;
        let bar_left_x = 196.0 * k;
        let scrubber_bar_w = (win_w - bar_left_x - 146.0 * k).max(1.0);
        let hover_tooltip = self.hover_scrubber_frac.zip(hover_label).map(|(hf, lbl)| {
            let raw_x = bar_left_x + hf * scrubber_bar_w - 58.0 * k;
            let clamped_x = raw_x.clamp(12.0, (win_w - 150.0 * k).max(12.0));
            (hf, clamped_x, lbl)
        });

        div()
            .relative()
            .h(px(self.bar_h()))
            .w_full()
            .bg(rgb(0x111620))
            .border_t_1()
            .border_color(rgb(0x1F2735))
            .flex()
            .flex_col()
            .child(
                // Clear unified timeline row: mode badge + start time + bar + end/buffer time
                div()
                    .h(self.u(30.0))
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(self.u(92.0))
                            .h(self.u(22.0))
                            .rounded_full()
                            .bg(mode_pill_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(0xFFFFFF))
                            .gap_1()
                            .when(self.last_buffering || self.archive_pending, |d| {
                                d.child(self.spinner("wait-spinner", 14.0, rgb(0xFFFFFF)))
                            })
                            .child(mode_pill_label),
                    )
                    .child(
                        div()
                            .w(self.u(72.0))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xE2E8F0))
                            .child(left_time_label),
                    )
                    .child(
                        div()
                            .id("scrubber-bar")
                            .relative()
                            .flex_1()
                            .h(self.u(22.0))
                            .flex()
                            .items_center()
                            .when(
                                can_seek_timeline
                                    && self.hover_scrubber_frac.is_none_or(|hf| {
                                        hf >= zone_from
                                            && hf
                                                <= if is_seekable {
                                                    seek_limit_frac
                                                } else if has_arch {
                                                    scrubber_frac
                                                } else {
                                                    zone_to
                                                }
                                    }),
                                |d| d.cursor_pointer(),
                            )
                            .on_mouse_move(cx.listener(move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                                let x = f32::from(ev.position.x) - bar_left_x;
                                let frac = (x / scrubber_bar_w).clamp(0.0, 1.0);
                                this.hover_scrubber_frac = Some(frac);
                                cx.notify();
                            }))
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                if !*hovered {
                                    this.hover_scrubber_frac = None;
                                    cx.notify();
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    let x = f32::from(ev.position.x) - bar_left_x;
                                    let frac = (x / scrubber_bar_w).clamp(0.0, 1.0) as f64;
                                    if is_seekable {
                                        if frac as f32 > seek_limit_frac {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else if let Some(ch) = this.selected_channel() {
                                            let target = archive_ps + (frac * dur_s) as i64;
                                            this.seek_to_wall(&ch, target);
                                        }
                                    } else if live_seek_prog.is_some() && !has_arch {
                                        // No archive: only the stored part (what the buffer holds) can be reached.
                                        let f = frac as f32;
                                        if f < zone_from {
                                            this.show_hint(
                                                "У этого канала нет архива: дальше назад перематывать нельзя",
                                            );
                                        } else if f > zone_to {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else if let Some(m) = &this.mpv {
                                            m.seek_relative(((f - scrubber_frac) as f64 * live_p_dur) as i64);
                                        }
                                    } else if let Some((ref prog, ref ch)) = live_seek_prog {
                                        let shift = (ch.tvg_shift_hours as i64) * 3600;
                                        let p_start = prog.start_ts + shift;
                                        let p_end = prog.end_ts + shift;
                                        let p_dur = (p_end - p_start).max(1);
                                        let offset_s = (frac * p_dur as f64) as i64;
                                        if p_start + offset_s >= this.live_picture_wall(Self::now_ts()) - 5 {
                                            this.show_hint("Эта часть ещё не показана: вперёд перематывать нельзя");
                                        } else {
                                            this.start_archive_at(ch, prog, offset_s);
                                        }
                                    } else {
                                        this.show_hint("Нет данных о передаче: перематывать нельзя");
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .relative()
                                    .h(self.u(8.0))
                                    .w_full()
                                    .rounded_full()
                                    // The future: the darkest part of the track.
                                    .bg(rgb(0x182030))
                                    .overflow_hidden()
                                    // The past that cannot be reached: muted red, clearly darker than the blue.
                                    .when(zone_from > 0.0, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left_0()
                                                .w(relative(zone_from))
                                                .bg(rgb(0x7F3B46)),
                                        )
                                    })
                                    // Reachable and still ahead of the thumb: dim.
                                    .when(zone_to > scrubber_frac, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(scrubber_frac))
                                                .w(relative(zone_to - scrubber_frac))
                                                .bg(if self.last_buffering {
                                                    rgb(0x92580B)
                                                } else {
                                                    rgb(0x4B6A86)
                                                }),
                                        )
                                    })
                                    // Reachable and behind the thumb: bright.
                                    .when(scrubber_frac > zone_from, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(relative(zone_from))
                                                .w(relative(scrubber_frac - zone_from))
                                                .bg(if self.last_buffering {
                                                    rgb(0xF59E0B)
                                                } else if is_seekable {
                                                    rgb(0x34D399)
                                                } else {
                                                    rgb(0x38BDF8)
                                                }),
                                        )
                                    }),
                            )
                            .child(
                                // Seek/playback thumb right on the shared timeline
                                div()
                                    .absolute()
                                    .top(self.u(4.0))
                                    .left(relative(scrubber_frac.clamp(0.0, 0.99)))
                                    .ml(px(-7.0))
                                    .w(self.u(14.0))
                                    .h(self.u(14.0))
                                    .rounded_full()
                                    .bg(rgb(0xF8FAFC))
                                    .border_2()
                                    .border_color(if self.last_buffering {
                                        rgb(0xF59E0B)
                                    } else if is_seekable {
                                        rgb(0x10B981)
                                    } else {
                                        rgb(0x38BDF8)
                                    }),
                            )
                            .when_some(hover_tooltip.as_ref().map(|(hf, _, _)| *hf), |d, hf| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(self.u(3.0))
                                        .left(relative(hf))
                                        .w(self.u(2.0))
                                        .h(self.u(16.0))
                                        .rounded_full()
                                        .bg(rgb(0xF8FAFC)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w(self.u(122.0))
                            .flex()
                            .justify_end()
                            .whitespace_nowrap()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0xCBD5E1))
                            .child(right_time_label),
                    ),
            )
            .child(
                // One row: two short lines on the left, the buttons on the right.
                div()
                    .flex_1()
                    .w_full()
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when(self.fullscreen, |d| {
                                d.child(self.chip_btn(
                                    "Свернуть окно",
                                    false,
                                    cx.listener(|t, _, window, cx| {
                                        t.fullscreen = !t.fullscreen;
                                        window.toggle_fullscreen();
                                        t.trigger_auto_osd(5);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when((self.last_reconnecting || self.slow_wait()) && win_w >= 1100.0, |d| {
                                d.child(self.chip_btn(
                                    "Другой канал",
                                    true,
                                    cx.listener(|t, _, _, cx| {
                                        t.step_channel(1);
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(self.prev_channel_id.is_some() && win_w >= 1100.0, |d| {
                                d.child(self.chip_btn(
                                    "Прошлый канал",
                                    false,
                                    cx.listener(|t, _, _, cx| {
                                        if let Some(p) = t.prev_channel_id {
                                            t.tune_channel_by_id(p);
                                        }
                                        cx.notify();
                                    }),
                                ))
                            })
                            .when(can_return_live, |d| {
                                d.child(self.chip_btn(
                                    "В прямой эфир",
                                    true,
                                    cx.listener(move |t, _, _, cx| {
                                        if let Some(id) = selected_id {
                                            t.tune_channel_by_id(id);
                                        }
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(
                                // Transport: back, play/pause, forward
                                div()
                                    .px_1()
                                    .py_1()
                                    .rounded_full()
                                    .bg(rgb(0x161E2E))
                                    .border_1()
                                    .border_color(rgb(0x232E42))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .when(can_back, |d| {
                                        let n = back_n.unwrap_or(15);
                                        d.child(self.seek_btn(
                                            icons::REWIND_15,
                                            if compact {
                                                String::new()
                                            } else {
                                                format!("Назад {n} с")
                                            },
                                            false,
                                            cx.listener(move |t, _, _, cx| {
                                                t.seek_back(n);
                                                cx.notify();
                                            }),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .w(self.u(54.0))
                                            .h(self.u(54.0))
                                            .rounded_full()
                                            .bg(if self.paused { rgb(0xF59E0B) } else { rgb(0x2563EB) })
                                            .hover(|s| s.bg(rgb(0x3B82F6)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|t, _, _, cx| {
                                                    t.toggle_pause();
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                svg()
                                                    .data(if self.paused { icons::PLAY } else { icons::PAUSE })
                                                    .size(self.u(22.0))
                                                    .text_color(rgb(0xFFFFFF)),
                                            ),
                                    )
                                    .when(can_forward, |d| {
                                        let n = forward_n.unwrap_or(15);
                                        d.child(self.seek_btn(
                                            icons::FORWARD_15,
                                            if compact {
                                                String::new()
                                            } else {
                                                format!("Вперёд {n} с")
                                            },
                                            false,
                                            cx.listener(move |t, _, _, cx| {
                                                t.seek_forward(n);
                                                cx.notify();
                                            }),
                                        ))
                                    }),
                            )
                            .child(self.volume_control(win_w / self.ui_k >= 1200.0, cx))
                            .when(selected.is_some(), |d| {
                                // Star: gold when the channel is in the favourites; the word only in a wide window.
                                let fav = selected.map(|c| c.is_favorite).unwrap_or(false);
                                d.child(
                                    div()
                                        .h(self.u(46.0))
                                        .min_w(self.u(46.0))
                                        .px(self.u(12.0))
                                        .rounded_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_2()
                                        .whitespace_nowrap()
                                        .bg(if fav { rgb(0x92400E) } else { rgb(0x161E2E) })
                                        .hover(|s| s.bg(if fav { rgb(0xB45309) } else { rgb(0x273244) }))
                                        .border_1()
                                        .border_color(if fav { rgb(0xFBBF24) } else { rgb(0x232E42) })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|t, _, _, cx| {
                                                t.toggle_current_favorite();
                                                cx.notify();
                                            }),
                                        )
                                        .child(
                                            svg()
                                                .data(if fav { icons::STAR_FULL } else { icons::STAR_OUTLINE })
                                                .size(self.u(22.0))
                                                .text_color(if fav { rgb(0xFBBF24) } else { rgb(0xCBD5E1) }),
                                        )
                                        .when(win_w >= 1200.0, |d| {
                                            d.child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgb(0xF8FAFC))
                                                    .child("Избранное"),
                                            )
                                        }),
                                )
                            })
                            .child(
                                // Guide button (only the icon in a narrow window)
                                div()
                                    .h(self.u(46.0))
                                    .px(if compact { self.u(12.0) } else { self.u(16.0) })
                                    .rounded_full()
                                    .bg(if self.active_view == ActiveView::EpgGrid {
                                        rgb(0x2563EB)
                                    } else {
                                        rgb(0x161E2E)
                                    })
                                    .hover(|s| s.bg(rgb(0x233044)))
                                    .border_1()
                                    .border_color(if self.active_view == ActiveView::EpgGrid {
                                        rgb(0x38BDF8)
                                    } else {
                                        rgb(0x232E42)
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|t, _, _, cx| {
                                            t.active_view = if t.active_view == ActiveView::EpgGrid {
                                                t.epg_offset_hours = 0;
                                                ActiveView::Player
                                            } else {
                                                t.refresh_epg_window();
                                                ActiveView::EpgGrid
                                            };
                                            cx.notify();
                                        }),
                                    )
                                    .child(svg().data(icons::GUIDE).size(self.u(18.0)).text_color(rgb(0xE2E8F0)))
                                    .when(!compact, |d| {
                                        d.child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child("Программа"),
                                        )
                                    }),
                            )
                            .child(self.svg_circle_btn(
                                icons::FULLSCREEN,
                                46.0,
                                20.0,
                                self.fullscreen,
                                cx.listener(|t, _, w, cx| {
                                    t.fullscreen = !t.fullscreen;
                                    w.toggle_fullscreen();
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .when_some(hover_tooltip, |d, (_, tip_x, lbl)| {
                d.child(
                    div()
                        .absolute()
                        .top(self.u(30.0))
                        .left(px(tip_x))
                        .px_2p5()
                        .py_1()
                        .rounded_lg()
                        .bg(rgb(0x0F172A))
                        .border_1()
                        .border_color(rgb(0x38BDF8))
                        .shadow_lg()
                        .whitespace_nowrap()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(0xF8FAFC))
                        .child(lbl),
                )
            })
    }

    /// Text button of the status row under the timeline.
    fn chip_btn(
        &self,
        label: &'static str,
        accent: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(46.0))
            .px_4()
            .rounded_full()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_base()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .bg(if accent { rgb(0x059669) } else { rgb(0x1B2434) })
            .hover(|s| s.bg(if accent { rgb(0x10B981) } else { rgb(0x273244) }))
            .text_color(rgb(0xF8FAFC))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(label)
    }

    /// Rewind/forward button with a word on it, so nobody has to guess what the arrow does.
    fn seek_btn(
        &self,
        icon_data: &'static [u8],
        label: String,
        dim: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .h(self.u(46.0))
            .min_w(self.u(46.0))
            .px_3()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .bg(rgb(0x1B2434))
            .hover(|s| s.bg(rgb(0x273244)))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(
                svg()
                    .data(icon_data)
                    .size(self.u(18.0))
                    .text_color(if dim { rgb(0x64748B) } else { rgb(0xCBD5E1) }),
            )
            .when(!label.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .whitespace_nowrap()
                        .text_color(if dim { rgb(0x64748B) } else { rgb(0xE2E8F0) })
                        .child(label),
                )
            })
    }

    fn svg_circle_btn(
        &self,
        icon_data: &'static [u8],
        size_px: f32,
        icon_px: f32,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .w(self.u(size_px))
            .h(self.u(size_px))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2434) })
            .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(icon_px)).text_color(if active {
                rgb(0xFFFFFF)
            } else {
                rgb(0xCBD5E1)
            }))
    }

    fn rail_tab(
        &self,
        label: &'static str,
        icon_data: &'static [u8],
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .w_full()
            .py(self.u(if self.last_win_h < 640.0 { 4.0 } else { 10.0 }))
            .rounded_xl()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .cursor_pointer()
            .bg(if active { rgb(0x1E3A8A) } else { rgb(0x0D1119) })
            .hover(|s| s.bg(if active { rgb(0x1E40AF) } else { rgb(0x161D29) }))
            .border_1()
            .border_color(if active { rgb(0x38BDF8) } else { rgb(0x0D1119) })
            .on_mouse_down(MouseButton::Left, handler)
            .child(svg().data(icon_data).size(self.u(20.0)).text_color(if active {
                rgb(0x38BDF8)
            } else {
                rgb(0x64748B)
            }))
            .child(
                div()
                    .text_sm()
                    .font_weight(if active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if active { rgb(0xF8FAFC) } else { rgb(0xC0C8D2) })
                    .child(SharedString::from(label)),
            )
    }

    fn pill_btn(
        &self,
        label: &'static str,
        active: bool,
        handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .px_3()
            .py_1p5()
            .rounded_lg()
            .bg(if active { rgb(0x2563EB) } else { rgb(0x1B2332) })
            .hover(|s| s.bg(if active { rgb(0x3B82F6) } else { rgb(0x273244) }))
            .border_1()
            .border_color(if active { rgb(0x38BDF8) } else { rgb(0x273244) })
            .text_color(if active { rgb(0xFFFFFF) } else { rgb(0xE2E8F0) })
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
            .child(SharedString::from(label))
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

fn format_signed_delta(delta_secs: i64) -> String {
    let sign = if delta_secs < 0 { "−" } else { "+" };
    let abs = delta_secs.abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    let s = abs % 60;
    if h > 0 {
        format!("{sign}{h}ч {m:02}м")
    } else if m > 0 {
        format!("{sign}{m}м {s:02}с")
    } else {
        format!("{sign}{s}с")
    }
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

/// Which rewind buttons make sense: (back, forward). Back needs an archive, an archive stream or a pause;
/// forward only exists while we are behind the live picture.
/// What the "back" and "forward" buttons can really do right now.
struct SeekState {
    archive: bool,
    paused: bool,
    has_archive: bool,
    /// Recording: seconds between the picture and the live picture.
    behind_live: Option<i64>,
    /// Recording: seconds back to the oldest moment the provider still keeps.
    retention_left: Option<i64>,
    /// The player's own buffer: seconds behind and ahead of the picture.
    buffer_back: Option<f64>,
    buffer_forward: Option<f64>,
}

/// Seconds the buttons move, at most `step` and never a useless 1-2 s; `None` = the button is hidden.
/// The labels show these numbers, so they tell the truth ("Назад 8 с" when only 8 s are left).
fn seek_amounts(s: &SeekState, step: i64) -> (Option<i64>, Option<i64>) {
    let fit = |x: i64| (x >= 3).then_some(x.min(step));
    let buffer = |x: Option<f64>| x.and_then(|v| fit(v as i64));
    if s.archive {
        (
            s.retention_left.map_or(Some(step), fit),
            s.behind_live.map_or(Some(step), fit),
        )
    } else if s.has_archive {
        // Live or paused with an archive: back always works (the archive); forward only in the buffer.
        (Some(step), if s.paused { buffer(s.buffer_forward) } else { None })
    } else if s.paused {
        (buffer(s.buffer_back), buffer(s.buffer_forward))
    } else {
        (buffer(s.buffer_back), None)
    }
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
    #[test]
    fn source_limit_fails_instead_of_cutting() {
        use std::io::Read;
        let mut r = super::LimitedRead {
            inner: std::io::repeat(b'a'),
            left: 1000,
        };
        let mut sink = Vec::new();
        let err = r.read_to_end(&mut sink).unwrap_err();
        assert!(err.to_string().contains("слишком большой"));
        assert!(sink.len() <= 1000);
    }

    use super::{SeekState, est_lines, pct_encode, seek_amounts, subtitle_fallback};

    #[test]
    fn rewind_buttons_follow_the_rules() {
        let base = SeekState {
            archive: false,
            paused: false,
            has_archive: false,
            behind_live: None,
            retention_left: None,
            buffer_back: None,
            buffer_forward: None,
        };
        // live without an archive: only what the buffer holds, never forward
        let live = SeekState {
            buffer_back: Some(8.4),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&live, 15), (Some(8), None));
        assert_eq!(
            seek_amounts(
                &SeekState {
                    buffer_back: Some(40.0),
                    ..base_copy(&base)
                },
                15
            ),
            (Some(15), None)
        );
        assert_eq!(
            seek_amounts(
                &SeekState {
                    buffer_back: Some(2.0),
                    ..base_copy(&base)
                },
                15
            ),
            (None, None)
        );
        assert_eq!(seek_amounts(&base_copy(&base), 15), (None, None)); // nothing known: nothing offered
        // live with an archive: back is always 15, no forward
        assert_eq!(
            seek_amounts(
                &SeekState {
                    has_archive: true,
                    ..base_copy(&base)
                },
                15
            ),
            (Some(15), None)
        );
        // pause: forward is limited by what is buffered ahead
        let paused = SeekState {
            paused: true,
            buffer_back: Some(30.0),
            buffer_forward: Some(5.0),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&paused, 15), (Some(15), Some(5)));
        // recording: forward stops where live begins, back where the provider's memory ends
        let rec = SeekState {
            archive: true,
            behind_live: Some(9),
            retention_left: Some(4),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&rec, 15), (Some(4), Some(9)));
        let at_live = SeekState {
            archive: true,
            behind_live: Some(1),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&at_live, 15), (Some(15), None));
        // helper: SeekState is not Copy, copy by fields
        fn base_copy(b: &SeekState) -> SeekState {
            SeekState {
                archive: b.archive,
                paused: b.paused,
                has_archive: b.has_archive,
                behind_live: b.behind_live,
                retention_left: b.retention_left,
                buffer_back: b.buffer_back,
                buffer_forward: b.buffer_forward,
            }
        }
    }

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
