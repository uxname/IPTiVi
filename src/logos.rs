use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Bounded on-disk cache for channel logos (evicts oldest files when exceeding `max_bytes`).
pub struct LogoCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl LogoCache {
    pub fn new(dir: PathBuf, max_mb: u64) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            dir,
            max_bytes: max_mb.saturating_mul(1024 * 1024),
        }
    }

    pub fn cached_path(&self, url: &str) -> Option<PathBuf> {
        if url.is_empty() {
            return None;
        }
        let path = self.dir.join(format!("{}.img", hash_url(url)));
        if path.exists() {
            Some(path)
        } else {
            None
        }
    }

    /// Downloads a logo (up to 512 KiB) into the cache and enforces the disk cap.
    pub fn fetch_and_cache(&self, url: &str) -> Option<PathBuf> {
        if url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
            return None;
        }
        if let Some(p) = self.cached_path(url) {
            return Some(p);
        }

        let resp = ureq::get(url)
            .config()
            .timeout_global(Some(std::time::Duration::from_secs(5)))
            .build()
            .call()
            .ok()?;

        let mut bytes = Vec::with_capacity(32 * 1024);
        let mut reader = resp.into_body().into_reader().take(512 * 1024);
        reader.read_to_end(&mut bytes).ok()?;
        if bytes.is_empty() {
            return None;
        }

        let target = self.dir.join(format!("{}.img", hash_url(url)));
        fs::write(&target, &bytes).ok()?;
        self.evict_if_needed();
        Some(target)
    }

    fn evict_if_needed(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total_size = 0u64;
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let len = meta.len();
                    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    total_size += len;
                    files.push((entry.path(), len, mtime));
                }
            }
        }
        if total_size <= self.max_bytes {
            return;
        }
        files.sort_by_key(|f| f.2);
        for (path, len, _) in files {
            if total_size <= self.max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total_size = total_size.saturating_sub(len);
            }
        }
    }
}

fn hash_url(url: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut hasher);
    hasher.finish()
}

pub fn default_cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| Path::new("/tmp").to_path_buf())
        .join("iptivi")
        .join("logos")
}
