//! Keeping the disk tidy over years: leftovers of crashed runs and a database file that never shrinks.
//!
//! Everything else the app writes is bounded by design: the log (4 files of 2 MB), the logo cache
//! (50 MB, oldest files go first), viewing statistics (90 days), the guide (replaced on every load), the blur
//! pictures of a channel switch (memory folder only, three files at a time, deleted at exit and for dead runs).

use std::path::{Path, PathBuf};

/// Where mpv keeps the pause buffer on disk. Our own folder, so that after a crash nothing is
/// left behind in a place nobody looks at.
pub fn timeshift_dir() -> PathBuf {
    match dirs::cache_dir() {
        Some(d) => d.join("iptivi").join("timeshift"),
        // No home folder: a folder of this user only, never one shared and predictable in /tmp.
        None => std::env::temp_dir()
            .join(format!("iptivi-{}", unsafe { libc::geteuid() }))
            .join("timeshift"),
    }
}

/// Deletes the files directly inside `dir` (used at start-up: only one copy of the app runs, so
/// any file there is a leftover of a crash). Returns how many bytes were freed.
pub fn clean_dir_files(dir: &Path) -> u64 {
    // A folder that is really a link to somewhere else is never emptied.
    if std::fs::symlink_metadata(dir).map_or(true, |m| !m.is_dir()) {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut freed = 0;
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_file() && std::fs::remove_file(e.path()).is_ok() {
            freed += meta.len();
        }
    }
    freed
}

/// A guide import that was interrupted leaves `<db>.staging` (as large as the guide).
pub fn remove_stale_staging(db_path: &Path) -> u64 {
    let mut name = db_path.as_os_str().to_owned();
    name.push(".staging");
    let p = PathBuf::from(name);
    let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    if std::fs::remove_file(&p).is_ok() { size } else { 0 }
}

/// Worth rewriting the database file: more than half of it is free pages AND that is a lot of disk.
pub fn needs_compaction(page_count: i64, free_pages: i64, page_size: i64) -> bool {
    const MIN_WASTE_BYTES: i64 = 200 * 1024 * 1024;
    page_count > 0 && free_pages * 2 > page_count && free_pages.saturating_mul(page_size) > MIN_WASTE_BYTES
}

/// Free bytes on the disk that holds `dir` (or its nearest existing parent). None when unknown.
pub fn free_bytes(dir: &Path) -> Option<u64> {
    let mut p = dir;
    while !p.exists() {
        p = p.parent()?;
    }
    let c = std::ffi::CString::new(p.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut st) } == 0).then(|| st.f_bavail as u64 * st.f_frsize as u64)
}

/// Disk space the pause buffer may use at most (MiB): never below what the settings gave, as much as
/// the disk allows (it always keeps 2 GiB free, and the buffer plus its back part, 1.5x, must fit
/// into the rest), and never above 4 GiB. A nearly full disk gets a small buffer.
pub fn pause_cap_mb(configured_mb: u32, free_bytes: Option<u64>) -> u32 {
    const RESERVE_MB: u64 = 2048;
    const CEILING_MB: u64 = 4096;
    let configured = u64::from(configured_mb.max(32));
    let Some(free) = free_bytes else {
        return configured as u32;
    };
    let free_mb = free / (1024 * 1024);
    let room = free_mb.saturating_sub(RESERVE_MB) * 2 / 3;
    if room < 128 {
        return configured.min(free_mb / 8).max(32) as u32;
    }
    room.min(CEILING_MB).max(configured.min(room)) as u32
}

/// What the pause buffer can still take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseLeft {
    /// Not enough data yet to tell.
    Unknown,
    /// About this many more seconds.
    Secs(u64),
    /// Full: mpv stopped reading.
    Full,
}

/// How long the pause can still last: `used` bytes were stored in `secs` seconds of the stream.
pub fn pause_left(cap_bytes: u64, used_bytes: u64, secs: f64) -> PauseLeft {
    if cap_bytes > 0 && used_bytes.saturating_mul(100) >= cap_bytes * 98 {
        return PauseLeft::Full;
    }
    if secs < 3.0 || used_bytes == 0 {
        return PauseLeft::Unknown;
    }
    let rate = used_bytes as f64 / secs;
    PauseLeft::Secs(((cap_bytes - used_bytes) as f64 / rate) as u64)
}

/// "7 мин", "2 ч 15 мин": rounded to whole minutes (to 5 minutes from an hour on).
pub fn duration_words(secs: u64) -> String {
    let m = secs.div_ceil(60).max(1);
    if m < 60 {
        return format!("{m}\u{a0}мин");
    }
    let m = m.div_ceil(5) * 5;
    match (m / 60, m % 60) {
        (h, 0) => format!("{h}\u{a0}ч"),
        (h, r) => format!("{h}\u{a0}ч {r}\u{a0}мин"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("iptivi-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn clean_dir_removes_files_and_reports_size() {
        let d = temp_dir("clean");
        std::fs::write(d.join("a"), vec![0u8; 1000]).unwrap();
        std::fs::write(d.join("b"), vec![0u8; 24]).unwrap();
        std::fs::create_dir(d.join("sub")).unwrap();
        assert_eq!(clean_dir_files(&d), 1024);
        assert!(d.join("sub").is_dir(), "folders are left alone");
        assert!(!d.join("a").exists());
        assert_eq!(clean_dir_files(&d.join("missing")), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stale_staging_is_removed_next_to_the_database() {
        let d = temp_dir("staging");
        let db = d.join("iptivi.db");
        std::fs::write(d.join("iptivi.db.staging"), vec![0u8; 500]).unwrap();
        assert_eq!(remove_stale_staging(&db), 500);
        assert_eq!(remove_stale_staging(&db), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn compaction_needs_both_a_big_share_and_big_size() {
        let mb = 1024 * 1024 / 4096; // pages per megabyte
        assert!(!needs_compaction(1000 * mb, 100 * mb, 4096)); // 10 % free
        assert!(!needs_compaction(300 * mb, 160 * mb, 4096)); // more than half, but only 160 MB
        assert!(needs_compaction(600 * mb, 400 * mb, 4096));
        assert!(!needs_compaction(0, 0, 4096));
    }

    #[test]
    fn pause_buffer_follows_the_free_space() {
        let gb = 1024u64 * 1024 * 1024;
        assert_eq!(pause_cap_mb(256, Some(100 * gb)), 4096); // lots of room: the ceiling
        assert_eq!(pause_cap_mb(256, Some(5 * gb)), 2048); // (5-2) GiB * 2/3
        assert_eq!(pause_cap_mb(256, Some(2 * gb + 100 * 1024 * 1024)), 256); // almost full: small
        assert!(pause_cap_mb(256, Some(gb)) <= 128);
        assert_eq!(pause_cap_mb(256, None), 256);
    }

    #[test]
    fn pause_time_left_is_estimated_from_the_fill_rate() {
        let mb = 1024 * 1024;
        assert_eq!(pause_left(100 * mb, 0, 0.0), PauseLeft::Unknown);
        assert_eq!(pause_left(100 * mb, 5 * mb, 2.0), PauseLeft::Unknown); // too early
        // 10 MB in 10 s = 1 MB/s; 90 MB are left: 90 s
        assert_eq!(pause_left(100 * mb, 10 * mb, 10.0), PauseLeft::Secs(90));
        assert_eq!(pause_left(100 * mb, 99 * mb, 99.0), PauseLeft::Full);
    }

    #[test]
    fn durations_are_said_in_plain_words() {
        assert_eq!(duration_words(20), "1\u{a0}мин");
        assert_eq!(duration_words(600), "10\u{a0}мин");
        assert_eq!(duration_words(3600), "1\u{a0}ч");
        assert_eq!(duration_words(3600 + 14 * 60), "1\u{a0}ч 15\u{a0}мин");
    }
}
