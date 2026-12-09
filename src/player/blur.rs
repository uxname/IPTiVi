//! PROTOTYPE: while a stream is being switched (new channel, jump in the archive) the old picture
//! melts into a blur and clears when the new picture arrives, so the wait does not look like a freeze.
//! The picture is mpv's own window, so the blur is an mpv overlay (`overlay-add`).
//!
//! To react within one frame the blurred picture is made BEFORE it is needed: while the controls are up
//! (the person is about to switch) a snapshot of the whole mpv window is blurred in the background and kept
//! as ready-made raw files; switching then only needs one `overlay-add`. Without a fresh snapshot a fixed,
//! generated "frosted glass" picture in the colours of the app takes its place.
//! Timings go to the log ("zap-blur: ...").

use super::*;
use image::imageops::FilterType;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Instant;

static BLUR_GEN: AtomicU64 = AtomicU64::new(0);
static SETS: AtomicU64 = AtomicU64::new(0);
/// Set when the player is closing: a picture that is still being made then deletes its own files.
static CLOSING: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static READY: Mutex<Option<Arc<Ready>>> = Mutex::new(None);
static FALLBACK: Mutex<Option<Arc<Ready>>> = Mutex::new(None);
const OVERLAY_ID: &str = "7";
/// Strength of each step: three to melt in (about 35 ms), two to clear.
const LEVELS: [f32; 3] = [0.45, 0.8, 1.0];
const FADE_IN: usize = 3;
/// Clearing walks the same strengths back (so only three files per picture are made).
const FADE_OUT: [usize; 2] = [1, 0];
const STEP: Duration = Duration::from_millis(17);
/// A snapshot older than this is not used (the picture has moved on too much).
const FRESH: Duration = Duration::from_secs(4);
/// How often a new snapshot is made while the controls are up.
const REFRESH: Duration = Duration::from_millis(1800);

/// Ready-made blur: the raw BGRA files of every strength, deleted when no longer used.
struct Ready {
    paths: Vec<PathBuf>,
    size: (u32, u32),
    taken: Instant,
}

impl Drop for Ready {
    fn drop(&mut self) {
        for p in &self.paths {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// "Меньше движения" in the settings turns the blur and the wheel off (the words stay).
static ENABLED: AtomicBool = AtomicBool::new(true);

/// How long a silent stream is waited for. After that the blur and the wheel go; the control bar says "НЕТ СВЯЗИ"
/// and offers "Другой канал" (mpv draws no overlays at all while it has no stream, so words of ours could not show).
const WAIT_LIMIT: Duration = Duration::from_secs(8);

fn disabled() -> bool {
    scratch_dir().is_none()
        || CLOSING.load(Ordering::SeqCst)
        || !ENABLED.load(Ordering::SeqCst)
        || std::env::var("IPTIVI_BLUR").is_ok_and(|v| v == "0")
}

impl MpvEngine {
    pub fn set_blur_enabled(&self, on: bool) {
        ENABLED.store(on, Ordering::SeqCst);
    }

    /// Call right before the stream is replaced. The first step is drawn before this returns.
    pub fn blur_over_old_picture(&self) {
        if disabled() {
            return;
        }
        let t0 = Instant::now();
        let Some(geo) = self.osd_geometry() else {
            return;
        };
        let size = (geo[0], geo[1]);
        let pick = |slot: &Mutex<Option<Arc<Ready>>>, fresh: bool| {
            slot.lock()
                .ok()
                .and_then(|g| g.clone())
                .filter(|r| r.size == size && (!fresh || r.taken.elapsed() < FRESH))
        };
        let only_fixed = std::env::var("IPTIVI_BLUR").is_ok_and(|v| v == "fixed");
        let (ready, kind) = match pick(&READY, true).filter(|_| !only_fixed) {
            Some(r) => (r, "snapshot"),
            None => match pick(&FALLBACK, false) {
                Some(r) => (r, "fixed"),
                None => return,
            },
        };
        let turn = BLUR_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        show(&self.mpv, &ready, 0);
        let first = t0.elapsed();
        let mpv = Arc::clone(&self.mpv);
        thread::spawn(move || finish(mpv, &ready, turn, geo, kind, first));
    }

    /// Call often while the controls are up: keeps a fresh blurred snapshot ready (at most one at a time).
    pub fn refresh_blur_snapshot(&self) {
        if disabled() || switching() {
            return;
        }
        let Some(geo) = self.osd_geometry() else {
            return;
        };
        let have_fallback = FALLBACK
            .lock()
            .ok()
            .is_some_and(|g| g.as_ref().is_some_and(|r| r.size == (geo[0], geo[1])));
        let recent = READY.lock().ok().is_some_and(|g| {
            g.as_ref()
                .is_some_and(|r| r.size == (geo[0], geo[1]) && r.taken.elapsed() < REFRESH)
        });
        if !fits_in_memory_folder(
            crate::housekeeping::free_bytes(&scratch_dir().unwrap_or_default()),
            geo[0],
            geo[1],
        ) {
            return;
        }
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| clean_blur_files(true));
        if recent && have_fallback || BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        spawn_refresh(Arc::clone(&self.mpv), geo, have_fallback);
    }
}

/// True while a switch is being covered (a snapshot then would show the blur itself).
fn switching() -> bool {
    SWITCHING.load(Ordering::SeqCst)
}
static SWITCHING: AtomicBool = AtomicBool::new(false);

fn spawn_refresh(mpv: Arc<Mpv>, geo: [u32; 6], have_fallback: bool) {
    thread::spawn(move || {
        let size = (geo[0], geo[1]);
        if !have_fallback
            && let Some(r) = make_ready(&fallback_rgba(size.0, size.1), size)
            && let Ok(mut g) = FALLBACK.lock()
        {
            *g = Some(Arc::new(r));
        }
        if let Some(r) = snapshot(&mpv, size)
            && let Ok(mut g) = READY.lock()
        {
            *g = Some(Arc::new(r));
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

fn snapshot(mpv: &Mpv, size: (u32, u32)) -> Option<Ready> {
    let shot = scratch("shot.jpg");
    mpv.command("screenshot-to-file", &[shot.to_string_lossy().as_ref(), "window"])
        .ok()?;
    let img = image::open(&shot).ok()?;
    let _ = std::fs::remove_file(&shot);
    make_ready(&frosted(&img, size.0, size.1), size)
}

/// Writes every strength of `rgba` as premultiplied BGRA (what `overlay-add` wants).
fn make_ready(rgba: &image::RgbaImage, size: (u32, u32)) -> Option<Ready> {
    let set = SETS.fetch_add(1, Ordering::SeqCst);
    let mut ready = Ready {
        paths: Vec::new(),
        size,
        taken: Instant::now(),
    };
    for (i, a) in LEVELS.iter().enumerate() {
        let path = scratch(&format!("{set}-{i}.bgra"));
        let mut raw = Vec::with_capacity(rgba.as_raw().len());
        for px in rgba.as_raw().as_chunks::<4>().0 {
            let f = |c: u8| (f32::from(c) * 0.8 * a) as u8;
            raw.extend_from_slice(&[f(px[2]), f(px[1]), f(px[0]), (255.0 * a) as u8]);
        }
        ready.paths.push(path.clone()); // dropped (and deleted) with `ready` even if a write fails
        std::fs::write(&path, raw).ok()?;
    }
    // Closing while this was being made: `ready` is dropped here and takes its files with it.
    (!CLOSING.load(Ordering::SeqCst)).then_some(ready)
}

fn show(mpv: &Mpv, ready: &Ready, level: usize) {
    let (w, h) = ready.size;
    let stride = (w * 4).to_string();
    let _ = mpv.command(
        "overlay-add",
        &[
            OVERLAY_ID,
            "0",
            "0",
            ready.paths[level].to_string_lossy().as_ref(),
            "0",
            "bgra",
            &w.to_string(),
            &h.to_string(),
            &stride,
        ],
    );
}

/// How bright each tick is, counted from the head of the spinner backwards (the look of Apple's 12-tick wheel).
const TICKS: [f32; 12] = [1.0, 0.86, 0.73, 0.61, 0.5, 0.41, 0.34, 0.28, 0.24, 0.2, 0.18, 0.16];
/// The wheel appears only when the wait is longer than this (a short wait needs no spinner).
const SPINNER_AFTER: Duration = Duration::from_millis(350);
const SPINNER_STEP_MS: u128 = 83;

/// What the wheel looks like after `waited`: nothing for the first moments, then it melts in and turns.
fn spinner_phase(waited: Duration) -> Option<(usize, f32)> {
    let after = waited.checked_sub(SPINNER_AFTER)?;
    let ms = after.as_millis();
    Some(((ms / SPINNER_STEP_MS) as usize % 12, (ms as f32 / 150.0).min(1.0)))
}

/// After a long silence the picture says so in words, instead of a wheel that turns for ever.
/// Apple-style activity wheel in the middle of the picture: 12 rounded ticks, the bright head steps round.
/// `fade` 0..1 fades the whole wheel in. It is a small bitmap (an mpv overlay above the blur: mpv draws
/// bitmaps over its ASS text, so a text-drawn wheel would stay hidden under the blur).
fn show_spinner(mpv: &Mpv, geo: [u32; 6], step: usize, fade: f32) {
    let [w, h, ml, mr, mt, mb] = geo;
    let (cx, cy) = ((ml + w - mr) as f32 / 2.0, (mt + h - mb) as f32 / 2.0);
    let (pw, ph) = ((w - ml - mr) as f32, (h - mt - mb) as f32);
    let r = (pw.min(ph) * 0.06).clamp(20.0, 56.0);
    let size = (r * 2.0).ceil() as u32 + 6;
    let half = size as f32 / 2.0;
    let (r_in, hw) = (r * 0.5, r * 0.09 + 0.5);
    // Each tick is a segment with round ends; coverage comes from the distance to it (smooth edges).
    let ticks: Vec<([f32; 2], [f32; 2], f32)> = (0..12usize)
        .map(|i| {
            let ang = (i as f32) * std::f32::consts::TAU / 12.0;
            let (s, c) = (ang.sin(), -ang.cos());
            let a = TICKS[(step + 12 - i) % 12] * fade * 0.95;
            ([s * (r_in + hw), c * (r_in + hw)], [s * (r - hw), c * (r - hw)], a)
        })
        .collect();
    let mut raw = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
            let mut alpha = 0.0f32;
            for (p, q, a) in &ticks {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let t = (((px - p[0]) * dx + (py - p[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                let dist = ((px - p[0] - t * dx).powi(2) + (py - p[1] - t * dy).powi(2)).sqrt();
                alpha = alpha.max((hw + 0.5 - dist).clamp(0.0, 1.0) * a);
            }
            let v = (255.0 * alpha) as u8; // white, premultiplied
            let i = ((y * size + x) * 4) as usize;
            raw[i..i + 4].copy_from_slice(&[v, v, v, v]);
        }
    }
    let path = scratch("spin.bgra");
    if std::fs::write(&path, raw).is_err() {
        return;
    }
    let (x, y) = ((cx - half) as i32, (cy - half) as i32);
    let stride = (size * 4).to_string();
    let _ = mpv.command(
        "overlay-add",
        &[
            "8",
            x.to_string().as_str(),
            y.to_string().as_str(),
            path.to_string_lossy().as_ref(),
            "0",
            "bgra",
            size.to_string().as_str(),
            size.to_string().as_str(),
            stride.as_str(),
        ],
    );
}

fn hide_spinner(mpv: &Mpv) {
    let _ = mpv.command("overlay-remove", &["8"]);
    let _ = std::fs::remove_file(scratch("spin.bgra"));
}

fn finish(mpv: Arc<Mpv>, ready: &Ready, turn: u64, geo: [u32; 6], kind: &str, first: Duration) {
    SWITCHING.store(true, Ordering::SeqCst);
    let before: f64 = mpv.get_property("time-pos").unwrap_or(0.0);
    for level in 1..FADE_IN {
        thread::sleep(STEP);
        if BLUR_GEN.load(Ordering::SeqCst) != turn {
            return;
        }
        show(&mpv, ready, level);
    }
    // Wait for the new picture: playing again and the position has moved. Give up after 8 s.
    let wait_from = Instant::now();
    let began = Instant::now() - STEP * 2; // the blur is already two steps old
    thread::sleep(Duration::from_millis(250));
    let mut first_frame = None;
    while wait_from.elapsed() < WAIT_LIMIT && BLUR_GEN.load(Ordering::SeqCst) == turn {
        let idle: bool = mpv.get_property("core-idle").unwrap_or(true);
        let cache: bool = mpv.get_property("paused-for-cache").unwrap_or(false);
        let pos: f64 = mpv.get_property("time-pos").unwrap_or(before);
        if !idle && !cache && (pos - before).abs() > 0.05 {
            first_frame = Some(wait_from.elapsed() + Duration::from_millis(250));
            break;
        }
        if let Some((step, fade)) = spinner_phase(began.elapsed()) {
            show_spinner(&mpv, geo, step, fade);
        }
        thread::sleep(Duration::from_millis(30));
    }
    hide_spinner(&mpv);
    if BLUR_GEN.load(Ordering::SeqCst) != turn {
        return; // a newer switch owns the overlay now
    }
    for level in FADE_OUT {
        show(&mpv, ready, level);
        thread::sleep(STEP);
    }
    let _ = mpv.command("overlay-remove", &[OVERLAY_ID]);
    SWITCHING.store(false, Ordering::SeqCst);
    crate::logger::log_info(&format!(
        "zap-blur: {kind}, first step drawn {} ms after the call, new picture after {:?} ms",
        first.as_millis(),
        first_frame.map(|d| d.as_millis())
    ));
    // The new picture is the next one to blur: take its snapshot soon.
    thread::sleep(Duration::from_millis(1500));
    if BLUR_GEN.load(Ordering::SeqCst) == turn && !BUSY.swap(true, Ordering::SeqCst) {
        let have_fallback = FALLBACK.lock().ok().is_some_and(|g| g.is_some());
        spawn_refresh(mpv, geo, have_fallback);
    }
}

/// A soft "frosted glass" look: average down to about a sixth, a true Gaussian blur on the small picture
/// (cheap there), richer colour (the way Apple's material lifts saturation), then a smooth bicubic climb back up
/// in two steps and a whisper of noise so dark gradients do not show steps.
fn frosted(img: &image::DynamicImage, ow: u32, oh: u32) -> image::RgbaImage {
    let (sw, sh) = ((ow / 6).max(16), (oh / 6).max(16));
    let small = img.resize_exact(sw, sh, FilterType::Lanczos3);
    let mut small = image::imageops::blur(&small.to_rgba8(), 4.0);
    for px in small.pixels_mut() {
        let (r, g, b) = (f32::from(px[0]), f32::from(px[1]), f32::from(px[2]));
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        let lift = |c: f32| (luma + (c - luma) * 1.35).clamp(0.0, 255.0) as u8;
        *px = image::Rgba([lift(r), lift(g), lift(b), 255]);
    }
    let mid = image::imageops::resize(&small, sw * 3, sh * 3, FilterType::CatmullRom);
    let mut out = image::imageops::resize(&mid, ow, oh, FilterType::CatmullRom);
    dither(&mut out);
    out
}

/// The fixed picture for when no snapshot is fresh: a deep blue base with soft glows in the app's colours.
fn fallback_rgba(ow: u32, oh: u32) -> image::RgbaImage {
    let (sw, sh) = ((ow / 6).max(16), (oh / 6).max(16));
    // (x, y, radius as a share of the width, colour, strength)
    let glows: [(f32, f32, f32, [f32; 3], f32); 3] = [
        (0.25, 0.30, 0.45, [40.0, 100.0, 210.0], 0.55),
        (0.78, 0.68, 0.50, [115.0, 70.0, 190.0], 0.45),
        (0.62, 0.18, 0.35, [30.0, 150.0, 175.0], 0.35),
    ];
    let mut small = image::RgbaImage::new(sw, sh);
    for (x, y, px) in small.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 / sw as f32, y as f32 / sh as f32);
        let base = [14.0 - 6.0 * fy, 22.0 - 10.0 * fy, 40.0 - 16.0 * fy];
        let mut c = base;
        for (gx, gy, r, col, k) in glows {
            let d = (((fx - gx) * 16.0 / 9.0).powi(2) + (fy - gy).powi(2)).sqrt() / r;
            let w = (-d * d * 2.2).exp() * k;
            for i in 0..3 {
                c[i] += (col[i] - c[i]) * w;
            }
        }
        *px = image::Rgba([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
    }
    let mid = image::imageops::resize(&small, sw * 3, sh * 3, FilterType::CatmullRom);
    let mut out = image::imageops::resize(&mid, ow, oh, FilterType::CatmullRom);
    dither(&mut out);
    out
}

/// A whisper of noise so dark gradients do not show steps.
fn dither(img: &mut image::RgbaImage) {
    let mut seed = 0x9E37_79B9u32;
    for px in img.pixels_mut() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = ((seed >> 29) as i16) - 3; // -3..=4
        for c in &mut px.0[..3] {
            *c = (i16::from(*c) + noise / 2).clamp(0, 255) as u8;
        }
    }
}

/// The process number in a scratch file name ("iptivi-zap-<pid>-…").
fn pid_in_name(name: &str) -> Option<u32> {
    name.strip_prefix("iptivi-zap-")?.split('-').next()?.parse().ok()
}

/// Memory-backed folder for the blur files. There is no other choice: with no such folder the blur is off, so it
/// never writes to the disk (a disk would keep what was on the screen, and slowly fill).
fn scratch_dir() -> Option<PathBuf> {
    let d = PathBuf::from("/dev/shm");
    d.is_dir().then_some(d)
}

/// A picture (three files of w x h x 4 bytes) must leave plenty of the memory folder free: at least 4 pictures'
/// worth (the picture in use, the next one being made, the fixed one, and room for the rest of the system).
fn fits_in_memory_folder(free: Option<u64>, w: u32, h: u32) -> bool {
    let set = u64::from(w) * u64::from(h) * 4 * LEVELS.len() as u64;
    free.is_some_and(|f| f >= set * 4)
}

/// Removes the blur files: of this process at exit, and (at start) of processes that no longer exist
/// (a crash or a kill leaves them; they hold blurred pictures of what was on screen).
pub fn clean_blur_files(only_dead: bool) {
    let me = std::process::id();
    if !only_dead {
        CLOSING.store(true, Ordering::SeqCst);
    }
    let Some(dir) = scratch_dir().and_then(|d| std::fs::read_dir(d).ok()) else {
        return;
    };
    for entry in dir.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = pid_in_name(&name) else {
            continue;
        };
        let gone = !std::path::Path::new(&format!("/proc/{pid}")).exists();
        if (only_dead && gone) || (!only_dead && pid == me) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    scratch_dir()
        .unwrap_or_default()
        .join(format!("iptivi-zap-{}-{name}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_waits_then_melts_in_and_turns() {
        assert_eq!(spinner_phase(Duration::from_millis(349)), None);
        assert_eq!(spinner_phase(SPINNER_AFTER), Some((0, 0.0)));
        let (step, fade) = spinner_phase(SPINNER_AFTER + Duration::from_millis(100)).unwrap();
        assert_eq!(step, 1);
        assert!(fade > 0.5 && fade < 1.0);
        // fully visible after 150 ms, and the head comes round after 12 steps
        assert_eq!(
            spinner_phase(SPINNER_AFTER + Duration::from_millis(400)).unwrap().1,
            1.0
        );
        let one_turn = SPINNER_AFTER + Duration::from_millis((SPINNER_STEP_MS * 12) as u64);
        assert_eq!(spinner_phase(one_turn).unwrap().0, 0);
    }

    #[test]
    fn scratch_files_are_matched_to_their_process() {
        assert_eq!(pid_in_name("iptivi-zap-4242-3-1.bgra"), Some(4242));
        assert_eq!(pid_in_name("iptivi-zap-777-shot.jpg"), Some(777));
        assert_eq!(pid_in_name("other-file"), None);
        assert_eq!(pid_in_name("iptivi-zap-x-1"), None);
    }

    #[test]
    fn a_picture_that_does_not_fit_the_memory_folder_is_not_made() {
        // 4K: three files of 33 MB, and four pictures' worth must be free
        assert!(!fits_in_memory_folder(Some(200 << 20), 3840, 2160));
        assert!(fits_in_memory_folder(Some(2 << 30), 3840, 2160));
        assert!(fits_in_memory_folder(Some(500 << 20), 1280, 720));
        assert!(!fits_in_memory_folder(None, 1280, 720));
    }

    #[test]
    fn the_files_go_with_the_picture() {
        let dir = std::env::temp_dir().join(format!("iptivi-blur-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = (0..3).map(|i| dir.join(format!("{i}.bgra"))).collect();
        for p in &paths {
            std::fs::write(p, [0u8; 16]).unwrap();
        }
        let ready = Ready {
            paths: paths.clone(),
            size: (2, 2),
            taken: Instant::now(),
        };
        assert!(paths.iter().all(|p| p.exists()));
        drop(ready);
        assert!(
            paths.iter().all(|p| !p.exists()),
            "dropping the picture deletes its files"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wheel_has_a_bright_head_and_a_fading_tail() {
        assert!(TICKS.windows(2).all(|w| w[0] > w[1]));
        assert_eq!(TICKS[0], 1.0);
        const { assert!(TICKS[11] >= 0.1) }; // the last tick stays visible
    }

    #[test]
    fn the_steps_melt_in_and_clear_in_order() {
        assert!(LEVELS.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(LEVELS[FADE_IN - 1], 1.0);
        assert!(FADE_OUT.windows(2).all(|w| LEVELS[w[0]] > LEVELS[w[1]]));
        assert!(FADE_OUT.iter().all(|i| *i < LEVELS.len() - 1));
    }

    #[test]
    fn the_fixed_picture_is_dark_and_has_the_asked_size() {
        let img = fallback_rgba(320, 180);
        assert_eq!((img.width(), img.height()), (320, 180));
        let mean = img
            .pixels()
            .map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]))
            .sum::<u32>()
            / (320 * 180 * 3);
        assert!(mean < 90, "a calm dark picture, mean {mean}");
    }
}
