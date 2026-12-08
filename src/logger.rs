use chrono::Local;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB per file
const MAX_BACKUPS: usize = 3; // iptivi.log + .1..3 = max ~8 MiB

struct RotatingLogger {
    path: PathBuf,
    file: File,
    written: u64,
}

static LOGGER: OnceLock<Mutex<RotatingLogger>> = OnceLock::new();

pub fn log_file_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("iptivi")
        .join("logs")
        .join("iptivi.log")
}

/// Initializes the rotating file logger and installs a panic hook so crashes
/// and runtime errors are recorded without filling up disk space.
pub fn init() {
    let path = log_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let written = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = LOGGER.set(Mutex::new(RotatingLogger { path, file, written }));
    }

    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log("PANIC", &info.to_string());
        prev_hook(info);
    }));

    log("INFO", "iptivi started");
}

pub fn log_info(msg: &str) {
    log("INFO", msg);
}

pub fn log_warn(msg: &str) {
    log("WARN", msg);
}

pub fn log_error(msg: &str) {
    log("ERROR", msg);
}

fn log(level: &str, msg: &str) {
    let Some(lock) = LOGGER.get() else {
        return;
    };
    let Ok(mut guard) = lock.lock() else {
        return;
    };
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    // Errors of the network and of mpv carry whole addresses: whatever is written is cleaned first.
    let line = format!("[{ts}] [{level}] {}\n", crate::report::redact_text(msg, &[]));
    if guard.written + line.len() as u64 > MAX_LOG_BYTES {
        rotate(&mut guard);
    }
    if guard.file.write_all(line.as_bytes()).is_ok() {
        let _ = guard.file.flush();
        guard.written += line.len() as u64;
    }
}

fn rotate(logger: &mut RotatingLogger) {
    for i in (1..=MAX_BACKUPS).rev() {
        let dst = PathBuf::from(format!("{}.{i}", logger.path.display()));
        let src = if i == 1 {
            logger.path.clone()
        } else {
            PathBuf::from(format!("{}.{}", logger.path.display(), i - 1))
        };
        if src.exists() {
            let _ = fs::rename(&src, &dst);
        }
    }
    if let Ok(new_file) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&logger.path)
    {
        logger.file = new_file;
        logger.written = 0;
    }
}

/// An address safe for the log: only scheme and host. Provider addresses carry secret access keys
/// in the path or the query, and a log file is exactly what people send in bug reports.
pub fn redact_url(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            // user:password@host -> host
            let host = host.rsplit('@').next().unwrap_or("");
            format!("{scheme}://{host}/…")
        }
        None => "(local file)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::redact_url;

    #[test]
    fn log_addresses_keep_only_the_host() {
        assert_eq!(
            redact_url("http://tv.example.net/iptv/SECRETKEY/106/index.m3u8?t=1"),
            "http://tv.example.net/…"
        );
        assert_eq!(
            redact_url("https://user:pass@tv.example.org:8080/x.m3u?k=1"),
            "https://tv.example.org:8080/…"
        );
        assert_eq!(redact_url("/home/me/my list.m3u"), "(local file)");
        assert!(!redact_url("http://h/secret?key=abc").contains("secret"));
    }
}
