use libmpv2::Mpv;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::shape::{self, SK, SO};
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, WindowClass,
};
use x11rb::rust_connection::RustConnection;

/// Manages an X11 child subwindow inside the GPUI parent window so libmpv can
/// render hardware-decoded video (VA-API/VDPAU) zero-copy via `wid` without
/// transparent-window flicker or CPU frame copying.
/// x, y, width, height, clipped flag, bottom clip (last applied bounds of the video window).
type SurfaceBounds = (i32, i32, u32, u32, bool, u32, u32);

pub struct X11VideoSurface {
    conn: RustConnection,
    child_win: u32,
    cursor_hidden: Mutex<bool>,
    last_bounds: Mutex<Option<SurfaceBounds>>,
}

impl X11VideoSurface {
    /// Creates an unmapped or mapped X11 child window under `parent_win`.
    pub fn new(parent_win: u32, x: i16, y: i16, width: u16, height: u16) -> Result<Self, String> {
        let (conn, screen_num) = RustConnection::connect(None).map_err(|e| format!("X11 connect failed: {e}"))?;
        let screen = &conn.setup().roots[screen_num];
        let child_win = conn.generate_id().map_err(|e| format!("X11 generate_id failed: {e}"))?;

        let aux = CreateWindowAux::new()
            .background_pixel(screen.black_pixel)
            .border_pixel(screen.black_pixel)
            .colormap(screen.default_colormap)
            .event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY);

        conn.create_window(
            screen.root_depth,
            child_win,
            parent_win,
            x,
            y,
            width.max(1),
            height.max(1),
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &aux,
        )
        .map_err(|e| format!("X11 create_window failed: {e}"))?;

        // Make the video child window click-through using an empty X11 Input Shape
        // so double-clicks and mouse events pass straight through to GPUI.
        let _ = conn.change_window_attributes(
            child_win,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
        );
        let _ = shape::rectangles(
            &conn,
            SO::SET,
            SK::INPUT,
            x11rb::protocol::xproto::ClipOrdering::UNSORTED,
            child_win,
            0,
            0,
            &[],
        );

        conn.map_window(child_win)
            .map_err(|e| format!("X11 map_window failed: {e}"))?;
        conn.flush().map_err(|e| format!("X11 flush failed: {e}"))?;
        // Roundtrip sync so the X11 server guarantees `child_win` exists before libmpv opens it.
        let _ = conn.get_input_focus().map(|c| c.reply());

        Ok(Self {
            conn,
            child_win,
            cursor_hidden: Mutex::new(false),
            last_bounds: Mutex::new(None),
        })
    }

    /// Hides or shows the mouse pointer (X11 XFixes, only for this program; gone when it exits).
    pub fn set_cursor_hidden(&self, hide: bool) {
        use x11rb::protocol::xfixes::{self, ConnectionExt as _};
        let Ok(mut state) = self.cursor_hidden.lock() else {
            return;
        };
        if *state == hide {
            return;
        }
        let _ = xfixes::query_version(&self.conn, 4, 0).map(|c| c.reply());
        let _ = if hide {
            self.conn.xfixes_hide_cursor(self.child_win)
        } else {
            self.conn.xfixes_show_cursor(self.child_win)
        };
        let _ = self.conn.flush();
        *state = hide;
    }

    pub fn window_id(&self) -> i64 {
        self.child_win as i64
    }

    /// `clip` = (bottom, left): cut that many pixels off the bottom / left of the visible picture, so the
    /// interface underneath (the control bar, the channel drawer in full screen) shows through the video window.
    pub fn set_bounds(&self, x: i32, y: i32, width: u32, height: u32, visible: bool, clip: (u32, u32)) {
        let (clip_bottom, clip_left) = clip;
        let next = (x, y, width, height, visible, clip_bottom, clip_left);
        if let Ok(mut guard) = self.last_bounds.lock() {
            if *guard == Some(next) {
                return;
            }
            *guard = Some(next);
        }
        if visible && width > 0 && height > 0 {
            let _ = self.conn.map_window(self.child_win);
            let aux = ConfigureWindowAux::new().x(x).y(y).width(width).height(height);
            let _ = self.conn.configure_window(self.child_win, &aux);
            let keep = height.saturating_sub(clip_bottom);
            let shown_w = width.saturating_sub(clip_left);
            if (clip_bottom > 0 || clip_left > 0) && keep > 0 && shown_w > 0 {
                let rect = x11rb::protocol::xproto::Rectangle {
                    x: clip_left.min(i16::MAX as u32) as i16,
                    y: 0,
                    width: shown_w.min(u16::MAX as u32) as u16,
                    height: keep.min(u16::MAX as u32) as u16,
                };
                let _ = shape::rectangles(
                    &self.conn,
                    SO::SET,
                    SK::BOUNDING,
                    x11rb::protocol::xproto::ClipOrdering::UNSORTED,
                    self.child_win,
                    0,
                    0,
                    &[rect],
                );
            } else {
                // No pixmap = the whole window is visible again.
                let _ = shape::mask(&self.conn, SO::SET, SK::BOUNDING, self.child_win, 0, 0, x11rb::NONE);
            }
        } else {
            let _ = self.conn.unmap_window(self.child_win);
        }
        let _ = self.conn.flush();
    }
}

/// The blurred pictures on disk go away with the player.
impl Drop for MpvEngine {
    fn drop(&mut self) {
        blur::clean_blur_files(false);
    }
}

impl Drop for X11VideoSurface {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.child_win);
        let _ = self.conn.flush();
    }
}

/// How much RAM the live buffer may use, chosen from the machine's total memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BufferTier {
    Small,
    Medium,
    Large,
}

impl BufferTier {
    fn detect() -> Self {
        let kib = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find(|l| l.starts_with("MemTotal:"))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            })
            .unwrap_or(0);
        match kib / 1024 {
            0 => Self::Medium, // unknown: the safe middle
            1..=2559 => Self::Small,
            2560..=6143 => Self::Medium,
            _ => Self::Large,
        }
    }

    /// (forward, backward) demuxer limits. Larger machines keep more: it rides out
    /// short internet drops and allows rewinding live TV further.
    fn demuxer_sizes(self) -> (&'static str, &'static str) {
        match self {
            Self::Small => ("8MiB", "2MiB"),
            Self::Medium => ("16MiB", "8MiB"),
            Self::Large => ("48MiB", "24MiB"),
        }
    }
}

/// Sleeps `secs` in 1-second steps; returns false as soon as a newer channel/engine took over.
fn sleep_while_current(secs: u64, current: &AtomicU64, generation: u64) -> bool {
    for _ in 0..secs {
        thread::sleep(Duration::from_secs(1));
        if current.load(Ordering::SeqCst) != generation {
            return false;
        }
    }
    current.load(Ordering::SeqCst) == generation
}

/// One line of the captions over the picture. `color` is ASS BGR hex ("F8FAFC" ...).
#[derive(Debug, Clone, PartialEq)]
pub struct CaptionLine {
    pub text: String,
    pub size: u32,
    pub color: &'static str,
    pub bold: bool,
}

/// How the player buffers the stream. `Reserve` keeps `secs` seconds on disk behind the live edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Normal,
    Reserve { secs: u64 },
}

/// mpv's own values of the options the reserve profile changes, taken before it touches them.
#[derive(Debug, Clone, Copy, Default)]
struct Baseline {
    cache_secs: Option<f64>,
    readahead_secs: Option<f64>,
    pause_wait: Option<f64>,
}

/// Puts one buffer profile into effect. Every option is tried alone: an older libmpv (the AppImage carries
/// 0.35) may lack one, and that must never break playing.
fn apply_profile(mpv: &Mpv, profile: Profile, normal: (&str, &str), base: Baseline, cap_bytes: u64) {
    let set = |name: &str, value: &str| {
        let _ = mpv.set_property(name, value);
    };
    let num = |name: &str, v: Option<f64>| {
        if let Some(v) = v {
            let _ = mpv.set_property(name, v);
        }
    };
    match profile {
        Profile::Normal => {
            set("cache-on-disk", "no");
            set("demuxer-max-bytes", normal.0);
            set("demuxer-max-back-bytes", normal.1);
            num("cache-secs", base.cache_secs);
            num("demuxer-readahead-secs", base.readahead_secs);
            num("cache-pause-wait", base.pause_wait);
            set("cache-pause-initial", "no");
            set("prefetch-playlist", "no");
        }
        Profile::Reserve { secs } => {
            // Time bounds the reserve (cache-secs); the bytes only keep the files inside the disk allowance.
            set("cache-on-disk", "yes");
            set("demuxer-max-bytes", &(cap_bytes * 2 / 3).to_string());
            set("demuxer-max-back-bytes", &(cap_bytes / 3).to_string());
            set("cache-secs", &secs.to_string());
            set("demuxer-readahead-secs", &secs.to_string());
            set("cache-pause", "yes");
            // First start and every refill after a dry reserve wait for the whole reserve / the shorter wait.
            set("cache-pause-initial", "yes");
            set("cache-pause-wait", &secs.to_string());
            // The next stream (queued after an outage) is opened ahead, so the switch has no gap.
            set("prefetch-playlist", "yes");
        }
    }
}

/// What the disk allows for the pause buffer and the reserve (see `housekeeping::pause_cap_mb`), in bytes.
pub fn disk_cap_bytes(timeshift_max_mb: u32) -> u64 {
    let free = crate::housekeeping::free_bytes(&crate::housekeeping::timeshift_dir());
    u64::from(crate::housekeeping::pause_cap_mb(timeshift_max_mb, free)) * 1024 * 1024
}

/// Snapshot of playback state exposed to the UI.
#[derive(Debug, Clone, Default)]
pub struct PlaybackState {
    pub buffering: bool,
    pub reconnecting: bool,
}

/// Keeps ffmpeg's own console output silent. libmpv routes ffmpeg messages through its own filter
/// (`msg-level=all=error`), but when ANY libmpv instance is destroyed it puts ffmpeg's default stderr
/// printer back, even if another instance is still alive (found: after a mode switch, or when a
/// reconnect thread still holds the old engine). That printer shows every segment address of the stream,
/// signature included, so a log pasted into a bug report would give the provider key away.
/// `av_log_set_level(AV_LOG_QUIET)` survives instance destruction. Found by name at run time:
/// no link-time dependence on libavutil, and nothing happens if the symbol is absent.
fn silence_ffmpeg_console() {
    const AV_LOG_QUIET: libc::c_int = -8;
    // SAFETY: the symbol, when present, is libavutil's `void av_log_set_level(int)`.
    unsafe {
        let f = libc::dlsym(libc::RTLD_DEFAULT, c"av_log_set_level".as_ptr());
        if !f.is_null() {
            let set: extern "C" fn(libc::c_int) = std::mem::transmute(f);
            set(AV_LOG_QUIET);
        }
    }
}

/// Thin, thread-safe wrapper around `libmpv2::Mpv` implementing:
/// - `LC_NUMERIC="C"` initialization contract
/// - Hardware decoding (`hwdec=auto-safe`)
/// - 150ms channel-switch debounce
/// - Exponential-backoff reconnect on stream drop
/// - Pause-activated timeshift ring buffer (avoids continuous disk wear)
/// - Native `mpv` ASS `osd-overlay` for flicker-free mini-OSD over video
pub struct MpvEngine {
    mpv: Arc<Mpv>,
    switch_generation: Arc<AtomicU64>,
    reconnect_enabled: Arc<AtomicBool>,
    is_reconnecting: Arc<AtomicBool>,
    timeshift_max_mb: u32,
    /// Normal (forward, back) buffer sizes, restored after a pause.
    normal_buffers: (&'static str, &'static str),
    /// Size limit of the pause buffer in bytes (0 = not paused).
    pause_cap_bytes: Arc<AtomicU64>,
    /// Buffering for live channels: the saved choice, put back after pauses and channel changes.
    profile: Arc<std::sync::Mutex<Profile>>,
    baseline: Baseline,
    copy_fallback: decode::CopyFallback,
}

impl MpvEngine {
    /// Initializes `libmpv`. Sets `LC_NUMERIC="C"` first as required by `mpv/client.h`.
    pub fn new(wid: Option<i64>, hwdec: &str, timeshift_max_mb: u32) -> Result<Self, String> {
        // Safety: required by libmpv contract before mpv_create/mpv_initialize.
        unsafe {
            let c_locale = c"C";
            libc::setlocale(libc::LC_NUMERIC, c_locale.as_ptr());
        }

        // "auto-copy" tries NVIDIA CUDA first and fails on many streams (errors and broken first
        // frames on every channel switch, measured). VAAPI first works on Intel/AMD and most boards;
        // the rest of the list is the old behaviour. Plain `vaapi` goes before `vaapi-copy` (see decode.rs).
        // Only known values reach libmpv (the setting lives in a file anyone with the account can edit).
        let hwdec = if matches!(hwdec, "auto-copy" | "no" | "auto-safe" | "auto") {
            hwdec
        } else {
            "auto-copy"
        };
        decode::log_video_window(wid.is_some());
        let low_mem = hwdec == "no";
        let hwdec_opt = if hwdec == "auto-copy" {
            "vaapi,vaapi-copy,nvdec-copy,auto-copy".to_string()
        } else {
            hwdec.to_string()
        };
        let (fwd, back) = if low_mem {
            ("4MiB", "2MiB")
        } else {
            BufferTier::detect().demuxer_sizes()
        };
        let mpv = Mpv::with_initializer(|init| {
            init.set_option("hwdec", hwdec_opt.as_str())?;
            if low_mem {
                init.set_option("vo", "x11")?;
            } else {
                // OpenGL works on almost every X11 machine and needs far less RAM than Vulkan
                // (measured: ~220 MB less); `x11` is the fallback when GL cannot start.
                init.set_option("vo", "gpu,x11")?;
                init.set_option("gpu-api", "opengl")?;
                // Inside our window the picture must go through X11: mpv's auto choice puts the Wayland
                // context first, which ignores `wid` and opens a separate window (found on KDE Wayland).
                if wid.is_some() {
                    init.set_option("gpu-context", "x11egl")?;
                }
            }
            // The video output must never throw frames away: under XWayland it gets no timing from the screen
            // and wrongly calls frames late (1-4 per second on a Celeron J1800). Late ones are shown late;
            // frames the decoder cannot keep up with are still skipped there.
            init.set_option("framedrop", "decoder")?;
            // Only real errors reach the console (providers send harmless "not rfc8216" warnings).
            decode::set_message_level(&init)?;
            init.set_option("osc", "no")?;
            init.set_option("osd-level", 0i64)?;
            // Newer options may be missing in an older libmpv (the AppImage carries Debian 12's 0.35,
            // where input-cursor-passthrough does not exist): skip them, never refuse to start.
            // The video window is click-through by its own X11 input shape anyway.
            // ytdl would start a user-installed yt-dlp with the (secret-bearing) URL of every channel that
            // fails to open; IPTV streams never need it.
            for (name, value) in [
                ("ytdl", "no"),
                ("input-vo-keyboard", "no"),
                ("input-cursor", "no"),
                ("input-cursor-passthrough", "yes"),
            ] {
                if init.set_option(name, value).is_err() {
                    crate::logger::log_warn(&format!("libmpv has no option {name}, skipped"));
                }
            }
            init.set_option("input-default-bindings", "no")?;
            init.set_option("keep-open", "yes")?;
            init.set_option("cache", "yes")?;
            // Live buffer lives in RAM and is sized by the machine; disk cache stays off until Pause.
            init.set_option("cache-on-disk", "no")?;
            // The pause buffer lives in our own folder (cleaned at start-up), not in mpv's default place.
            let _ = std::fs::create_dir_all(crate::housekeeping::timeshift_dir());
            // Called "demuxer-cache-dir" in new libmpv and "cache-dir" in 0.35 (Debian 12); without
            // either, mpv uses its own temporary place and the pause buffer still works.
            let dir = crate::housekeeping::timeshift_dir();
            let dir = dir.to_string_lossy();
            if init.set_option("demuxer-cache-dir", dir.as_ref()).is_err()
                && init.set_option("cache-dir", dir.as_ref()).is_err()
            {
                crate::logger::log_warn("libmpv has no cache directory option, default used");
            }
            init.set_option("demuxer-max-bytes", fwd)?;
            init.set_option("demuxer-max-back-bytes", back)?;
            init.set_option("network-timeout", 10.0)?;
            // Measurements without a screen or sound card (tests, packaging checks).
            if std::env::var_os("IPTIVI_HEADLESS").is_some() {
                init.set_option("vo", "null")?;
                init.set_option("ao", "null")?;
            }
            if let Some(w) = wid {
                init.set_option("wid", w)?;
            }
            decode::set_extra_options(&init);
            Ok(())
        })
        .map_err(|e| format!("Failed to initialize libmpv: {e}"))?;
        decode::limit_hwdec_for_old_mpv(&mpv, &hwdec_opt);
        let baseline = Baseline {
            cache_secs: mpv.get_property("cache-secs").ok(),
            readahead_secs: mpv.get_property("demuxer-readahead-secs").ok(),
            pause_wait: mpv.get_property("cache-pause-wait").ok(),
        };
        silence_ffmpeg_console();

        Ok(Self {
            mpv: decode::share_and_watch(mpv),
            switch_generation: Arc::new(AtomicU64::new(0)),
            reconnect_enabled: Arc::new(AtomicBool::new(true)),
            is_reconnecting: Arc::new(AtomicBool::new(false)),
            timeshift_max_mb,
            normal_buffers: (fwd, back),
            pause_cap_bytes: Arc::new(AtomicU64::new(0)),
            profile: Arc::new(std::sync::Mutex::new(Profile::Normal)),
            baseline,
            copy_fallback: decode::CopyFallback::new(hwdec != "no"),
        })
    }

    /// Switches channel with a 150ms debounce so rapid Up/Down zapping cancels
    /// intermediate stream connections instead of stalling on weak CPUs.
    pub fn play_debounced(&self, url: String) {
        self.blur_over_old_picture();
        let generation = self.switch_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current_gen = Arc::clone(&self.switch_generation);
        let mpv = Arc::clone(&self.mpv);
        let reconnect_enabled = Arc::clone(&self.reconnect_enabled);
        let reconnecting_flag = Arc::clone(&self.is_reconnecting);
        let normal = self.normal_buffers;
        let profile = Arc::clone(&self.profile);
        let baseline = self.baseline;
        let timeshift_mb = self.timeshift_max_mb;
        let copy_fallback = self.copy_fallback.clone();
        reconnecting_flag.store(false, Ordering::SeqCst);

        thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            if current_gen.load(Ordering::SeqCst) != generation {
                return;
            }
            // A fresh live channel starts with the saved buffering: small and in memory, or the reserve on disk.
            let wanted = profile.lock().map_or(Profile::Normal, |p| *p);
            apply_profile(&mpv, wanted, normal, baseline, disk_cap_bytes(timeshift_mb));
            let _ = mpv.set_property("pause", false);
            let mut load_failed = mpv.command("loadfile", &[url.as_str(), "replace"]).is_err();
            if load_failed {
                crate::logger::log_error(&format!("mpv loadfile error for {}", crate::logger::redact_url(&url)));
            }

            // Reconnect monitor with exponential backoff (1s -> 2s -> 4s -> 8s -> 16s).
            // A stream counts as lost when it ended (EOF) or never opened (mpv went idle).
            let mut backoff_secs = 1u64;
            let mut logged_playing = false;
            // The reserve plays on after the provider's list stopped answering, but nothing more arrives:
            // the next stream is queued at once and takes over without a gap when the stored part ends.
            let mut queued_next = false;
            // A reserve that has run dry with the stream gone but nothing taking over: count polls without
            // progress (some libmpv versions then show a frozen picture and report neither eof nor idle).
            let mut last_pos = -1.0f64;
            let mut still_polls = 0u32;
            let mut frozen_polls = 0u32;
            loop {
                if !sleep_while_current(2, &current_gen, generation) {
                    return;
                }
                if !reconnect_enabled.load(Ordering::SeqCst) {
                    continue;
                }
                let eof: bool = mpv.get_property("eof-reached").unwrap_or(false);
                let core_idle: bool = mpv.get_property("core-idle").unwrap_or(false);
                let idle_active: bool = mpv.get_property("idle-active").unwrap_or(false);
                let paused: bool = mpv.get_property("pause").unwrap_or(false);
                let pos: f64 = mpv.get_property("time-pos").unwrap_or(0.0);
                let in_reserve = matches!(profile.lock().map(|p| *p), Ok(Profile::Reserve { .. }));
                let demuxer_done = in_reserve
                    && mpv
                        .get_property::<String>("demuxer-cache-state")
                        .ok()
                        .is_some_and(|j| parse_demuxer_eof(&j));
                let dry: f64 = mpv.get_property("demuxer-cache-duration").unwrap_or(0.0);
                if demuxer_done && dry < 0.5 && (pos - last_pos).abs() < 0.2 {
                    still_polls += 1;
                } else {
                    still_polls = 0;
                }
                // A picture that stands still for 28 s without a pause is opened again (a provider that stops
                // sending without closing the connection). The reserve has its own rule above.
                if !paused && !in_reserve && (pos - last_pos).abs() < 0.05 {
                    frozen_polls += 1;
                } else {
                    frozen_polls = 0;
                }
                last_pos = pos;
                let frozen = frozen_polls >= 14;
                if frozen {
                    frozen_polls = 0;
                    crate::logger::log_warn("Picture stood still for 28 s, opening the stream again");
                }
                let lost = load_failed || idle_active || (eof && core_idle) || still_polls >= 3 || frozen;
                if !demuxer_done {
                    queued_next = false;
                } else if !lost && !paused && !queued_next {
                    queued_next = true;
                    crate::logger::log_warn(&format!(
                        "Stream ended while the reserve plays, next one queued ({})",
                        crate::logger::redact_url(&url)
                    ));
                    let _ = mpv.command("loadfile", &[url.as_str(), "append"]);
                }
                if lost && !paused {
                    reconnecting_flag.store(true, Ordering::SeqCst);
                    crate::logger::log_warn(&format!(
                        "Stream lost ({}), retry in {backoff_secs}s",
                        crate::logger::redact_url(&url)
                    ));
                    if !sleep_while_current(backoff_secs, &current_gen, generation) {
                        return;
                    }
                    load_failed = mpv.command("loadfile", &[url.as_str(), "replace"]).is_err();
                    backoff_secs = (backoff_secs * 2).min(16);
                } else if !lost {
                    reconnecting_flag.store(false, Ordering::SeqCst);
                    backoff_secs = 1;
                    if !logged_playing && !core_idle {
                        logged_playing = true;
                        let vo: String = mpv.get_property("current-vo").unwrap_or_default();
                        let hw: String = mpv.get_property("hwdec-current").unwrap_or_default();
                        let w: i64 = mpv.get_property("video-params/w").unwrap_or(0);
                        let h: i64 = mpv.get_property("video-params/h").unwrap_or(0);
                        crate::logger::log_info(&format!("Playing: vo={vo} hwdec={hw} {w}x{h}"));
                        copy_fallback.try_now(&mpv, &hw);
                    }
                }
            }
        });
    }

    /// Plays a catch-up / archive URL immediately (no live reconnect loop).
    /// Normal live buffers (a pause makes them large; switching away must give the memory back).
    fn restore_buffers(&self) {
        // An archive stream is a short sliding window: the plain small buffer, whatever the live choice is.
        apply_profile(&self.mpv, Profile::Normal, self.normal_buffers, self.baseline, 0);
    }

    fn live_profile(&self) -> Profile {
        self.profile.lock().map_or(Profile::Normal, |p| *p)
    }

    /// Chooses the buffering of live channels. Takes effect at once for what plays now (turning it on
    /// needs a new start of the stream to fill the reserve: the caller tunes the channel again).
    pub fn set_profile(&self, profile: Profile) {
        if let Ok(mut p) = self.profile.lock() {
            *p = profile;
        }
        apply_profile(
            &self.mpv,
            profile,
            self.normal_buffers,
            self.baseline,
            disk_cap_bytes(self.timeshift_max_mb),
        );
    }

    /// The first start is over: from now on a dry reserve is refilled for a shorter time only.
    pub fn reserve_started(&self) {
        if let Profile::Reserve { secs } = self.live_profile() {
            let _ = self
                .mpv
                .set_property("cache-pause-wait", crate::reserve::rebuffer_wait(secs) as f64);
        }
    }

    /// "Start now": continue with what has been stored so far.
    pub fn reserve_start_now(&self) {
        let _ = self.mpv.set_property("cache-pause-wait", 2.0);
    }

    /// Which of the options the reserve needs this libmpv does not know (empty = all there).
    pub fn missing_reserve_options(&self) -> Vec<&'static str> {
        [
            "cache-secs",
            "demuxer-readahead-secs",
            "cache-pause",
            "cache-pause-initial",
            "cache-pause-wait",
        ]
        .into_iter()
        .filter(|n| self.mpv.get_property::<String>(n).is_err())
        .collect()
    }

    /// Seconds stored ahead of the picture (the reserve), 0 when unknown.
    pub fn reserve_secs(&self) -> f64 {
        self.mpv
            .get_property::<f64>("demuxer-cache-duration")
            .unwrap_or(0.0)
            .max(0.0)
    }

    pub fn play_archive(&self, url: &str) {
        self.blur_over_old_picture();
        self.restore_buffers();
        self.switch_generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.mpv.set_property("cache-on-disk", "no");
        let _ = self.mpv.set_property("pause", false);
        let _ = self.mpv.command("loadfile", &[url, "replace"]);
    }

    /// Toggles pause; activates bounded timeshift buffering only when paused
    /// so normal live viewing causes zero disk wear.
    pub fn toggle_pause_timeshift(&self) -> bool {
        let paused: bool = self.mpv.get_property("pause").unwrap_or(false);
        let next_paused = !paused;
        let in_reserve = matches!(self.live_profile(), Profile::Reserve { .. });
        if next_paused && in_reserve {
            // The reserve is already on disk and as deep as the viewer chose: the pause just uses it.
        } else if next_paused {
            // While paused keep reading the live stream into the disk buffer, far beyond the
            // small live buffer, so a pause of several minutes can be continued without a gap.
            // As much as the free disk space allows (see `pause_cap_mb`), so that a pause of
            // an hour or two can be continued from the same moment.
            let cap_mb = crate::housekeeping::pause_cap_mb(
                self.timeshift_max_mb,
                crate::housekeeping::free_bytes(&crate::housekeeping::timeshift_dir()),
            );
            self.pause_cap_bytes
                .store(u64::from(cap_mb) * 1024 * 1024, Ordering::SeqCst);
            let _ = self.mpv.set_property("cache-on-disk", "yes");
            let _ = self
                .mpv
                .set_property("demuxer-max-bytes", format!("{cap_mb}MiB").as_str());
            let _ = self
                .mpv
                .set_property("demuxer-max-back-bytes", format!("{}MiB", cap_mb / 2).as_str());
        } else {
            self.pause_cap_bytes.store(0, Ordering::SeqCst);
            // Measured: with the disk cache left on, every packet watched after the pause is appended
            // to the file too (it only grows, ~2 GB an hour at 5 Mbit/s). Off: what the pause stored
            // is still played, the file stops growing; it is closed at the next channel change or stop.
            // (With the reserve chosen, the reserve buffering stays.)
            apply_profile(
                &self.mpv,
                self.live_profile(),
                self.normal_buffers,
                self.baseline,
                disk_cap_bytes(self.timeshift_max_mb),
            );
        }
        let _ = self.mpv.set_property("pause", next_paused);
        next_paused
    }

    /// While paused: how long the pause can still last (None when not paused).
    pub fn pause_left(&self) -> Option<crate::housekeeping::PauseLeft> {
        let cap = self.pause_cap_bytes.load(Ordering::SeqCst);
        if cap == 0 {
            return None;
        }
        let json: String = self.mpv.get_property("demuxer-cache-state").ok()?;
        let used = parse_forward_bytes(&json)?;
        let secs: f64 = self.mpv.get_property("demuxer-cache-duration").unwrap_or(0.0);
        Some(crate::housekeeping::pause_left(cap, used, secs))
    }

    pub fn seek_relative(&self, seconds: i64) {
        let s = seconds.to_string();
        let _ = self.mpv.command("seek", &[s.as_str(), "relative"]);
    }

    /// Returns `(time_pos_secs, duration_secs, cache_duration_secs)` from `libmpv`.
    pub fn playback_progress(&self) -> (f64, f64, f64) {
        let pos: f64 = self.mpv.get_property("time-pos").unwrap_or(0.0);
        let dur: f64 = self.mpv.get_property("duration").unwrap_or(0.0);
        let cache_dur: f64 = self.mpv.get_property("demuxer-cache-duration").unwrap_or(0.0);
        (pos.max(0.0), dur.max(0.0), cache_dur.max(0.0))
    }

    /// Versions and the chosen output, for the problem report (no addresses, no titles).
    pub fn diag(&self) -> Vec<(String, String)> {
        let get = |n: &str| self.mpv.get_property::<String>(n).unwrap_or_else(|_| "—".to_string());
        vec![
            ("libmpv".to_string(), get("mpv-version")),
            ("ffmpeg".to_string(), get("ffmpeg-version")),
            ("Вывод видео".to_string(), get("current-vo")),
            ("Декодер".to_string(), get("hwdec-current")),
        ]
    }

    /// Frames thrown away because the computer did not keep up (since the channel was opened).
    pub fn dropped_frames(&self) -> i64 {
        let n = |k: &str| self.mpv.get_property::<i64>(k).unwrap_or(0);
        n("frame-drop-count") + n("decoder-frame-drop-count")
    }

    pub fn set_volume(&self, vol: i64) {
        let clamped = vol.clamp(0, 150);
        let _ = self.mpv.set_property("volume", clamped);
    }

    pub fn toggle_mute(&self) -> bool {
        let muted: bool = self.mpv.get_property("mute").unwrap_or(false);
        let next = !muted;
        let _ = self.mpv.set_property("mute", next);
        next
    }

    /// Stops the picture and the sound (switching catalogs) and ends the reconnect loop.
    pub fn stop(&self) {
        self.is_reconnecting.store(false, Ordering::SeqCst);
        self.shutdown();
    }

    /// Stop and wait (up to ~0.6 s) until mpv has let go of the stream and the picture: closing the
    /// window right after a plain `stop` used to destroy the X window under a video output still alive.
    pub fn stop_and_wait(&self) {
        self.stop();
        for _ in 0..30 {
            if self.is_idle() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        // "Idle" only says the stream is closed. The video output (vo=x11 draws into the window
        // with MIT-SHM) may still be alive: wait, a little longer, until it is gone too.
        for _ in 0..30 {
            let vo: String = self.mpv.get_property("current-vo").unwrap_or_default();
            if vo.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// True when mpv has nothing loaded (a stream failed to open or was lost).
    pub fn is_idle(&self) -> bool {
        self.mpv.get_property("idle-active").unwrap_or(false)
    }

    /// The part of the stream the player can seek in right now: (start, end) in stream seconds.
    /// This is what limits "back"/"forward" without an archive (mpv gives it as JSON text).
    pub fn seekable_range(&self) -> Option<(f64, f64)> {
        let json: String = self.mpv.get_property("demuxer-cache-state").ok()?;
        let pos: f64 = self.mpv.get_property("time-pos").unwrap_or(0.0);
        parse_seekable(&json, pos)
    }

    pub fn timeshift_max_mb(&self) -> u32 {
        self.timeshift_max_mb
    }

    /// Stops playback and tells the background threads to let go of libmpv, so dropping the
    /// engine really frees its memory (used when the decode mode is switched).
    pub fn shutdown(&self) {
        self.switch_generation.fetch_add(1, Ordering::SeqCst);
        let _ = self.mpv.command("stop", &[]);
    }

    /// Captions over the picture (like Apple TV titles): a soft dark gradient at the bottom and
    /// up to three lines of text on it. The canvas is the video window in logical pixels, so one
    /// unit is one interface pixel and nothing is stretched. `bottom` keeps the text above the
    /// control bar when the bar is drawn over the picture (full screen).
    /// What mpv itself says about its window: size and the black bars around the picture, in real
    /// pixels (w, h, left, right, top, bottom). None until the first frame is shown.
    pub fn osd_geometry(&self) -> Option<[u32; 6]> {
        let get = |n: &str| {
            self.mpv
                .get_property::<i64>(&format!("osd-dimensions/{n}"))
                .unwrap_or(0)
                .max(0) as u32
        };
        let g = [get("w"), get("h"), get("ml"), get("mr"), get("mt"), get("mb")];
        (g[0] > 0 && g[1] > 0 && g[2] + g[3] < g[0] && g[4] + g[5] < g[1]).then_some(g)
    }

    /// `w`,`h`: the video window as the interface sees it (used only before mpv reports its own
    /// size). `scale` turns interface pixels into real ones. Everything is drawn in mpv's own
    /// coordinates, so the panel sits exactly on the lower edge of the picture at any window size.
    #[allow(clippy::too_many_arguments)] // one call site; a parameter struct would only move the list
    pub fn show_captions(
        &self,
        geo: Option<[u32; 6]>,
        w: u32,
        h: u32,
        bottom: u32,
        scale: f32,
        k: f32,
        lines: &[CaptionLine],
    ) {
        let [cw, ch, ml, mr, mt, mb] = geo.unwrap_or([w, h, 0, 0, 0, 0]);
        let ke = if geo.is_some() { k * scale } else { k };
        let (w, h) = (cw.max(1), ch.max(1));
        let hf = h as f32;
        // Full screen: the control bar covers the lower edge, the text stays above it.
        let bottom = if geo.is_some() {
            (bottom as f32 * scale).round() as u32
        } else {
            bottom
        }
        .max(mb);
        let pic_w = (w - ml - mr).max(1) as f32;
        let pic_h = (hf - mt as f32 - bottom as f32).max(hf * 0.3);
        let line_h: f32 = lines.iter().map(|l| l.size as f32 * scale * 1.25).sum();
        // A plain dark panel under the text, the full width of the picture: one event, drawn once.
        let pad = 18.0 * ke;
        let panel_h = (line_h + 2.0 * pad).min(pic_h);
        let top = hf - bottom as f32 - panel_h;
        // The panel runs down to the bottom of the canvas: in full screen the control bar hides its lower
        // part, and no strip of bare picture may show between the panel and the bar.
        let panel_h_full = hf - top;
        let ass = format!(
            "{{\\an7\\pos({ml},{top:.0})\\bord0\\shad0\\1c&H000000&\\1a&H26&\\p1}}m 0 0 l {pw:.0} 0 l {pw:.0} {panel_h_full:.0} l 0 {panel_h_full:.0}{{\\p0}}",
            pw = pic_w,
        );
        let size = |id: &str, data: &str| {
            let _ = self.mpv.command(
                "osd-overlay",
                &[id, "ass-events", data, w.to_string().as_str(), h.to_string().as_str()],
            );
        };
        size("3", &ass);
        // Text lines, bottom-left; each line is cut so that it does not run off the canvas.
        let left = ml as f32 + 32.0 * ke;
        let mut text = String::new();
        for (i, l) in lines.iter().enumerate() {
            let size = (l.size as f32 * scale).round().max(8.0);
            let max_chars = (((pic_w - 64.0 * ke) / (size * 0.47)) as usize).max(8);
            let mut t: String = l.text.chars().take(max_chars).collect();
            if l.text.chars().count() > max_chars {
                t.pop();
                t.push('…');
            }
            if i > 0 {
                text.push_str("\\N");
            }
            text.push_str(&format!(
                "{{\\fs{}\\b{}\\c&H{}&}}{}",
                size as u32,
                u8::from(l.bold),
                l.color,
                escape_ass(&t)
            ));
        }
        let y = hf - bottom as f32 - 22.0 * ke;
        size(
            "4",
            &format!(
                "{{\\an1\\pos({left:.0},{y:.0})\\q2\\bord3\\3c&H000000&\\3a&H60&\\shad1\\4c&H000000&\\4a&H70&}}{text}"
            ),
        );
    }

    pub fn hide_captions(&self) {
        let _ = self.mpv.command("osd-overlay", &["3", "none", ""]);
        let _ = self.mpv.command("osd-overlay", &["4", "none", ""]);
    }

    /// Big clock in the middle of the picture (shown for a few seconds after a rewind).
    pub fn show_big_time(&self, clock: &str, sub: &str) {
        let ass = format!(
            "{{\\an5\\pos(640,330)\\fs150\\b1\\c&HFFFFFF&\\3c&H000000&\\bord6\\shad2}}{}\\N\
             {{\\fs46\\b0\\bord3}}{}",
            escape_ass(clock),
            escape_ass(sub),
        );
        let _ = self
            .mpv
            .command("osd-overlay", &["2", "ass-events", ass.as_str(), "1280", "720"]);
    }

    /// Middle of the picture while the first reserve fills: "Копим запас", the time and a bar (overlay 5).
    pub fn show_reserve_fill(&self, have: u64, goal: u64) {
        let frac = (have as f64 / goal.max(1) as f64).clamp(0.0, 1.0);
        let (bar_w, bar_h) = (520.0, 10.0);
        let (x0, y0) = (640.0 - bar_w / 2.0, 430.0);
        let text = format!(
            "{{\\an5\\pos(640,300)\\fs46\\b1\\c&HFFFFFF&\\3c&H000000&\\bord3\\shad1}}Запас копится\\N\
             {{\\fs84}}{} из {}",
            crate::reserve::clock(have),
            crate::reserve::clock(goal),
        );
        let track = format!(
            "\n{{\\an7\\pos({x0},{y0})\\bord0\\shad0\\1c&H5A4A3A&\\1a&H30&\\p1}}m 0 0 l {bar_w} 0 l {bar_w} {bar_h} l 0 {bar_h}{{\\p0}}\n\
             {{\\an7\\pos({x0},{y0})\\bord0\\shad0\\1c&HFBBF24&\\p1}}m 0 0 l {fw:.0} 0 l {fw:.0} {bar_h} l 0 {bar_h}{{\\p0}}",
            fw = bar_w * frac,
        );
        let ass = format!(
            "{{\\an7\\pos(0,0)\\bord0\\shad0\\1c&H000000&\\1a&H66&\\p1}}m 0 0 l 1280 0 l 1280 720 l 0 720{{\\p0}}\n{text}{track}"
        );
        let _ = self
            .mpv
            .command("osd-overlay", &["5", "ass-events", ass.as_str(), "1280", "720"]);
    }

    pub fn hide_reserve_fill(&self) {
        let _ = self.mpv.command("osd-overlay", &["5", "none", ""]);
    }

    pub fn hide_big_time(&self) {
        let _ = self.mpv.command("osd-overlay", &["2", "none", ""]);
    }

    pub fn snapshot(&self) -> PlaybackState {
        PlaybackState {
            buffering: self.mpv.get_property("paused-for-cache").unwrap_or(false),
            reconnecting: self.is_reconnecting.load(Ordering::SeqCst),
        }
    }
}

fn escape_ass(s: &str) -> String {
    // A backslash followed by N or h would still be read as a line break / hard space after
    // doubling, so a zero-width space is put after each backslash instead. Control characters go,
    // and an absurdly long title is cut.
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .map(|c| if c == '\n' { ' ' } else { c })
        .take(300)
        .collect();
    cleaned
        .replace('\\', "\\\u{200B}")
        .replace('{', "\\{")
        .replace('}', "\\}")
}

/// The demuxer has read the stream to its end (mpv's `demuxer-cache-state`, field `eof`).
fn parse_demuxer_eof(json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v.get("eof").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

/// Bytes read ahead of the playing position (`fw-bytes`), from mpv's `demuxer-cache-state`.
fn parse_forward_bytes(json: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("fw-bytes")?.as_u64()
}

/// The seekable range that contains `pos` (else the first one), from mpv's `demuxer-cache-state`.
fn parse_seekable(json: &str, pos: f64) -> Option<(f64, f64)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let ranges: Vec<(f64, f64)> = v
        .get("seekable-ranges")?
        .as_array()?
        .iter()
        .filter_map(|r| Some((r.get("start")?.as_f64()?, r.get("end")?.as_f64()?)))
        .collect();
    ranges
        .iter()
        .copied()
        .find(|(s, e)| *s <= pos + 0.5 && pos <= *e + 0.5)
        .or_else(|| ranges.first().copied())
}

#[cfg(test)]
mod tests {
    use super::parse_seekable;

    #[test]
    fn reads_the_range_around_the_position() {
        let j = r#"{"cache-end":109.9,"seekable-ranges":[{"start":0.02,"end":109.97}]}"#;
        assert_eq!(parse_seekable(j, 59.5), Some((0.02, 109.97)));
        let two = r#"{"seekable-ranges":[{"start":0,"end":10},{"start":50,"end":90}]}"#;
        assert_eq!(parse_seekable(two, 60.0), Some((50.0, 90.0)));
        assert_eq!(parse_seekable(two, 30.0), Some((0.0, 10.0))); // none contains it: the first
        assert_eq!(parse_seekable(r#"{"seekable-ranges":[]}"#, 1.0), None);
        assert_eq!(parse_seekable("not json", 1.0), None);
    }

    #[test]
    fn forward_bytes_are_read_from_cache_state() {
        assert_eq!(
            super::parse_forward_bytes(r#"{"fw-bytes":1234,"total-bytes":5}"#),
            Some(1234)
        );
        assert_eq!(super::parse_forward_bytes("{}"), None);
    }

    #[test]
    fn ass_escape_leaves_no_tag_or_break_sequences() {
        let out = super::escape_ass("A{\\an8}B\\Nc\\h d\r\n\u{7}");
        assert!(!out.contains("\\N") && !out.contains("\\h"), "{out}");
        assert!(!out.contains('{') || out.contains("\\{"));
        assert!(!out.contains('\r') && !out.contains('\u{7}'));
        assert!(super::escape_ass(&"x".repeat(1000)).chars().count() <= 300);
    }
}

mod blur;
mod decode;
pub use blur::clean_blur_files;
pub use decode::{low_memory, slow_picture_hint};
#[cfg(test)]
mod measure;
#[cfg(test)]
mod measure_reserve;
