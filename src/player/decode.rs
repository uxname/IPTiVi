//! Decoder rules: which libmpv versions take a list of decoders, the one fallback to the copying decoder,
//! and what to tell someone whose picture stutters.

use super::{BufferTier, MpvEngine};
use libmpv2::Mpv;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// `hwdec` takes a comma-separated list since mpv 0.36; an unreadable version counts as new.
pub(super) fn hwdec_list_supported(version: &str) -> bool {
    let mut parts = version.trim_start_matches("mpv ").split(['.', '-']);
    let major: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(1);
    let minor: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(99);
    major > 0 || minor >= 36
}

/// Formats a video card of a weak computer usually cannot speed up (it depends on the card, so only these are named).
fn heavy_format_name(codec: &str) -> Option<&'static str> {
    match codec {
        "hevc" => Some("HEVC (H.265)"),
        "av1" => Some("AV1"),
        "vp9" => Some("VP9"),
        _ => None,
    }
}

/// One sentence for the settings screen when many frames were thrown away.
/// `codec` is mpv's `video-format`, `decoder` is `hwdec-current` ("no" or empty = the processor decodes).
pub fn slow_picture_hint(codec: &str, decoder: &str, low_memory: bool) -> String {
    let by_processor = decoder.is_empty() || decoder == "no";
    if !by_processor {
        return "Этот канал слишком тяжёлый для компьютера, даже когда ему помогает видеокарта. \
                Выберите у канала версию в меньшем качестве."
            .to_string();
    }
    if let Some(name) = heavy_format_name(codec) {
        return format!(
            "Этот канал идёт в формате {name}: видеокарта компьютера его не ускоряет, и процессор не справляется. \
             Выберите у канала версию в меньшем качестве."
        );
    }
    let mut s = "Видеокарта сейчас не помогает с видео, и процессор не справляется. \
                 Выберите у канала версию в меньшем качестве."
        .to_string();
    if low_memory {
        s.push_str(" Ещё может помочь «Полегче для старого компьютера»: оно экономит память.");
    }
    s
}

/// mpv before 0.36 (the AppImage carries 0.35) takes only one decoder in `hwdec`: a list is rejected with
/// "Unsupported hwdec" and the processor does all the work (measured on an Intel Celeron J1800).
pub(super) fn limit_hwdec_for_old_mpv(mpv: &Mpv, hwdec_opt: &str) {
    if hwdec_opt.contains(',') {
        let version: String = mpv.get_property("mpv-version").unwrap_or_default();
        if !hwdec_list_supported(&version) {
            let _ = mpv.set_property("hwdec", "vaapi");
        }
    }
}

/// Plain `vaapi` keeps the picture in video memory and goes before `vaapi-copy`: on a Celeron J1800 a 4K channel
/// lost 316 of 500 frames with the copy and none without. It needs the video output to share pictures with the
/// decoder; where that fails the copying variant still works. Tried once, and only for formats every card knows.
#[derive(Clone)]
pub(super) struct CopyFallback {
    wanted: bool,
    tried: Arc<AtomicBool>,
}

impl CopyFallback {
    /// `wanted`: hardware decoding was asked for (not the weak-computer mode).
    pub(super) fn new(wanted: bool) -> Self {
        Self {
            wanted,
            tried: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn try_now(&self, mpv: &Mpv, hw_now: &str) {
        let codec: String = mpv.get_property("video-format").unwrap_or_default();
        let common = matches!(codec.as_str(), "h264" | "mpeg2video");
        if self.wanted && (hw_now.is_empty() || hw_now == "no") && common && !self.tried.swap(true, Ordering::SeqCst) {
            crate::logger::log_info("Decoding without copy did not start: trying vaapi-copy");
            let _ = mpv.set_property("hwdec", "vaapi-copy");
        }
    }
}

/// Only real errors reach the console. Diagnostics: `IPTIVI_MPV_LOG=<file>` writes decoder and video output
/// messages there. The file can hold stream addresses (mpv prints "Playing: <address>"): keep it private.
pub(super) fn set_message_level(init: &libmpv2::MpvInitializer) -> Result<(), libmpv2::Error> {
    match std::env::var_os("IPTIVI_MPV_LOG") {
        Some(path) => {
            init.set_option("msg-level", "all=error,vd=v,vo=v,cplayer=v")?;
            let _ = init.set_option("log-file", path.to_string_lossy().as_ref());
            Ok(())
        }
        None => init.set_option("msg-level", "all=error"),
    }
}

/// One line in the program log: is the picture inside our window (X11) or does libmpv open its own?
pub(super) fn log_video_window(embedded: bool) {
    let place = if embedded {
        "inside ours (X11)"
    } else {
        "none, libmpv opens its own"
    };
    crate::logger::log_info(&format!("Video window: {place}"));
}

/// Diagnostics: `IPTIVI_MPV_OPTS="name=value;name=value"` sets extra libmpv options, to try a setting without a new build.
pub(super) fn set_extra_options(init: &libmpv2::MpvInitializer) {
    let Ok(list) = std::env::var("IPTIVI_MPV_OPTS") else {
        return;
    };
    for pair in list.split(';').filter_map(|p| p.split_once('=')) {
        let _ = init.set_option(pair.0.trim(), pair.1.trim());
    }
}

/// Diagnostics: with `IPTIVI_MPV_STATS=1` the program log gets one line every 2 s with mpv's frame counters
/// (thrown away, late, delayed, picture-to-sound shift), to find out why a picture stutters.
pub(super) fn share_and_watch(mpv: Mpv) -> Arc<Mpv> {
    let mpv = Arc::new(mpv);
    if std::env::var_os("IPTIVI_MPV_STATS").is_some() {
        let weak = Arc::downgrade(&mpv);
        std::thread::spawn(move || {
            while let Some(m) = weak.upgrade() {
                let n = |k: &str| m.get_property::<i64>(k).unwrap_or(-1);
                let f = |k: &str| m.get_property::<f64>(k).unwrap_or(f64::NAN);
                let line = format!(
                    "stats: dropped={} dec_dropped={} delayed={} mistimed={} avsync={:+.3} fps={:.1} display_fps={:.1} sync={}",
                    n("frame-drop-count"),
                    n("decoder-frame-drop-count"),
                    n("vo-delayed-frame-count"),
                    n("mistimed-frame-count"),
                    f("avsync"),
                    f("container-fps"),
                    f("display-fps"),
                    m.get_property::<String>("video-sync").unwrap_or_default(),
                );
                drop(m);
                crate::logger::log_info(&line);
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
    }
    mpv
}

/// True on a computer with under 2.5 GB of memory: the weak-computer mode is worth advising there.
pub fn low_memory() -> bool {
    matches!(BufferTier::detect(), BufferTier::Small)
}

impl MpvEngine {
    /// What decodes the picture now: (`video-format`, `hwdec-current`), both as mpv names them.
    pub fn decode_info(&self) -> (String, String) {
        (
            self.mpv.get_property("video-format").unwrap_or_default(),
            self.mpv.get_property("hwdec-current").unwrap_or_default(),
        )
    }

    /// Packaging check: an mpv that cannot read a list of decoders must not be given one.
    pub fn check_hwdec_option(&self) -> Result<(), String> {
        let version: String = self.mpv.get_property("mpv-version").unwrap_or_default();
        let value: String = self.mpv.get_property("hwdec").unwrap_or_default();
        if value.contains(',') && !hwdec_list_supported(&version) {
            return Err(format!("{version} got a list of decoders: {value}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_mpv_takes_one_decoder() {
        assert!(!hwdec_list_supported("mpv 0.35.1"));
        assert!(!hwdec_list_supported("mpv 0.34.0-dev"));
        assert!(hwdec_list_supported("mpv 0.36.0"));
        assert!(hwdec_list_supported("mpv 0.40.0"));
        assert!(hwdec_list_supported("mpv v0.38.0-123-gabc"));
        assert!(hwdec_list_supported(""));
    }

    #[test]
    fn hint_names_the_cause() {
        assert!(slow_picture_hint("hevc", "no", false).contains("HEVC"));
        assert!(slow_picture_hint("h264", "", false).contains("не помогает"));
        assert!(slow_picture_hint("h264", "vaapi", false).contains("даже когда"));
        // «Полегче» is advised only where memory is short: it moves decoding to the processor.
        assert!(!slow_picture_hint("h264", "no", false).contains("Полегче"));
        assert!(slow_picture_hint("h264", "no", true).contains("Полегче"));
        assert!(!slow_picture_hint("hevc", "vaapi", true).contains("Полегче"));
    }
}
