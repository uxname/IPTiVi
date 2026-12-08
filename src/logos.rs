use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// A logo is a small picture. The decoder would happily make a 1 GB bitmap out of a 250 KB file,
/// so only plain png/jpeg/webp up to this many pixels per side are kept (read from the header).
const MAX_LOGO_SIDE: u32 = 2048;

fn logo_is_safe(bytes: &[u8]) -> bool {
    use image::ImageFormat;
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format() else {
        return false;
    };
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return false;
    }
    reader
        .into_dimensions()
        .is_ok_and(|(w, h)| w > 0 && h > 0 && w <= MAX_LOGO_SIDE && h <= MAX_LOGO_SIDE)
}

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
        if path.exists() { Some(path) } else { None }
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
            .tls_config(crate::net::tls())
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

        if !logo_is_safe(&bytes) {
            return None;
        }
        let target = self.dir.join(format!("{}.img", hash_url(url)));
        // Written under a temporary name and renamed: a crash or a full disk never leaves a
        // truncated file that would pass for a finished logo.
        let tmp = self.dir.join(format!("{}.part", hash_url(url)));
        fs::write(&tmp, &bytes).ok()?;
        fs::rename(&tmp, &target).ok()?;
        self.evict_if_needed();
        Some(target)
    }

    /// Removes cached files that would not be accepted today (made by an older version or a hostile
    /// source). Run once at start-up in a background thread.
    pub fn sweep_unsafe(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let ok = meta.len() <= 512 * 1024 && fs::read(&path).is_ok_and(|b| logo_is_safe(&b));
            if !ok {
                let _ = fs::remove_file(&path);
            }
        }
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

#[cfg(test)]
mod tests {
    use super::logo_is_safe;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::GrayImage::new(w, h);
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn small_logo_is_kept_huge_or_foreign_is_refused() {
        assert!(logo_is_safe(&png(64, 64)));
        assert!(!logo_is_safe(&png(4000, 4000)));
        assert!(!logo_is_safe(b"<html>not an image</html>"));
        assert!(!logo_is_safe(b""));
    }
}
