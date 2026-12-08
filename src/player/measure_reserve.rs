//! Measurement of the "reserve" profile on a throttled local HLS live (tools/measure/hls_throttle.py).
//! Not a normal test: it needs the stream server running and takes minutes.
//!
//! IPTIVI_MEASURE=<scratch> IPTIVI_URL=http://127.0.0.1:18090/live.m3u8 IPTIVI_T=180 IPTIVI_DUR=240 \
//!   IPTIVI_PHASE=fill|seek|off|cut IPTIVI_NT=10 IPTIVI_CUT=15 \
//!   cargo test --release measure_reserve -- --ignored --nocapture

use super::*;
use std::io::Write;
use std::net::TcpStream;

fn env_num(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn cut_server(url: &str, secs: u64) {
    let host = url
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("127.0.0.1:18090")
        .to_string();
    if let Ok(mut s) = TcpStream::connect(&host) {
        let _ = write!(s, "GET /_cut?s={secs} HTTP/1.0\r\nHost: {host}\r\n\r\n");
    }
}

fn row(e: &MpvEngine, tag: &str, t0: std::time::Instant) {
    let fw = e
        .mpv
        .get_property::<String>("demuxer-cache-state")
        .ok()
        .and_then(|j| parse_forward_bytes(&j));
    println!(
        "[{:>4}s] {tag}: cache-dur={:.1?} fw={:?}MiB pfc={:?} time-pos={:.1?} idle-active={:?} core-idle={:?} seekable={:?} eof={:?}",
        t0.elapsed().as_secs(),
        e.mpv.get_property::<f64>("demuxer-cache-duration").ok(),
        fw.map(|b| b / 1048576),
        e.mpv.get_property::<bool>("paused-for-cache").ok(),
        e.mpv.get_property::<f64>("time-pos").ok(),
        e.mpv.get_property::<bool>("idle-active").ok(),
        e.mpv.get_property::<bool>("core-idle").ok(),
        e.seekable_range().map(|(a, b)| (a.round(), b.round())),
        e.mpv.get_property::<bool>("eof-reached").ok(),
    );
}

#[test]
#[ignore]
fn measure_reserve() {
    let (Ok(scratch), Ok(url)) = (std::env::var("IPTIVI_MEASURE"), std::env::var("IPTIVI_URL")) else {
        return;
    };
    unsafe {
        std::env::set_var("XDG_CACHE_HOME", &scratch);
        std::env::set_var("IPTIVI_HEADLESS", "1");
    }
    let phase = std::env::var("IPTIVI_PHASE").unwrap_or_else(|_| "fill".into());
    let t = env_num("IPTIVI_T", 180);
    let dur = env_num("IPTIVI_DUR", 240);
    let nt = env_num("IPTIVI_NT", 10);
    let kbit = env_num("BITRATE_KBIT", 2000);
    let bytes = kbit * 1000 / 8 * t * 3 / 2;
    let e = MpvEngine::new(None, "auto-copy", 64).expect("engine");
    println!("mpv version: {:?}", e.mpv.get_property::<String>("mpv-version").ok());
    if phase == "engine" {
        return measure_engine(&e, &url, t, dur);
    }
    // Every option is tried alone: which of them exist in this libmpv is part of the answer.
    let rebuffer_s = (t / 3).clamp(20, 120);
    let wait_s = env_num("IPTIVI_WAIT", t);
    for (k, v) in [
        ("cache-on-disk", "yes".to_string()),
        ("cache-secs", t.to_string()),
        ("demuxer-readahead-secs", t.to_string()),
        ("demuxer-max-bytes", bytes.to_string()),
        ("demuxer-max-back-bytes", bytes.to_string()),
        ("cache-pause", "yes".into()),
        ("cache-pause-initial", "yes".into()),
        ("cache-pause-wait", wait_s.to_string()),
        ("network-timeout", nt.to_string()),
    ] {
        println!(
            "set {k}={v}: {:?}",
            e.mpv.set_property(k, v.as_str()).map_err(|e| e.to_string())
        );
    }
    let t0 = std::time::Instant::now();
    let _ = e.mpv.command("loadfile", &[url.as_str()]);
    let mut started = false;
    let mut seeked = false;
    let mut cut_done = false;
    let mut cut_at: Option<std::time::Instant> = None;
    let mut appended = false;
    let mut tick = 0u64;
    let mut off_done = false;
    while t0.elapsed().as_secs() < dur {
        std::thread::sleep(Duration::from_secs(1));
        tick += 1;
        if tick.is_multiple_of(5) {
            row(&e, &phase, t0);
            if phase == "cutappend" {
                println!(
                    "        playlist-pos={:?}/{:?} path-tail={:?}",
                    e.mpv.get_property::<i64>("playlist-pos").ok(),
                    e.mpv.get_property::<i64>("playlist-count").ok(),
                    e.mpv.get_property::<String>("path").ok().map(|p| p
                        .chars()
                        .rev()
                        .take(12)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect::<String>()),
                );
            }
        }
        let dur_now = e.mpv.get_property::<f64>("demuxer-cache-duration").unwrap_or(0.0);
        let pfc = e.mpv.get_property::<bool>("paused-for-cache").unwrap_or(true);
        if !started && !pfc {
            started = true;
            println!(
                "START after the initial fill; cache-pause-wait -> {rebuffer_s}: {:?}",
                e.mpv
                    .set_property("cache-pause-wait", rebuffer_s.to_string().as_str())
                    .map_err(|e| e.to_string())
            );
        }
        // Seconds already played from the recording (the part that can be rewound).
        let played = match (e.mpv.get_property::<f64>("time-pos"), e.seekable_range()) {
            (Ok(p), Some((a, _))) => p - a,
            _ => 0.0,
        };
        match phase.as_str() {
            "seek" if !seeked && started && played > 50.0 => {
                seeked = true;
                let before = e.mpv.get_property::<f64>("time-pos").ok();
                let r = e.mpv.command("seek", &["-30", "relative"]);
                std::thread::sleep(Duration::from_secs(2));
                println!(
                    "SEEK -30 s: {r:?} time-pos {before:?} -> {:?}",
                    e.mpv.get_property::<f64>("time-pos").ok()
                );
                row(&e, "after seek -30", t0);
                let far = (played - 8.0).max(5.0);
                let r = e.mpv.command("seek", &[format!("-{far:.0}").as_str(), "relative"]);
                std::thread::sleep(Duration::from_secs(3));
                println!(
                    "SEEK -{far:.0} s: {r:?} time-pos -> {:?}",
                    e.mpv.get_property::<f64>("time-pos").ok()
                );
                row(&e, "after far seek", t0);
            }
            "off" if !off_done && started && dur_now > 40.0 => {
                off_done = true;
                println!(
                    "cache-on-disk=no: {:?}",
                    e.mpv.set_property("cache-on-disk", "no").map_err(|e| e.to_string())
                );
                row(&e, "right after cache-on-disk=no", t0);
            }
            "cutappend" if !cut_done && started && played > 20.0 => {
                cut_done = true;
                cut_at = Some(std::time::Instant::now());
                println!("CUT the server for {} s", env_num("IPTIVI_CUT", 15));
                cut_server(&url, env_num("IPTIVI_CUT", 15));
            }
            "cutappend"
                if cut_done
                    && !appended
                    && cut_at.is_some_and(|c| c.elapsed().as_secs() >= env_num("IPTIVI_CUT", 15) + 3) =>
            {
                appended = true;
                println!(
                    "prefetch-playlist=yes: {:?}",
                    e.mpv
                        .set_property("prefetch-playlist", "yes")
                        .map_err(|e| e.to_string())
                );
                println!(
                    "APPEND the same url: {:?}",
                    e.mpv.command("loadfile", &[url.as_str(), "append"])
                );
            }
            "cut" if !cut_done && started && played > 20.0 => {
                cut_done = true;
                let secs = env_num("IPTIVI_CUT", 15);
                println!("CUT the server for {secs} s");
                cut_server(&url, secs);
            }
            _ => {}
        }
    }
    crate::player::measure::listing("end");
    drop(e);
    crate::player::measure::listing("after drop");
}

/// End to end through the engine API: profile, play_debounced, the queued next stream after an outage.
fn measure_engine(e: &MpvEngine, url: &str, t: u64, dur: u64) {
    println!("missing options: {:?}", e.missing_reserve_options());
    e.set_profile(Profile::Reserve { secs: t });
    let t0 = std::time::Instant::now();
    e.play_debounced(url.to_string());
    let mut started = false;
    let mut cut = false;
    let mut tick = 0u64;
    while t0.elapsed().as_secs() < dur {
        std::thread::sleep(Duration::from_secs(1));
        tick += 1;
        let pfc = e.mpv.get_property::<bool>("paused-for-cache").unwrap_or(true);
        if !started && !pfc {
            started = true;
            e.reserve_started();
            println!(
                "[{:>4}s] STARTED, reserve {:.0}s",
                t0.elapsed().as_secs(),
                e.reserve_secs()
            );
        }
        let played = match (e.mpv.get_property::<f64>("time-pos"), e.seekable_range()) {
            (Ok(p), Some((a, _))) => p - a,
            _ => 0.0,
        };
        if started && !cut && played > 20.0 {
            cut = true;
            println!("[{:>4}s] CUT 15 s", t0.elapsed().as_secs());
            cut_server(url, 15);
        }
        if tick.is_multiple_of(5) {
            row(e, "engine", t0);
            println!(
                "        playlist-pos={:?}/{:?} demuxer-eof={}",
                e.mpv.get_property::<i64>("playlist-pos").ok(),
                e.mpv.get_property::<i64>("playlist-count").ok(),
                e.mpv
                    .get_property::<String>("demuxer-cache-state")
                    .map(|j| parse_demuxer_eof(&j))
                    .unwrap_or(false),
            );
        }
    }
    drop(e.mpv.command("stop", &[] as &[&str]));
}
