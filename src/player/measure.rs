//! Measurement of the pause buffer on disk (not a normal test: it needs ffmpeg and a few minutes).
//! `IPTIVI_MEASURE=<scratch dir> cargo test --release measure_pause_buffer -- --ignored --nocapture`
//! `IPTIVI_PHASE=crash` pauses and then waits to be killed with -9; `IPTIVI_MBIT` is the stream rate.

use super::*;
use std::process::{Child, Command, Stdio};

pub(super) fn listing(tag: &str) {
    let dir = crate::housekeeping::timeshift_dir();
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            files.push(format!(
                "{}={}B",
                e.file_name().to_string_lossy(),
                e.metadata().map(|m| m.len()).unwrap_or(0)
            ));
        }
    }
    // A file mpv unlinked but still holds open shows up here.
    let mut held = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc/self/fd") {
        for e in rd.flatten() {
            if let Ok(t) = std::fs::read_link(e.path()) {
                let t = t.to_string_lossy().to_string();
                if t.contains("timeshift") || t.contains("(deleted)") {
                    let sz = std::fs::metadata(e.path()).map(|m| m.len()).unwrap_or(0);
                    held.push(format!("{t}={sz}B"));
                }
            }
        }
    }
    println!("[{tag}] on_disk={files:?} open_by_process={held:?}");
}

fn stream(port: u16, mbit: u32) -> Child {
    // IPTIVI_EXTERNAL: the stream server on port 18081 is started by hand (a container without ffmpeg).
    if std::env::var_os("IPTIVI_EXTERNAL").is_some() {
        return Command::new("true").spawn().expect("true");
    }
    Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-re",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-b:v",
            &format!("{mbit}M"),
            "-minrate",
            &format!("{mbit}M"),
            "-maxrate",
            &format!("{mbit}M"),
            "-bufsize",
            &format!("{mbit}M"),
            "-x264-params",
            "nal-hrd=cbr",
            "-f",
            "mpegts",
            "-listen",
            "1",
            &format!("http://127.0.0.1:{port}/live"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ffmpeg")
}

fn wait(s: u64) {
    std::thread::sleep(Duration::from_secs(s));
}

#[test]
#[ignore]
#[allow(clippy::zombie_processes)] // the test servers are killed at the end; the process exits right after
fn measure_pause_buffer() {
    let Ok(scratch) = std::env::var("IPTIVI_MEASURE") else {
        return;
    };
    unsafe {
        std::env::set_var("XDG_CACHE_HOME", &scratch);
        std::env::set_var("IPTIVI_HEADLESS", "1");
    }
    let phase = std::env::var("IPTIVI_PHASE").unwrap_or_else(|_| "all".into());
    let mbit: u32 = std::env::var("IPTIVI_MBIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20);
    let dir = crate::housekeeping::timeshift_dir();
    let free = crate::housekeeping::free_bytes(&dir);
    println!("timeshift_dir = {}", dir.display());
    println!(
        "free = {:?} MiB, cap = {} MiB (configured 64)",
        free.map(|b| b / 1048576),
        crate::housekeeping::pause_cap_mb(64, free)
    );
    let mut s1 = stream(18081, mbit);
    wait(2);
    let e = MpvEngine::new(None, "auto-copy", 64).expect("engine");
    e.play_debounced("http://127.0.0.1:18081/live".into());
    wait(6);
    println!("playing: time-pos={:?}", e.mpv.get_property::<f64>("time-pos"));
    listing("live, before pause");
    e.toggle_pause_timeshift();
    if phase == "crash" {
        wait(8);
        listing("crash phase: paused 8 s, now kill -9 me");
        println!("READY");
        wait(600);
        return;
    }
    if phase == "resume_off" {
        let show = |e: &MpvEngine, tag: &str| {
            println!(
                "{tag}: time-pos={:?} cache-dur={:?} seekable={:?} paused={:?} cache-on-disk={:?}",
                e.mpv.get_property::<f64>("time-pos"),
                e.mpv.get_property::<f64>("demuxer-cache-duration"),
                e.seekable_range(),
                e.mpv.get_property::<bool>("pause"),
                e.mpv.get_property::<String>("cache-on-disk"),
            );
            listing(tag);
        };
        wait(10);
        show(&e, "paused 10 s");
        e.toggle_pause_timeshift();
        let _ = e.mpv.set_property("cache-on-disk", "no");
        for i in 1..=4 {
            wait(3);
            show(&e, &format!("resumed + cache-on-disk=no, {} s", i * 3));
        }
        let _ = s1.kill();
        return;
    }
    if phase == "resume_on" {
        wait(10);
        e.toggle_pause_timeshift();
        for i in 1..=6 {
            wait(5);
            listing(&format!("resumed, cache-on-disk stays yes, {} s", i * 5));
        }
        let _ = s1.kill();
        return;
    }
    for i in 1..=3 {
        wait(8);
        println!(
            "paused {} s: pause_left={:?} cap={}",
            i * 8,
            e.pause_left(),
            e.pause_cap_bytes.load(Ordering::SeqCst)
        );
        listing(&format!("paused {} s", i * 8));
    }
    e.toggle_pause_timeshift();
    wait(3);
    listing("resumed (3 s later)");
    e.toggle_pause_timeshift();
    wait(8);
    listing("paused again 8 s");
    e.toggle_pause_timeshift();
    wait(2);
    listing("resumed again (2 s later)");
    e.toggle_pause_timeshift();
    wait(6);
    listing("paused 6 s, before channel change");
    let mut s2 = stream(18082, mbit);
    wait(2);
    e.play_debounced("http://127.0.0.1:18082/live".into());
    wait(5);
    listing("5 s after channel change");
    e.toggle_pause_timeshift();
    wait(6);
    listing("paused 6 s on 2nd channel");
    // A fresh live stream for every scenario (the test server serves one client only).
    let mut s3 = stream(18083, mbit);
    wait(2);
    e.play_archive("http://127.0.0.1:18083/live");
    wait(5);
    e.toggle_pause_timeshift();
    wait(6);
    listing("paused 6 s (stream opened by play_archive)");
    let mut s4 = stream(18084, mbit);
    wait(2);
    e.play_archive("http://127.0.0.1:18084/live");
    wait(4);
    listing("4 s after play_archive (replace)");
    e.toggle_pause_timeshift();
    wait(6);
    listing("paused 6 s, before stop()");
    e.stop();
    wait(2);
    listing("2 s after stop()");
    let mut s5 = stream(18085, mbit);
    wait(2);
    e.play_debounced("http://127.0.0.1:18085/live".into());
    wait(5);
    e.toggle_pause_timeshift();
    wait(6);
    listing("paused 6 s before drop");
    drop(e);
    wait(1);
    listing("after dropping the engine");
    for c in [&mut s2, &mut s3, &mut s4, &mut s5] {
        let _ = c.kill();
    }
    let _ = s1.kill();
}

/// Plays `IPTIVI_URL` headless for `IPTIVI_SECS` seconds so that the caller can count what reaches stderr:
/// `IPTIVI_URL=<hls url> IPTIVI_SECS=60 cargo test --release noise_probe -- --ignored --nocapture 2>err.txt`
#[test]
#[ignore]
fn noise_probe() {
    let Ok(url) = std::env::var("IPTIVI_URL") else {
        return;
    };
    unsafe {
        std::env::set_var("IPTIVI_HEADLESS", "1");
    }
    let secs: u64 = std::env::var("IPTIVI_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    // IPTIVI_REINIT=1: an engine is created and dropped first, like `set_decode_mode` does.
    // IPTIVI_REINIT=2: the old engine is destroyed only AFTER the new one exists (an Arc kept alive elsewhere).
    let reinit = std::env::var("IPTIVI_REINIT").unwrap_or_default();
    if reinit == "1" {
        drop(MpvEngine::new(None, "auto-copy", 64).expect("first engine"));
    }
    let old = (reinit == "2").then(|| MpvEngine::new(None, "auto-copy", 64).expect("first engine"));
    let e = MpvEngine::new(None, "auto-copy", 64).expect("engine");
    drop(old);
    e.play_debounced(url);
    wait(secs);
    println!("time-pos={:?}", e.mpv.get_property::<f64>("time-pos"));
}
