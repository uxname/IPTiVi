use super::*;

impl IptiviApp {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        db: Arc<Mutex<Database>>,
        single_guard: Option<crate::single_instance::SingleInstanceGuard>,
        init_view: Option<&'static str>,
        ui_scale_override: Option<f32>,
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
            cached_rows: Vec::new(),
            search_everywhere: true,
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
                | Some("settings-form-long")
                | Some("settings-report") => ActiveView::Settings,
                Some("home") => ActiveView::Home,
                Some(
                    "player" | "player-pause" | "player-full" | "player-drawer" | "player-zap" | "player-reserve"
                    | "search",
                ) => ActiveView::Player,
                _ if home_cfg.start_on_home || selected_channel_id.is_none() => ActiveView::Home,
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
            dev_zap_at: None,
            inspected_epg: None,
            osd_visible: false,
            drawer_open: false,
            drawer_hover: false,
            was_fullscreen: false,
            osd_hide_at_ts: None,
            last_osd_mouse_at: std::time::Instant::now() - Duration::from_secs(10),
            last_key_at: std::time::Instant::now() - Duration::from_secs(10),
            last_buffering: false,
            last_reconnecting: false,
            fullscreen: false,
            paused: false,
            is_playing_archive: false,
            hover_scrubber_frac: None,
            bar_hovered: false,
            muted: settings.muted,
            volume: settings.volume as i64,
            screen_lock: crate::screenlock::ScreenLock::new(),
            hwdec_mode: settings.hwdec,
            auto_refresh_hours: settings.auto_refresh_hours,
            reserve_minutes: settings.reserve_minutes,
            reserve_temp: None,
            reserve_filling: false,
            reserve_fill_since: None,
            reserve_samples: std::collections::VecDeque::new(),
            reserve_trend: crate::reserve::Trend::Flat,
            reserve_stalls: crate::reserve::StallWindow::default(),
            reserve_grace_until: std::time::Instant::now(),
            reserve_offer: false,
            reserve_declined: None,
            reserve_last_log: std::time::Instant::now(),
            reserve_epoch: std::time::Instant::now(),
            reserve_last_sec: 0,
            reserve_dev_secs: None,
            show_osd_on_switch: settings.show_osd_on_switch,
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
            live_mark: None,
            live_button_seen: seek::LiveButton::Hidden,
            behind_dev_secs: None,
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
            ui_scale: settings.ui_scale,
            ui_scale_override,
            keep_panel: settings.keep_panel,
            reduce_motion: settings.reduce_motion,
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
            pending_clear_stats: None,
            intro_seen,
            cursor_hidden: false,
            caption_key: String::new(),
            caption_margins: (None, std::time::Instant::now() - Duration::from_secs(5)),
            window_active: true,
            offline: false,
            net_probe: habits::new_probe(),
            last_net_check: std::time::Instant::now() - Duration::from_secs(60),
            settings_notice: None,
            report_slot: Arc::new(Mutex::new(None)),
            report_busy: Arc::new(AtomicBool::new(false)),
            report_result: None,
            open_slot: Arc::new(Mutex::new(None)),
            open_note: None,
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
                "Не удалось открыть файл с данными. Видео работает, но список каналов добавить и сохранить настройки нельзя. Закройте IPTiVi и запустите снова; если не поможет, освободите место на диске."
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
        if init_view == Some("settings-report") {
            // Invented path and answer: to look at the "Помощь" card. Nothing is written.
            app.report_result = Some(Ok(PathBuf::from("/home/me/Документы/iptivi-report-20261208-1200.txt")));
            app.settings_scroll.scroll_to_top_of_item(5);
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
            if init_view.is_some_and(|v| v.starts_with("player")) {
                app.behind_dev_secs = std::env::var("IPTIVI_BEHIND").ok().and_then(|v| v.parse().ok());
            }
            if init_view == Some("player-reserve") {
                app.reserve_temp = Some(3);
                app.reserve_dev_secs = Some(160);
                match std::env::var("IPTIVI_RESERVE_STATE").as_deref() {
                    Ok("fill") => {
                        app.reserve_filling = true;
                        app.reserve_fill_since = Some(std::time::Instant::now());
                        app.reserve_dev_secs = Some(80);
                    }
                    Ok("offer") => {
                        app.reserve_temp = None;
                        app.reserve_dev_secs = None;
                        app.reserve_offer = true;
                    }
                    Ok("settings") => {
                        // The settings screen scrolled to the reserve block (card 2: lists, viewing, reserve).
                        app.reserve_temp = None;
                        app.reserve_dev_secs = None;
                        app.active_view = ActiveView::Settings;
                        app.settings_scroll.scroll_to_item(2);
                    }
                    _ => app.reserve_trend = crate::reserve::Trend::Up,
                }
                app.trigger_auto_osd(3600);
            }
            // Developer view `search`: a query typed in the channel list (IPTIVI_SEARCH, IPTIVI_SEARCH_SCOPE=group).
            if init_view == Some("search") {
                app.search_query = std::env::var("IPTIVI_SEARCH").unwrap_or_else(|_| "спорт".to_string());
                app.search_everywhere = std::env::var("IPTIVI_SEARCH_SCOPE").as_deref() != Ok("group");
                app.input_cursor = app.search_query.chars().count();
                app.rebuild_filtered_cache();
                app.trigger_auto_osd(3600);
            }
            if init_view == Some("player-zap") || std::env::var("IPTIVI_ZAP").is_ok() {
                app.dev_zap_at = Some(std::time::Instant::now() + Duration::from_secs(8));
            }
            if init_view == Some("player-pause") {
                app.dev_pause_at = Some(std::time::Instant::now() + Duration::from_secs(8));
            }
            if matches!(init_view, Some("player-full" | "player-drawer")) {
                window.toggle_fullscreen();
                app.trigger_auto_osd(3600);
                app.drawer_open = init_view == Some("player-drawer");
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
                    let report_changed = app.poll_report();
                    app.maybe_run_maintenance();
                    app.track_watch();
                    let on_air =
                        app.active_view == ActiveView::Player && app.selected_channel_id.is_some() && !app.paused;
                    app.screen_lock.set(on_air);
                    let delete_expired = match app.pending_delete {
                        Some((_, until)) if until < Self::now_ts() => {
                            app.commit_pending_delete();
                            true
                        }
                        _ => false,
                    };
                    if app.dev_zap_at.is_some_and(|t| std::time::Instant::now() >= t) {
                        app.dev_zap_at = None;
                        app.step_channel(1);
                    }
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
                    if let Some(hide_ts) = app.osd_hide_at_ts
                        && Self::now_ts() >= hide_ts
                    {
                        app.osd_hide_at_ts = None;
                        app.osd_visible = false;
                        osd_changed = true;
                    }

                    let mut num_committed = false;
                    if let Some(deadline) = app.channel_num_deadline
                        && std::time::Instant::now() >= deadline
                    {
                        app.commit_channel_number();
                        num_committed = true;
                    }

                    let mut stream_changed = false;
                    if let Some(mpv) = &app.mpv {
                        let snap = mpv.snapshot();
                        // A lost stream starts again from a new place: the old anchor is wrong until measured again.
                        if snap.reconnecting && !app.last_reconnecting {
                            app.live_anchor = None;
                        }
                        if app.last_reconnecting
                            && !snap.reconnecting
                            && !app.is_playing_archive
                            && let Some(ch) = app.selected_channel()
                        {
                            app.probe_live_anchor(&ch);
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

                    let reserve_changed = app.poll_reserve();
                    let live_changed = app.refresh_live_mark();
                    let playing_seekable = app.is_playing_archive
                        && app.mpv.as_ref().map(|m| m.playback_progress().1 > 1.0).unwrap_or(false);
                    if imported
                        || report_changed
                        || net_changed
                        || delete_expired
                        || archive_ready
                        || phone_got
                        || logos_ready
                        || raise_now
                        || osd_changed
                        || num_committed
                        || stream_changed
                        || reserve_changed
                        || live_changed
                        || playing_seekable
                        || ticks.is_multiple_of(20)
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
}
