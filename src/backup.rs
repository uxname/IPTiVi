//! A daily copy of what a person set up (lists, favorites, settings) in `user-data.json` next to the database.
//! If the database is damaged and replaced by an empty one, the copy is put back at the next start.
//! The file holds list addresses (secret): the umask makes it readable by its owner only.

use crate::db::{Database, UserData};
use std::path::{Path, PathBuf};

const NAME: &str = "user-data.json";
const DAY_SECS: u64 = 20 * 3600;

fn file_in(dir: &Path) -> PathBuf {
    dir.join(NAME)
}

/// Writes the copy when the last one is older than about a day. A copy of a database with no lists never replaces
/// a good one (that is exactly what a damaged and replaced database looks like). One older copy is kept.
pub fn write_if_due(db: &Database, dir: &Path) {
    let file = file_in(dir);
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < DAY_SECS);
    if fresh {
        return;
    }
    let data = match db.export_user_data() {
        Ok(d) if !d.sources.is_empty() => d,
        Ok(_) => return,
        Err(e) => return crate::logger::log_warn(&format!("Daily copy: could not read the data: {e}")),
    };
    let Ok(json) = serde_json::to_vec(&data) else { return };
    let tmp = dir.join(format!("{NAME}.tmp"));
    if let Err(e) = std::fs::write(&tmp, json) {
        return crate::logger::log_warn(&format!("Daily copy: could not write the file: {e}"));
    }
    let _ = std::fs::rename(&file, dir.join(format!("{NAME}.prev")));
    if std::fs::rename(&tmp, &file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Restores the copy into `db` when it has no lists. Returns how many lists came back.
pub fn restore_if_empty(db: &mut Database, dir: &Path) -> usize {
    if db.list_sources().map(|s| !s.is_empty()).unwrap_or(true) {
        return 0;
    }
    for name in [NAME.to_string(), format!("{NAME}.prev")] {
        let Some(data) = std::fs::read(dir.join(name))
            .ok()
            .and_then(|b| serde_json::from_slice::<UserData>(&b).ok())
        else {
            continue;
        };
        if !data.sources.is_empty() && db.import_user_data(&data).is_ok() {
            return data.sources.len();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iptivi-backup-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_copy_comes_back_into_an_empty_database() {
        let dir = temp_dir("back");
        let mut a = Database::open_in_memory().unwrap();
        a.upsert_source("Список", "http://tv.test/a.m3u", "http://tv.test/e.xml", 5)
            .unwrap();
        a.save_setting("volume", "70").unwrap();
        a.import_user_data(&UserData {
            favorites: vec!["http://tv.test/ch1".into()],
            ..Default::default()
        })
        .unwrap();
        write_if_due(&a, &dir);

        let mut b = Database::open_in_memory().unwrap();
        assert_eq!(restore_if_empty(&mut b, &dir), 1);
        let got = b.export_user_data().unwrap();
        let again = restore_if_empty(&mut a, &dir); // a database that has lists is left alone
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            got.sources,
            vec![(
                "Список".into(),
                "http://tv.test/a.m3u".into(),
                "http://tv.test/e.xml".into()
            )]
        );
        assert_eq!(got.favorites, vec!["http://tv.test/ch1".to_string()]);
        assert!(got.settings.contains(&("volume".to_string(), "70".to_string())));
        assert_eq!(again, 0);
    }

    #[test]
    fn a_database_without_lists_writes_no_copy() {
        let dir = temp_dir("empty");
        write_if_due(&Database::open_in_memory().unwrap(), &dir);
        let wrote = file_in(&dir).exists();
        std::fs::remove_dir_all(&dir).ok();
        assert!(!wrote);
    }
}
