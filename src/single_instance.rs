use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

/// Holds the process-wide single-instance lock and IPC socket.
pub struct SingleInstanceGuard {
    _lock_file: File,
    sock_path: PathBuf,
    raise_requested: Arc<AtomicBool>,
}

impl SingleInstanceGuard {
    pub fn raise_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.raise_requested)
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.sock_path);
    }
}

fn runtime_base_dir() -> PathBuf {
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir)
}

fn uid_suffix() -> u32 {
    unsafe { libc::geteuid() }
}

pub enum AcquireResult {
    Primary(Option<SingleInstanceGuard>),
    AlreadyRunning,
}

/// Acquires the single-instance lock or notifies the already-running instance to raise its window.
pub fn acquire_or_activate() -> AcquireResult {
    let dir = runtime_base_dir();
    let uid = uid_suffix();
    let lock_path = dir.join(format!("iptivi-{uid}.lock"));
    let sock_path = dir.join(format!("iptivi-{uid}.sock"));

    let lock_file = match OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(f) => f,
        Err(_) => {
            // If lock file cannot be opened (e.g. read-only runtime dir), allow startup.
            return AcquireResult::Primary(None);
        }
    };

    let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        // Another instance holds the lock — ask it to focus/raise its window.
        for _ in 0..10 {
            if let Ok(mut stream) = UnixStream::connect(&sock_path) {
                let _ = stream.write_all(b"RAISE\n");
                let _ = stream.flush();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        return AcquireResult::AlreadyRunning;
    }

    let _ = std::fs::remove_file(&sock_path);
    let raise_requested = Arc::new(AtomicBool::new(false));
    if let Ok(listener) = UnixListener::bind(&sock_path) {
        let flag = Arc::clone(&raise_requested);
        std::thread::Builder::new()
            .name("iptivi-single-instance".to_string())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut s = stream;
                    let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
                    let mut buf = [0u8; 32];
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 || std::str::from_utf8(&buf[..n]).unwrap_or("").contains("RAISE") {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
            })
            .ok();
    }

    AcquireResult::Primary(Some(SingleInstanceGuard {
        _lock_file: lock_file,
        sock_path,
        raise_requested,
    }))
}
