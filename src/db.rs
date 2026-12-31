use crate::m3u::parse_m3u_stream;
use crate::models::{AppSettings, CatalogKind, CatchupType, Channel, EpgProgram, PlaylistSource, ResumeEntry};
use crate::xmltv::parse_xmltv_stream_with_channels;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::path::Path;

const BATCH_SIZE: usize = 5_000;

/// Persistent SQLite storage for playlists, channels, hidden groups, favorites, EPG, and settings.
pub struct Database {
    conn: Connection,
}

/// What `Database::export_user_data` returns and the backup file holds.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UserData {
    pub sources: Vec<(String, String, String)>,
    pub favorites: Vec<String>,
    pub settings: Vec<(String, String)>,
}

/// Current database layout (PRAGMA user_version). Raise it when a release changes a table.
const SCHEMA_VERSION: i64 = 1;

impl Database {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("Create DB dir failed: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("Open SQLite failed: {e}"))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 15000;
            ",
        )
        .map_err(|e| format!("SQLite PRAGMA failed: {e}"))?;

        let db = Self { conn };
        db.init_schema()?;
        // Version marker: lets a later release recognise (and convert) an older layout, and lets an
        // older program notice a newer one instead of silently misreading it.
        let version: i64 = db.conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0);
        if version > SCHEMA_VERSION {
            crate::logger::log_warn(&format!(
                "Database layout {version} is newer than this program ({SCHEMA_VERSION})"
            ));
        } else if version < SCHEMA_VERSION {
            let _ = db
                .conn
                .execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"));
        }
        {
            use std::os::unix::fs::PermissionsExt;
            // The file holds account passwords: only the owner may read it.
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(db)
    }

    /// Opens the database; a file that is not a database any more (damaged flash after an
    /// unplugged TV box) is moved aside with its -wal/-shm and a fresh one is made, so the player
    /// never ends up unable to store a list. Other failures (full disk, no rights, busy) leave
    /// the file alone: a good database must never be hidden by a transient error.
    /// Returns the new name of the moved file when that happened.
    pub fn open_or_recover(path: &Path) -> Result<(Self, Option<String>), String> {
        match Self::open(path) {
            Ok(db) => Ok((db, None)),
            Err(e) if path.exists() && Self::looks_corrupt(&e) => {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let moved = format!("{name}.corrupt-{ts}");
                std::fs::rename(path, path.with_file_name(&moved))
                    .map_err(|re| format!("{e}; could not move the file aside: {re}"))?;
                for ext in ["-wal", "-shm"] {
                    let _ = std::fs::rename(
                        path.with_file_name(format!("{name}{ext}")),
                        path.with_file_name(format!("{moved}{ext}")),
                    );
                }
                Self::prune_corrupt_copies(path, &name);
                Self::open(path).map(|db| (db, Some(moved)))
            }
            Err(e) => Err(e),
        }
    }

    fn looks_corrupt(err: &str) -> bool {
        let e = err.to_lowercase();
        e.contains("not a database") || e.contains("malformed") || e.contains("corrupt")
    }

    /// Keeps only the two newest moved-aside copies, so repeated damage cannot fill the disk.
    fn prune_corrupt_copies(path: &Path, name: &str) {
        let Some(dir) = path.parent() else { return };
        let prefix = format!("{name}.corrupt-");
        let mut copies: Vec<_> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.starts_with(&prefix) && !n.ends_with("-wal") && !n.ends_with("-shm")
            })
            .map(|e| e.path())
            .collect();
        copies.sort();
        while copies.len() > 2 {
            let old = copies.remove(0);
            let _ = std::fs::remove_file(&old);
            for ext in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{ext}", old.display()));
            }
        }
    }

    /// True when the data lives only in memory (the file could not be opened).
    pub fn is_temporary(&self) -> bool {
        self.conn.path().is_none_or(|p| p.is_empty())
    }

    /// Opens a second connection to the same file, so a long import never holds the
    /// connection that the UI thread uses (WAL allows readers during a write).
    pub fn reopen(&self) -> Result<Self, String> {
        let path = self
            .conn
            .path()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| "In-memory database cannot be reopened".to_string())?;
        Self::open(Path::new(path))
    }

    /// Used by tests and as a last resort when the database file cannot be opened.
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("Open in-memory DB failed: {e}"))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    /// Adds a column to an existing table when an older database does not have it yet.
    fn add_column(&self, table: &str, column: &str, ddl: &str) -> Result<(), String> {
        let have: Vec<String> = self
            .conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(1))?.collect())
            .map_err(|e| format!("Read {table} columns failed: {e}"))?;
        if !have.iter().any(|c| c == column) {
            self.conn
                .execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"), [])
                .map_err(|e| format!("Add {table}.{column} failed: {e}"))?;
        }
        Ok(())
    }

    fn init_schema(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "
                CREATE TABLE IF NOT EXISTS sources (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    name TEXT NOT NULL,
                    m3u_location TEXT NOT NULL,
                    xmltv_location TEXT NOT NULL DEFAULT '',
                    updated_at INTEGER NOT NULL DEFAULT 0
                );

                CREATE TABLE IF NOT EXISTS channels (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    source_id INTEGER NOT NULL,
                    name TEXT NOT NULL,
                    group_title TEXT NOT NULL,
                    url TEXT NOT NULL,
                    tvg_id TEXT NOT NULL DEFAULT '',
                    tvg_name TEXT NOT NULL DEFAULT '',
                    tvg_logo TEXT NOT NULL DEFAULT '',
                    tvg_shift_hours INTEGER NOT NULL DEFAULT 0,
                    catchup TEXT NOT NULL DEFAULT '',
                    catchup_source TEXT NOT NULL DEFAULT '',
                    catchup_days INTEGER NOT NULL DEFAULT 0,
                    is_favorite INTEGER NOT NULL DEFAULT 0,
                    sort_order INTEGER NOT NULL DEFAULT 0
                );
                CREATE INDEX IF NOT EXISTS idx_channels_source ON channels(source_id);
                CREATE INDEX IF NOT EXISTS idx_channels_group ON channels(group_title);

                CREATE TABLE IF NOT EXISTS hidden_groups (
                    group_title TEXT PRIMARY KEY
                );

                CREATE TABLE IF NOT EXISTS favorites (
                    channel_url TEXT PRIMARY KEY
                );

                CREATE TABLE IF NOT EXISTS epg_programs (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    channel_tvg_id TEXT NOT NULL,
                    title TEXT NOT NULL,
                    description TEXT NOT NULL DEFAULT '',
                    category TEXT NOT NULL DEFAULT '',
                    start_ts INTEGER NOT NULL,
                    end_ts INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_epg_channel_time
                    ON epg_programs(channel_tvg_id, start_ts, end_ts);
                CREATE INDEX IF NOT EXISTS idx_epg_end_ts ON epg_programs(end_ts);

                CREATE TABLE IF NOT EXISTS settings (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );

                -- One row per counted viewing (>= 2 minutes on one channel); stays on this device.
                CREATE TABLE IF NOT EXISTS watch_log (
                    channel_url TEXT NOT NULL,
                    ts INTEGER NOT NULL,
                    hour INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_watch_ts ON watch_log(ts);

                -- Where the viewer stopped in an archive programme (for the continue-watching tile).
                CREATE TABLE IF NOT EXISTS resume_pos (
                    channel_url TEXT NOT NULL,
                    prog_start INTEGER NOT NULL,
                    prog_end INTEGER NOT NULL,
                    title TEXT NOT NULL,
                    pos_secs INTEGER NOT NULL,
                    updated_ts INTEGER NOT NULL,
                    PRIMARY KEY (channel_url, prog_start)
                );
                ",
            )
            .map_err(|e| format!("Init schema failed: {e}"))?;
        // Catalogs: every source is a catalog with a kind; programme rows belong to a catalog.
        self.add_column("sources", "kind", "TEXT NOT NULL DEFAULT 'iptv'")?;
        self.add_column("epg_programs", "source_id", "INTEGER NOT NULL DEFAULT 0")?;
        self.add_column("watch_log", "secs", "INTEGER NOT NULL DEFAULT 0")?;
        Ok(())
    }

    pub fn upsert_source(
        &mut self,
        name: &str,
        m3u_location: &str,
        xmltv_location: &str,
        now_ts: i64,
    ) -> Result<i64, String> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM sources WHERE m3u_location = ?1 LIMIT 1",
                params![m3u_location],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Query source failed: {e}"))?;

        if let Some(id) = existing {
            self.conn
                .execute(
                    "UPDATE sources SET name = ?1, xmltv_location = ?2, updated_at = ?3 WHERE id = ?4",
                    params![name, xmltv_location, now_ts, id],
                )
                .map_err(|e| format!("Update source failed: {e}"))?;
            Ok(id)
        } else {
            self.conn
                .execute(
                    "INSERT INTO sources (name, m3u_location, xmltv_location, updated_at) VALUES (?1, ?2, ?3, ?4)",
                    params![name, m3u_location, xmltv_location, now_ts],
                )
                .map_err(|e| format!("Insert source failed: {e}"))?;
            Ok(self.conn.last_insert_rowid())
        }
    }

    /// Changes the name and the addresses of a catalog (its channels stay until the next load).
    pub fn update_source(&self, id: i64, name: &str, m3u: &str, xmltv: &str) -> Result<(), String> {
        let clash: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM sources WHERE m3u_location = ?1 AND id <> ?2 LIMIT 1",
                params![m3u, id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Query source failed: {e}"))?;
        if clash.is_some() {
            return Err("Список с такой ссылкой уже есть".to_string());
        }
        self.conn
            .execute(
                "UPDATE sources SET name = ?1, m3u_location = ?2, xmltv_location = ?3 WHERE id = ?4",
                params![name, m3u, xmltv, id],
            )
            .map_err(|e| format!("Update source failed: {e}"))?;
        Ok(())
    }

    pub fn rename_catalog(&self, id: i64, name: &str) {
        let _ = self
            .conn
            .execute("UPDATE sources SET name = ?1 WHERE id = ?2", params![name, id]);
    }

    /// Removes a catalog with its channels and programme rows.
    pub fn delete_catalog(&mut self, id: i64) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("Begin delete failed: {e}"))?;
        for sql in [
            "DELETE FROM channels WHERE source_id = ?1",
            "DELETE FROM epg_programs WHERE source_id = ?1",
            "DELETE FROM sources WHERE id = ?1",
        ] {
            tx.execute(sql, params![id])
                .map_err(|e| format!("Delete catalog failed: {e}"))?;
        }
        tx.commit().map_err(|e| format!("Commit delete failed: {e}"))
    }

    pub fn list_sources(&self) -> Result<Vec<PlaylistSource>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, m3u_location, xmltv_location, updated_at, kind FROM sources ORDER BY id")
            .map_err(|e| format!("Prepare list_sources failed: {e}"))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PlaylistSource {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    m3u_location: r.get(2)?,
                    xmltv_location: r.get(3)?,
                    updated_at: r.get(4)?,
                    kind: CatalogKind::from_db(&r.get::<_, String>(5)?),
                })
            })
            .map_err(|e| format!("Query list_sources failed: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Collect sources failed: {e}"))
    }

    /// Streams M3U into a staging table in batched transactions, validates non-empty
    /// result, and atomically replaces channels for `source_id`.
    /// On parse/stream error, existing channels remain completely untouched.
    pub fn import_m3u_atomic<R: BufRead>(
        &mut self,
        source_id: i64,
        reader: R,
    ) -> Result<(usize, Option<String>), String> {
        self.conn
            .execute_batch(
                "
                DROP TABLE IF EXISTS channels_staging;
                CREATE TEMP TABLE channels_staging (
                    name TEXT NOT NULL,
                    group_title TEXT NOT NULL,
                    url TEXT NOT NULL,
                    tvg_id TEXT NOT NULL,
                    tvg_name TEXT NOT NULL,
                    tvg_logo TEXT NOT NULL,
                    tvg_shift_hours INTEGER NOT NULL,
                    catchup TEXT NOT NULL,
                    catchup_source TEXT NOT NULL,
                    catchup_days INTEGER NOT NULL,
                    sort_order INTEGER NOT NULL
                );
                ",
            )
            .map_err(|e| format!("Create staging failed: {e}"))?;

        let mut batch: Vec<Channel> = Vec::with_capacity(BATCH_SIZE);
        let mut total = 0usize;

        let header = parse_m3u_stream(reader, |ch| {
            batch.push(ch);
            total += 1;
            if batch.len() >= BATCH_SIZE {
                self.flush_channel_batch(&batch)?;
                batch.clear();
            }
            Ok(())
        })?;

        if !batch.is_empty() {
            self.flush_channel_batch(&batch)?;
        }

        if total == 0 {
            let _ = self.conn.execute("DROP TABLE IF EXISTS channels_staging", []);
            return Err("M3U contains 0 valid channels; keeping existing playlist".to_string());
        }

        // Atomic swap inside a transaction, preserving favorites by URL
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("Begin swap tx failed: {e}"))?;
        tx.execute("DELETE FROM channels WHERE source_id = ?1", params![source_id])
            .map_err(|e| format!("Delete old channels failed: {e}"))?;
        tx.execute(
            "INSERT INTO channels (
                source_id, name, group_title, url, tvg_id, tvg_name, tvg_logo,
                tvg_shift_hours, catchup, catchup_source, catchup_days, is_favorite, sort_order
            )
            SELECT
                ?1, s.name, s.group_title, s.url, s.tvg_id, s.tvg_name, s.tvg_logo,
                s.tvg_shift_hours, s.catchup, s.catchup_source, s.catchup_days,
                EXISTS(SELECT 1 FROM favorites f WHERE f.channel_url = s.url),
                s.sort_order
            FROM channels_staging s",
            params![source_id],
        )
        .map_err(|e| format!("Swap staging channels failed: {e}"))?;
        tx.execute("DROP TABLE IF EXISTS channels_staging", [])
            .map_err(|e| format!("Drop staging failed: {e}"))?;
        tx.commit().map_err(|e| format!("Commit swap tx failed: {e}"))?;

        Ok((total, header.epg_url))
    }

    fn flush_channel_batch(&mut self, batch: &[Channel]) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("Begin batch tx failed: {e}"))?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO channels_staging (
                        name, group_title, url, tvg_id, tvg_name, tvg_logo,
                        tvg_shift_hours, catchup, catchup_source, catchup_days, sort_order
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )
                .map_err(|e| format!("Prepare staging insert failed: {e}"))?;
            for ch in batch {
                stmt.execute(params![
                    ch.name,
                    ch.group_title,
                    ch.url,
                    ch.tvg_id,
                    ch.tvg_name,
                    ch.tvg_logo,
                    ch.tvg_shift_hours,
                    ch.catchup.as_str(),
                    ch.catchup_source,
                    ch.catchup_days as i64,
                    ch.sort_order,
                ])
                .map_err(|e| format!("Insert staging channel failed: {e}"))?;
            }
        }
        tx.commit().map_err(|e| format!("Commit batch tx failed: {e}"))
    }

    /// Streams XMLTV into a staging table in batched transactions and atomically
    /// replaces `epg_programs` only if at least 1 programme was parsed.
    /// Imports XMLTV via a scratch database file next to the main one: the main file never
    /// grows by a second copy of the data, and the scratch file is deleted afterwards.
    pub fn import_xmltv_atomic<R: BufRead>(&mut self, source_id: i64, reader: R) -> Result<usize, String> {
        let stg_path = match self.conn.path().filter(|p| !p.is_empty()) {
            Some(p) => format!("{p}.staging"),
            None => ":memory:".to_string(),
        };
        let _ = self.conn.execute_batch("DETACH DATABASE stg");
        let _ = std::fs::remove_file(&stg_path);
        self.conn
            .execute("ATTACH DATABASE ?1 AS stg", params![stg_path])
            .map_err(|e| format!("Attach EPG staging failed: {e}"))?;
        let _ = self
            .conn
            .execute_batch("PRAGMA stg.journal_mode = OFF; PRAGMA stg.synchronous = OFF;");

        let res = self.import_xmltv_staged(source_id, reader);

        let _ = self.conn.execute_batch("DETACH DATABASE stg");
        if stg_path != ":memory:" {
            let _ = std::fs::remove_file(&stg_path);
        }
        if res.is_ok() {
            let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
        }
        res
    }

    fn import_xmltv_staged<R: BufRead>(&mut self, source_id: i64, reader: R) -> Result<usize, String> {
        self.conn
            .execute_batch(
                "
                CREATE TABLE stg.epg_staging (
                    channel_tvg_id TEXT NOT NULL,
                    title TEXT NOT NULL,
                    description TEXT NOT NULL,
                    category TEXT NOT NULL,
                    start_ts INTEGER NOT NULL,
                    end_ts INTEGER NOT NULL
                );
                ",
            )
            .map_err(|e| format!("Create EPG staging failed: {e}"))?;

        let mut batch: Vec<EpgProgram> = Vec::with_capacity(BATCH_SIZE);
        let mut name_to_meta: HashMap<String, (String, String)> = HashMap::new();
        let mut total = 0usize;
        // Programmes that ended before the cleanup window would be deleted at once anyway.
        let keep_after = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
            - 7 * 86_400;

        let res = parse_xmltv_stream_with_channels(
            reader,
            |chan| {
                for dn in chan.display_names {
                    let key = dn.trim().to_lowercase();
                    if !key.is_empty() {
                        name_to_meta
                            .entry(key)
                            .or_insert_with(|| (chan.id.clone(), chan.icon_url.clone()));
                    }
                }
                Ok(())
            },
            |prog| {
                if prog.end_ts < keep_after {
                    return Ok(());
                }
                batch.push(prog);
                total += 1;
                if batch.len() >= BATCH_SIZE {
                    self.flush_epg_batch(&batch)?;
                    batch.clear();
                }
                Ok(())
            },
        );

        if let Err(e) = res {
            let _ = self.conn.execute("DROP TABLE IF EXISTS stg.epg_staging", []);
            return Err(e);
        }

        if !batch.is_empty() {
            self.flush_epg_batch(&batch)?;
        }

        if total == 0 {
            let _ = self.conn.execute("DROP TABLE IF EXISTS stg.epg_staging", []);
            return Err("XMLTV contains 0 programmes; keeping existing EPG".to_string());
        }

        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("Begin EPG swap tx failed: {e}"))?;
        // Only this catalog's rows are replaced (rows from before catalogs existed have source 0).
        tx.execute(
            "DELETE FROM epg_programs WHERE source_id = ?1 OR source_id = 0",
            params![source_id],
        )
        .map_err(|e| format!("Clear old EPG failed: {e}"))?;
        tx.execute(
            "INSERT INTO epg_programs (channel_tvg_id, title, description, category, start_ts, end_ts, source_id)
             SELECT channel_tvg_id, title, description, category, start_ts, end_ts, ?1 FROM stg.epg_staging",
            params![source_id],
        )
        .map_err(|e| format!("Swap EPG staging failed: {e}"))?;
        tx.execute("DROP TABLE IF EXISTS stg.epg_staging", [])
            .map_err(|e| format!("Drop EPG staging failed: {e}"))?;
        tx.commit().map_err(|e| format!("Commit EPG swap tx failed: {e}"))?;

        // Backfill missing tvg_id / tvg_logo on channels by matching XMLTV display-name
        if !name_to_meta.is_empty() {
            let channels = self.load_channels(Some(source_id)).unwrap_or_default();
            let tx2 = self
                .conn
                .transaction()
                .map_err(|e| format!("Begin channel match tx failed: {e}"))?;
            {
                let mut upd = tx2
                    .prepare_cached(
                        "UPDATE channels SET tvg_id = ?1, tvg_logo = CASE WHEN tvg_logo = '' THEN ?2 ELSE tvg_logo END WHERE id = ?3",
                    )
                    .map_err(|e| format!("Prepare channel match update failed: {e}"))?;
                for ch in channels {
                    if ch.tvg_id.is_empty() || ch.tvg_logo.is_empty() {
                        let key = ch.name.trim().to_lowercase();
                        if let Some((xml_id, icon)) = name_to_meta.get(&key) {
                            let new_id = if ch.tvg_id.is_empty() {
                                xml_id.as_str()
                            } else {
                                ch.tvg_id.as_str()
                            };
                            let _ = upd.execute(params![new_id, icon, ch.id]);
                        }
                    }
                }
            }
            let _ = tx2.commit();
        }

        Ok(total)
    }

    fn flush_epg_batch(&mut self, batch: &[EpgProgram]) -> Result<(), String> {
        let tx = self
            .conn
            .transaction()
            .map_err(|e| format!("Begin EPG batch tx failed: {e}"))?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO stg.epg_staging (
                        channel_tvg_id, title, description, category, start_ts, end_ts
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )
                .map_err(|e| format!("Prepare EPG staging insert failed: {e}"))?;
            for p in batch {
                stmt.execute(params![
                    p.channel_tvg_id,
                    p.title,
                    p.description,
                    p.category,
                    p.start_ts,
                    p.end_ts,
                ])
                .map_err(|e| format!("Insert EPG staging failed: {e}"))?;
            }
        }
        tx.commit().map_err(|e| format!("Commit EPG batch tx failed: {e}"))
    }

    /// Removes EPG entries older than `cutoff_ts` (e.g., `now - 7 * 86400`)
    /// and checkpoints the WAL so SQLite files stay compact over months/years.
    pub fn cleanup_old_epg(&self, cutoff_ts: i64) -> Result<usize, String> {
        let deleted = self
            .conn
            .execute("DELETE FROM epg_programs WHERE end_ts < ?1", params![cutoff_ts])
            .map_err(|e| format!("Cleanup EPG failed: {e}"))?;
        let _ = self
            .conn
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA optimize;");
        Ok(deleted)
    }

    /// Channels of one catalog (`None` = all catalogs).
    pub fn load_channels(&self, source_id: Option<i64>) -> Result<Vec<Channel>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, source_id, name, group_title, url, tvg_id, tvg_name, tvg_logo,
                        tvg_shift_hours, catchup, catchup_source, catchup_days, is_favorite, sort_order
                 FROM channels WHERE (?1 IS NULL OR source_id = ?1) ORDER BY sort_order, id",
            )
            .map_err(|e| format!("Prepare load_all_channels failed: {e}"))?;
        let rows = stmt
            .query_map(params![source_id], |r| {
                let catchup_str: String = r.get(9)?;
                let fav_int: i64 = r.get(12)?;
                let days: i64 = r.get(11)?;
                Ok(Channel {
                    id: r.get(0)?,
                    source_id: r.get(1)?,
                    name: r.get(2)?,
                    group_title: r.get(3)?,
                    url: r.get(4)?,
                    tvg_id: r.get(5)?,
                    tvg_name: r.get(6)?,
                    tvg_logo: r.get(7)?,
                    tvg_shift_hours: r.get(8)?,
                    catchup: CatchupType::from_str(&catchup_str),
                    catchup_source: r.get(10)?,
                    catchup_days: days.max(0) as u32,
                    is_favorite: fav_int != 0,
                    sort_order: r.get(13)?,
                })
            })
            .map_err(|e| format!("Query channels failed: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Collect channels failed: {e}"))
    }

    pub fn set_favorite(&self, channel_id: i64, channel_url: &str, fav: bool) -> Result<(), String> {
        if fav {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO favorites (channel_url) VALUES (?1)",
                    params![channel_url],
                )
                .map_err(|e| format!("Insert favorite failed: {e}"))?;
        } else {
            self.conn
                .execute("DELETE FROM favorites WHERE channel_url = ?1", params![channel_url])
                .map_err(|e| format!("Delete favorite failed: {e}"))?;
        }
        self.conn
            .execute(
                "UPDATE channels SET is_favorite = ?1 WHERE id = ?2",
                params![if fav { 1 } else { 0 }, channel_id],
            )
            .map_err(|e| format!("Update channel favorite failed: {e}"))?;
        Ok(())
    }

    pub fn load_hidden_groups(&self) -> Result<HashSet<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT group_title FROM hidden_groups")
            .map_err(|e| format!("Prepare hidden_groups failed: {e}"))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| format!("Query hidden_groups failed: {e}"))?;
        rows.collect::<Result<HashSet<_>, _>>()
            .map_err(|e| format!("Collect hidden_groups failed: {e}"))
    }

    pub fn set_group_hidden(&self, group: &str, hidden: bool) -> Result<(), String> {
        if hidden {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO hidden_groups (group_title) VALUES (?1)",
                    params![group],
                )
                .map_err(|e| format!("Hide group failed: {e}"))?;
        } else {
            self.conn
                .execute("DELETE FROM hidden_groups WHERE group_title = ?1", params![group])
                .map_err(|e| format!("Unhide group failed: {e}"))?;
        }
        Ok(())
    }

    /// Queries EPG programmes overlapping `[start_ts, end_ts]` in a single SQLite query
    /// for all channels (or a filtered list), keeping RAM minimal and avoiding N+1 queries.
    pub fn get_epg_window(
        &self,
        _tvg_ids: &[String],
        start_ts: i64,
        end_ts: i64,
    ) -> Result<HashMap<String, Vec<EpgProgram>>, String> {
        let mut map: HashMap<String, Vec<EpgProgram>> = HashMap::new();
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, channel_tvg_id, title, description, category, start_ts, end_ts
                 FROM epg_programs
                 WHERE end_ts > ?1 AND start_ts < ?2
                 ORDER BY channel_tvg_id, start_ts",
            )
            .map_err(|e| format!("Prepare get_epg_window failed: {e}"))?;

        let rows = stmt
            .query_map(params![start_ts, end_ts], |r| {
                Ok(EpgProgram {
                    id: r.get(0)?,
                    channel_tvg_id: r.get(1)?,
                    title: r.get(2)?,
                    description: r.get(3)?,
                    category: r.get(4)?,
                    start_ts: r.get(5)?,
                    end_ts: r.get(6)?,
                })
            })
            .map_err(|e| format!("Query EPG window failed: {e}"))?;

        for row in rows {
            let p = row.map_err(|e| format!("Read EPG row failed: {e}"))?;
            map.entry(p.channel_tvg_id.clone()).or_default().push(p);
        }
        Ok(map)
    }

    /// Queries EPG programmes for a single channel across `[start_ts, end_ts]`.
    pub fn get_epg_for_channel(&self, tvg_id: &str, start_ts: i64, end_ts: i64) -> Result<Vec<EpgProgram>, String> {
        if tvg_id.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, channel_tvg_id, title, description, category, start_ts, end_ts
                 FROM epg_programs
                 WHERE channel_tvg_id = ?1 AND end_ts > ?2 AND start_ts < ?3
                 ORDER BY start_ts",
            )
            .map_err(|e| format!("Prepare get_epg_for_channel failed: {e}"))?;
        let rows = stmt
            .query_map(params![tvg_id, start_ts, end_ts], |r| {
                Ok(EpgProgram {
                    id: r.get(0)?,
                    channel_tvg_id: r.get(1)?,
                    title: r.get(2)?,
                    description: r.get(3)?,
                    category: r.get(4)?,
                    start_ts: r.get(5)?,
                    end_ts: r.get(6)?,
                })
            })
            .map_err(|e| format!("Query get_epg_for_channel failed: {e}"))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Collect get_epg_for_channel failed: {e}"))
    }

    /// (lists, channels) — numbers only, for the problem report.
    pub fn counts(&self) -> (i64, i64) {
        let n = |sql: &str| self.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        (n("SELECT COUNT(*) FROM sources"), n("SELECT COUNT(*) FROM channels"))
    }

    /// Names of all lists and channels: the problem report cuts them out of the text.
    pub fn all_names(&self) -> Vec<String> {
        let mut v = Vec::new();
        for sql in ["SELECT name FROM sources", "SELECT DISTINCT name FROM channels"] {
            if let Ok(mut stmt) = self.conn.prepare(sql)
                && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
            {
                v.extend(rows.flatten());
            }
        }
        v
    }

    pub fn load_settings(&self) -> AppSettings {
        let mut s = AppSettings::default();
        if let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM settings")
            && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for row in rows.flatten() {
                match row.0.as_str() {
                    "last_channel_id" => s.last_channel_id = row.1.parse().ok(),
                    "volume" => {
                        if let Ok(v) = row.1.parse() {
                            s.volume = v;
                        }
                    }
                    "muted" => s.muted = row.1 == "true",
                    "timeshift_max_mb" => {
                        if let Ok(v) = row.1.parse() {
                            s.timeshift_max_mb = v;
                        }
                    }
                    "hwdec" => s.hwdec = row.1,
                    "auto_refresh_hours" => {
                        if let Ok(v) = row.1.parse() {
                            s.auto_refresh_hours = v;
                        }
                    }
                    "reserve_minutes" => {
                        // Only the presets are accepted: the file can be edited by hand.
                        if let Ok(v) = row.1.parse::<u32>()
                            && crate::reserve::PRESETS.contains(&v)
                        {
                            s.reserve_minutes = v;
                        }
                    }
                    "show_osd_on_switch" => s.show_osd_on_switch = row.1 != "false",
                    "ui_scale" => {
                        if let Ok(v) = row.1.parse::<f32>()
                            && (1.0..=2.0).contains(&v)
                        {
                            s.ui_scale = v;
                        }
                    }
                    "keep_panel" => s.keep_panel = row.1 == "true",
                    "reduce_motion" => s.reduce_motion = row.1 == "true",
                    _ => {}
                }
            }
        }
        s
    }

    /// Adds one counted viewing; returns its row so the watched seconds can be updated later.
    pub fn log_watch(&self, url: &str, ts: i64, hour: i64, secs: i64) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO watch_log (channel_url, ts, hour, secs) VALUES (?1, ?2, ?3, ?4)",
                params![url, ts, hour, secs],
            )
            .map_err(|e| format!("Log watch failed: {e}"))?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_watch_secs(&self, row: i64, secs: i64) {
        let _ = self
            .conn
            .execute("UPDATE watch_log SET secs = ?1 WHERE rowid = ?2", params![secs, row]);
    }

    pub fn load_watch_log(&self, since_ts: i64) -> Vec<(String, i64, i64, i64)> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT channel_url, ts, hour, secs FROM watch_log WHERE ts >= ?1")
        else {
            return Vec::new();
        };
        stmt.query_map(params![since_ts], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn clear_watch_log(&self) -> Result<(), String> {
        self.conn
            .execute_batch("DELETE FROM watch_log; DELETE FROM resume_pos;")
            .map_err(|e| format!("Clear watch log failed: {e}"))
    }

    pub fn prune_watch_log(&self, before_ts: i64) {
        let _ = self
            .conn
            .execute("DELETE FROM watch_log WHERE ts < ?1", params![before_ts]);
        let _ = self
            .conn
            .execute("DELETE FROM resume_pos WHERE updated_ts < ?1", params![before_ts]);
    }

    pub fn save_resume(&self, e: &ResumeEntry) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO resume_pos (channel_url, prog_start, prog_end, title, pos_secs, updated_ts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(channel_url, prog_start) DO UPDATE SET
                    pos_secs = excluded.pos_secs, updated_ts = excluded.updated_ts",
                params![
                    e.channel_url,
                    e.prog_start,
                    e.prog_end,
                    e.title,
                    e.pos_secs,
                    e.updated_ts
                ],
            )
            .map_err(|err| format!("Save resume failed: {err}"))?;
        Ok(())
    }

    pub fn delete_resume(&self, url: &str, prog_start: i64) {
        let _ = self.conn.execute(
            "DELETE FROM resume_pos WHERE channel_url = ?1 AND prog_start = ?2",
            params![url, prog_start],
        );
    }

    /// Latest unfinished archive programmes, newest first.
    pub fn load_resume(&self, limit: usize) -> Vec<ResumeEntry> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT channel_url, prog_start, prog_end, title, pos_secs, updated_ts
             FROM resume_pos ORDER BY updated_ts DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit as i64], |r| {
            Ok(ResumeEntry {
                channel_url: r.get(0)?,
                prog_start: r.get(1)?,
                prog_end: r.get(2)?,
                title: r.get(3)?,
                pos_secs: r.get(4)?,
                updated_ts: r.get(5)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// Reads one boolean setting; `default` when it was never saved.
    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| {
                r.get::<_, String>(0)
            })
            .map(|v| v == "true")
            .unwrap_or(default)
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .ok()
    }

    /// Everything a person typed in (not the channels or the guide, a refresh brings those back):
    /// (name, playlist address, guide address) of the lists, favorite channel addresses, settings.
    pub fn export_user_data(&self) -> Result<UserData, String> {
        let sources = self
            .list_sources()?
            .into_iter()
            .map(|s| (s.name, s.m3u_location, s.xmltv_location))
            .collect();
        let col = |sql: &str| -> Result<Vec<String>, String> {
            let mut st = self.conn.prepare(sql).map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
            rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
        };
        let favorites = col("SELECT channel_url FROM favorites ORDER BY rowid")?;
        let mut st = self
            .conn
            .prepare("SELECT key, value FROM settings WHERE key NOT IN ('last_channel_id', 'db_recovered', 'active_catalog')")
            .map_err(|e| e.to_string())?;
        let settings = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .and_then(|rows| rows.collect::<Result<_, _>>())
            .map_err(|e| e.to_string())?;
        Ok(UserData {
            sources,
            favorites,
            settings,
        })
    }

    /// Puts saved user data into a database that has none (after it was damaged and replaced).
    /// Lists get `updated_at = 0`, so the background refresh loads their channels at once.
    pub fn import_user_data(&mut self, d: &UserData) -> Result<(), String> {
        for (name, m3u, xml) in &d.sources {
            self.upsert_source(name, m3u, xml, 0)?;
        }
        for url in &d.favorites {
            self.conn
                .execute(
                    "INSERT OR IGNORE INTO favorites (channel_url) VALUES (?1)",
                    params![url],
                )
                .map_err(|e| e.to_string())?;
        }
        for (k, v) in &d.settings {
            self.save_setting(k, v)?;
        }
        Ok(())
    }

    pub fn save_setting(&self, key: &str, value: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(|e| format!("Save setting failed: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn osd_on_switch_setting_defaults_to_on_and_survives_a_reload() {
        let db = Database::open_in_memory().unwrap();
        assert!(db.load_settings().show_osd_on_switch);
        db.save_setting("show_osd_on_switch", "false").unwrap();
        assert!(!db.load_settings().show_osd_on_switch);
        db.save_setting("show_osd_on_switch", "true").unwrap();
        assert!(db.load_settings().show_osd_on_switch);
    }

    #[test]
    fn test_atomic_m3u_import_preserves_old_on_failure() {
        let mut db = Database::open_in_memory().unwrap();
        let sid = db.upsert_source("Test", "local://1", "", 100).unwrap();

        let valid_m3u = "#EXTM3U\n#EXTINF:-1 group-title=\"News\",Channel 1\nhttp://a/1.m3u8\n";
        let (n, _) = db.import_m3u_atomic(sid, Cursor::new(valid_m3u)).unwrap();
        assert_eq!(n, 1);

        // Favorite the channel
        let chs = db.load_channels(None).unwrap();
        db.set_favorite(chs[0].id, &chs[0].url, true).unwrap();

        // Broken/empty M3U must fail and preserve existing channel + favorite
        let empty_m3u = "#EXTM3U\n";
        assert!(db.import_m3u_atomic(sid, Cursor::new(empty_m3u)).is_err());
        let after_fail = db.load_channels(None).unwrap();
        assert_eq!(after_fail.len(), 1);
        assert!(after_fail[0].is_favorite);
    }

    #[test]
    fn test_watch_log_and_resume_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let row = db.log_watch("u1", 1000, 20, 120).unwrap();
        db.log_watch("u1", 50, 8, 120).unwrap();
        db.update_watch_secs(row, 777);
        assert_eq!(db.load_watch_log(500)[0].3, 777);
        assert_eq!(db.load_watch_log(500).len(), 1);
        db.prune_watch_log(2000);
        assert!(db.load_watch_log(0).is_empty());

        let e = ResumeEntry {
            channel_url: "u1".into(),
            prog_start: 10,
            prog_end: 99,
            title: "Show".into(),
            pos_secs: 600,
            updated_ts: 5,
        };
        db.save_resume(&e).unwrap();
        db.save_resume(&ResumeEntry {
            pos_secs: 700,
            ..e.clone()
        })
        .unwrap();
        let got = db.load_resume(5);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].pos_secs, 700);
        db.delete_resume("u1", 10);
        assert!(db.load_resume(5).is_empty());
        db.log_watch("u2", 1, 1, 120).unwrap();
        db.clear_watch_log().unwrap();
        assert!(db.load_watch_log(0).is_empty());
        assert!(db.flag("never_saved", true));
    }

    #[test]
    fn test_old_database_gets_catalog_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE sources (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
                m3u_location TEXT NOT NULL, xmltv_location TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL DEFAULT 0);
             CREATE TABLE epg_programs (id INTEGER PRIMARY KEY AUTOINCREMENT, channel_tvg_id TEXT NOT NULL,
                title TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', category TEXT NOT NULL DEFAULT '',
                start_ts INTEGER NOT NULL, end_ts INTEGER NOT NULL);
             INSERT INTO sources (name, m3u_location) VALUES ('old', 'http://x/p.m3u');",
        )
        .unwrap();
        let db = Database { conn };
        db.init_schema().unwrap();
        let src = db.list_sources().unwrap();
        assert_eq!(src.len(), 1);
        assert_eq!(src[0].kind, CatalogKind::Iptv);
    }

    #[test]
    fn test_catalogs_keep_their_own_channels_and_programmes() {
        let mut db = Database::open_in_memory().unwrap();
        let a = db.upsert_source("A", "http://a/p.m3u", "", 1).unwrap();
        let b = db.upsert_source("B", "http://b/p.m3u", "", 2).unwrap();
        let m3u_a = "#EXTM3U\n#EXTINF:-1 tvg-id=\"a1\",One\nhttp://a/1\n";
        let m3u_b = "#EXTM3U\n#EXTINF:-1 tvg-id=\"b1\",Two\nhttp://b/1\n#EXTINF:-1 tvg-id=\"b2\",Three\nhttp://b/2\n";
        db.import_m3u_atomic(a, Cursor::new(m3u_a)).unwrap();
        db.import_m3u_atomic(b, Cursor::new(m3u_b)).unwrap();
        assert_eq!(db.load_channels(Some(a)).unwrap().len(), 1);
        assert_eq!(db.load_channels(Some(b)).unwrap().len(), 2);
        assert_eq!(db.load_channels(None).unwrap().len(), 3);

        let xml = |ch: &str| {
            format!(
                r#"<tv><programme start="20991207100000 +0000" stop="20991207110000 +0000" channel="{ch}"><title>X</title></programme></tv>"#
            )
        };
        db.import_xmltv_atomic(a, Cursor::new(xml("a1"))).unwrap();
        db.import_xmltv_atomic(b, Cursor::new(xml("b1"))).unwrap();
        // loading catalog B's guide did not wipe catalog A's guide
        assert_eq!(db.get_epg_for_channel("a1", 0, i64::MAX).unwrap().len(), 1);
        db.delete_catalog(b).unwrap();
        assert_eq!(db.load_channels(None).unwrap().len(), 1);
        assert!(db.get_epg_for_channel("b1", 0, i64::MAX).unwrap().is_empty());
        assert_eq!(db.get_epg_for_channel("a1", 0, i64::MAX).unwrap().len(), 1);
        assert_eq!(db.list_sources().unwrap().len(), 1);
    }

    #[test]
    fn test_catalog_can_be_edited_and_clash_is_refused() {
        let db = Database::open_in_memory().unwrap();
        let mut db = db;
        let a = db.upsert_source("A", "http://a/p.m3u", "", 1).unwrap();
        let b = db.upsert_source("B", "http://b/p.m3u", "", 2).unwrap();
        db.update_source(a, "Home", "http://new/p.m3u", "http://new/g.xml")
            .unwrap();
        let src = db.list_sources().unwrap();
        let got = src.iter().find(|s| s.id == a).unwrap();
        assert_eq!(
            (
                got.name.as_str(),
                got.m3u_location.as_str(),
                got.xmltv_location.as_str()
            ),
            ("Home", "http://new/p.m3u", "http://new/g.xml")
        );
        // the same address as another catalog would silently merge two lists: refused
        assert!(db.update_source(b, "B", "http://new/p.m3u", "").is_err());
        // the old address is free again
        db.update_source(b, "B", "http://a/p.m3u", "").unwrap();
    }

    #[test]
    fn scale_and_comfort_settings_have_defaults_and_are_validated() {
        let db = Database::open_in_memory().unwrap();
        let s = db.load_settings();
        assert_eq!((s.ui_scale, s.keep_panel, s.reduce_motion), (1.0, false, false));
        db.save_setting("ui_scale", "1.35").unwrap();
        db.save_setting("keep_panel", "true").unwrap();
        db.save_setting("reduce_motion", "true").unwrap();
        let s = db.load_settings();
        assert_eq!((s.ui_scale, s.keep_panel, s.reduce_motion), (1.35, true, true));
        db.save_setting("ui_scale", "9").unwrap(); // a hand-edited value out of range is ignored
        assert_eq!(db.load_settings().ui_scale, 1.0);
    }

    #[test]
    fn test_epg_window_and_cleanup() {
        // The importer drops programmes older than a week, so the dates follow the clock (a fixed date
        // made this test fail a week after it was written).
        let day = |back: i64, hour: u32| {
            (chrono::Utc::now() - chrono::Duration::days(back))
                .format(&format!("%Y%m%d{hour:02}0000 +0000"))
                .to_string()
        };
        let mut db = Database::open_in_memory().unwrap();
        let xml = format!(
            r#"<tv>
          <programme start="{}" stop="{}" channel="ch1"><title>Old</title></programme>
          <programme start="{}" stop="{}" channel="ch1"><title>Current</title></programme>
        </tv>"#,
            day(4, 10),
            day(4, 11),
            day(1, 10),
            day(1, 11)
        );
        let count = db.import_xmltv_atomic(0, Cursor::new(xml)).unwrap();
        assert_eq!(count, 2);

        let cutoff = crate::xmltv::parse_xmltv_time(&day(2, 0)).unwrap();
        let deleted = db.cleanup_old_epg(cutoff).unwrap();
        assert_eq!(deleted, 1);

        let start = crate::xmltv::parse_xmltv_time(&day(1, 9)).unwrap();
        let end = crate::xmltv::parse_xmltv_time(&day(1, 12)).unwrap();
        let win = db.get_epg_window(&["ch1".to_string()], start, end).unwrap();
        assert_eq!(win["ch1"].len(), 1);
        assert_eq!(win["ch1"][0].title, "Current");
    }

    #[test]
    fn damaged_file_is_moved_aside_and_a_fresh_database_opens() {
        let dir = std::env::temp_dir().join(format!("iptivi-recover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("iptivi.db");
        std::fs::write(
            &path,
            b"this is not an sqlite file, just eighty bytes of text......................",
        )
        .unwrap();
        let (db, moved) = Database::open_or_recover(&path).unwrap();
        assert!(!db.is_temporary());
        assert!(moved.is_some_and(|m| dir.join(m).exists()));
        assert!(db.reopen().is_ok());
        // a healthy file is left alone
        drop(db);
        let (_, moved2) = Database::open_or_recover(&path).unwrap();
        assert!(moved2.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
