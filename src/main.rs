mod app;
mod backup;
mod catchup;
mod db;
mod extproc;
mod home;
mod housekeeping;
mod icons;
mod logger;
mod logos;
mod m3u;
mod models;
mod net;
mod phone_setup;
mod player;
mod report;
mod reserve;
mod screenlock;
mod search;
mod single_instance;
mod textedit;
mod theme;
mod xmltv;

use app::IptiviApp;
use db::Database;
use gpui::{App, AppContext as _, Bounds, Size, WindowBounds, WindowOptions, px};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn default_db_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("iptivi")
        .join("iptivi.db")
}

fn main() {
    // Contract from /usr/include/mpv/client.h: LC_NUMERIC must be "C".
    unsafe {
        let c_locale = c"C";
        libc::setlocale(libc::LC_NUMERIC, c_locale.as_ptr());
    }

    // Everything the program writes (database with account passwords, logs, caches) is private
    // to its owner from the first byte, including the -wal/-shm files SQLite creates later.
    unsafe {
        libc::umask(0o077);
    }

    // Many threads (mpv, GPU driver, UI) each get a 64 MB glibc arena that keeps freed memory.
    // Two arenas cut resident memory with no measurable speed loss.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }

    // On Debian + KDE (Wayland with XWayland), prefer X11/XWayland unless
    // IPTIVI_NATIVE_WAYLAND=1 is explicitly set, so libmpv can embed zero-copy via `wid`.
    if std::env::var_os("IPTIVI_NATIVE_WAYLAND").is_none() && std::env::var_os("DISPLAY").is_some() {
        unsafe {
            std::env::remove_var("WAYLAND_DISPLAY");
        }
    }

    logger::init();

    let args: Vec<String> = std::env::args().collect();
    // Packaging check: the bundled libmpv must accept every option the program sets (no window needed).
    if args.get(1).map(String::as_str) == Some("--selftest-player") {
        for hwdec in ["auto-copy", "no"] {
            match player::MpvEngine::new(None, hwdec, 64) {
                Ok(engine) => {
                    if let Err(e) = engine.check_hwdec_option() {
                        eprintln!("decoder option FAILED (hwdec={hwdec}): {e}");
                        std::process::exit(1);
                    }
                    println!("player init ok (hwdec={hwdec})");
                    // Not an error: an old libmpv without them just keeps the small buffer.
                    let missing = engine.missing_reserve_options();
                    if missing.is_empty() {
                        println!("reserve options ok (hwdec={hwdec})");
                    } else {
                        println!("reserve options missing: {missing:?}");
                    }
                }
                Err(e) => {
                    eprintln!("player init FAILED (hwdec={hwdec}): {e}");
                    std::process::exit(1);
                }
            }
        }
        return;
    }
    let is_cli_import = args.len() >= 3 && args[1] == "--import";

    let single_guard = if !is_cli_import {
        match single_instance::acquire_or_activate() {
            single_instance::AcquireResult::Primary(guard) => guard,
            single_instance::AcquireResult::AlreadyRunning => {
                return;
            }
        }
    } else {
        None
    };

    let db_path = default_db_path();
    let db = match Database::open_or_recover(&db_path) {
        Ok((db, moved)) => {
            if let Some(name) = moved {
                logger::log_error(&format!(
                    "Database file was damaged and moved to {name}; a new one was created"
                ));
                let _ = db.save_setting("db_recovered", &name);
            }
            let mut db = db;
            if !is_cli_import {
                let back = backup::restore_if_empty(&mut db, db_path.parent().unwrap_or(std::path::Path::new(".")));
                if back > 0 {
                    logger::log_info(&format!(
                        "Lists, favorites and settings restored from the daily copy ({back} lists)"
                    ));
                }
            }
            db
        }
        Err(e) => {
            // Better a working player that forgets everything than a window that never opens.
            logger::log_error(&format!("Failed to open SQLite database: {e}"));
            Database::open_in_memory().expect("Failed to create in-memory database")
        }
    };

    // Leftovers of a crashed run (only one copy of the app runs, so anything here is stale):
    // the pause buffer on disk and an unfinished guide import.
    if !is_cli_import {
        player::clean_blur_files(true); // blurred pictures of a run that no longer exists (memory folder)
        let freed = housekeeping::clean_dir_files(&housekeeping::timeshift_dir())
            + housekeeping::remove_stale_staging(&db_path);
        if freed > 0 {
            logger::log_info(&format!(
                "Removed {} MB of leftovers of an earlier crash",
                freed / (1024 * 1024)
            ));
        }
        // Old guide entries go and the daily copy is written in the background: both write to the database,
        // and a write must never hold up the window on a slow disk. (The file is not shrunk by a rewrite at
        // start any more: that locked it for minutes on a TV box, and freed space is reused by itself.)
        let bg_path = db_path.clone();
        std::thread::spawn(move || {
            if let Ok(db) = Database::open(&bg_path) {
                db.cleanup_old_epg(startup_epg_cutoff()).ok();
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                db.prune_watch_log(now - crate::home::KEEP_DAYS * 86_400);
                backup::write_if_due(&db, bg_path.parent().unwrap_or(std::path::Path::new(".")));
            }
        });
    }

    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // The import tool has no window to keep responsive: clean up right here.
    if is_cli_import {
        let _ = db.cleanup_old_epg(startup_epg_cutoff());
    }

    if is_cli_import {
        let m3u_loc = &args[2];
        let mut db = db;
        let reader = app::open_location_reader(m3u_loc, app::MAX_M3U_BYTES).expect("Failed to open M3U");
        let sid = db
            .upsert_source(&app::default_catalog_name(m3u_loc), m3u_loc, "", now_ts)
            .expect("Failed to upsert source");
        let (ch_count, epg_url) = db.import_m3u_atomic(sid, reader).expect("Failed to import M3U");
        println!("Imported channels: {ch_count}");
        if let Some(epg) = epg_url {
            println!("Importing EPG from: {}", logger::redact_url(&epg));
            let epg_reader = app::open_location_reader(&epg, app::MAX_XMLTV_BYTES).expect("Failed to open EPG");
            let epg_count = db.import_xmltv_atomic(sid, epg_reader).expect("Failed to import XMLTV");
            println!("Imported EPG programmes: {epg_count}");
        }
        return;
    }

    let mut win_w = 1280.0f32;
    let mut win_h = 760.0f32;
    // Without an explicit --size the window opens maximized (not full screen).
    let mut size_given = false;
    let mut init_view: Option<&'static str> = None;
    // --ui-scale <1.0..2.0>: the viewer's size multiplier for this run only (for screenshots; not saved).
    let mut ui_scale_arg: Option<f32> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--size" && i + 1 < args.len() {
            if let Some((w_str, h_str)) = args[i + 1].split_once('x')
                && let (Ok(w), Ok(h)) = (w_str.parse::<f32>(), h_str.parse::<f32>())
            {
                win_w = w.max(640.0);
                win_h = h.max(480.0);
                size_given = true;
            }
            i += 2;
        } else if args[i] == "--ui-scale" && i + 1 < args.len() {
            ui_scale_arg = args[i + 1]
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(1.0, 2.0));
            i += 2;
        } else if args[i] == "--view" && i + 1 < args.len() {
            init_view = match args[i + 1].as_str() {
                "epg" => Some("epg"),
                "settings" => Some("settings"),
                "settings-all" => Some("settings-all"),
                "home" => Some("home"),
                "phone" => Some("phone"),
                // Developer views: open a screen in a state that is hard to reach by hand.
                "phone-done" => Some("phone-done"),
                "phone-error" => Some("phone-error"),
                "phone-loading" => Some("phone-loading"),
                "home-loading" => Some("home-loading"),
                "settings-groups" => Some("settings-groups"),
                "settings-form" => Some("settings-form"),
                "settings-form-long" => Some("settings-form-long"),
                "settings-report" => Some("settings-report"),
                "player" => Some("player"),
                "player-pause" => Some("player-pause"),
                "player-full" => Some("player-full"),
                "player-drawer" => Some("player-drawer"),
                "player-zap" => Some("player-zap"),
                // IPTIVI_SEARCH=<text> [IPTIVI_SEARCH_SCOPE=group]: the channel list with a query typed.
                "search" => Some("search"),
                // IPTIVI_RESERVE_STATE=fill|run|offer chooses what the reserve screen shows.
                "player-reserve" => Some("player-reserve"),
                _ => None,
            };
            i += 2;
        } else {
            i += 1;
        }
    }

    let db = Arc::new(Mutex::new(db));
    let guard_holder = Arc::new(Mutex::new(single_guard));

    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, Size::new(px(win_w), px(win_h)), cx);
        let db_clone = Arc::clone(&db);
        let guard_clone = Arc::clone(&guard_holder);
        // Closing the window must end the program (it used to stay alive in the terminal until Ctrl+C).
        cx.on_window_closed(|cx, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
                // Safety net: if some cleanup hangs, the process still ends within seconds.
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    std::process::exit(0);
                });
            }
        })
        .detach();
        cx.open_window(
            WindowOptions {
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some("TV".into()),
                    ..Default::default()
                }),
                // The window class: desktops match the window to the launcher (and its icon) by it.
                app_id: Some("iptivi".into()),
                window_bounds: Some(if size_given {
                    WindowBounds::Windowed(bounds)
                } else {
                    WindowBounds::Maximized(bounds)
                }),
                ..Default::default()
            },
            move |window, cx| {
                let guard = guard_clone.lock().ok().and_then(|mut g| g.take());
                let app = cx.new(|cx| IptiviApp::new(window, cx, db_clone, guard, init_view, ui_scale_arg));
                // Stop mpv before the window goes away: its render thread crashed on a dead X window.
                let handle = app.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    handle.update(cx, |app, _| app.stop_player());
                    true
                });
                app
            },
        )
        .expect("Failed to open main window");
        cx.activate(true);
    });
}

/// EPG entries older than 7 days go at startup (a clock before 1970-01-08 removes nothing).
fn startup_epg_cutoff() -> i64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if now > 7 * 86_400 { now - 7 * 86_400 } else { i64::MIN }
}
