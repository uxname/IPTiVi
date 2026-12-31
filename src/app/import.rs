use super::*;

/// Frees memory that glibc keeps after big imports (matters on small machines).
pub(crate) fn release_free_memory() {
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Opens a file or http(s) URL. Network errors are retried a few times; a download
/// may last as long as it keeps making progress (no total time limit, only a stall limit).
/// Most bytes (after gzip) read from one playlist / guide source. Real lists are tens of MB;
/// the limits keep a broken or hostile source from filling memory or the disk.
pub(crate) const MAX_M3U_BYTES: u64 = 128 * 1024 * 1024;

pub(crate) const MAX_XMLTV_BYTES: u64 = 512 * 1024 * 1024;

/// Fails (does not just end) when more than `left` bytes are read: a cut-off list must never
/// be taken for a smaller complete one.
struct LimitedRead<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for LimitedRead<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(out)?;
        if n as u64 > self.left {
            return Err(std::io::Error::other("список слишком большой"));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Plain words for the screen; the technical reason goes to the log.
pub(crate) const CONNECT_ERROR: &str = "Не удалось связаться с сервером. Проверьте интернет и ссылку";
pub(crate) const FILE_ERROR: &str = "Не удалось открыть файл. Проверьте, что он на месте";
const LOAD_FAILED: &str = "Список не загрузился. Нажмите «Попробовать снова»; прежний список сохранён";

/// What the viewer reads after a failed load: our own plain sentences stay, anything technical
/// (database or parser text, maybe with a link) is replaced by one sentence.
fn friendly_load_error(err: &str) -> &'static str {
    if err == CONNECT_ERROR {
        CONNECT_ERROR
    } else if err == FILE_ERROR {
        FILE_ERROR
    } else {
        LOAD_FAILED
    }
}

/// The sentence for the screen after a failed load; it always says the old list is kept.
fn load_error_message(err: &str) -> String {
    match friendly_load_error(err) {
        LOAD_FAILED => LOAD_FAILED.to_string(),
        shown => format!("{shown}. Прежний список сохранён"),
    }
}

pub(crate) fn open_location_reader(loc: &str, max_bytes: u64) -> Result<Box<dyn BufRead + Send>, String> {
    let raw_reader: Box<dyn Read + Send> = if loc.starts_with("http://") || loc.starts_with("https://") {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(crate::net::tls())
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut last_err = String::new();
        let mut resp = None;
        for attempt in 0..3u64 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_secs(2 * attempt));
            }
            match agent.get(loc).call() {
                Ok(r) => {
                    resp = Some(r);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        // The details go to the log only (the address carries the provider's secret key).
        let resp = resp.ok_or_else(|| {
            logger::log_error(&format!("No answer from {}: {last_err}", logger::redact_url(loc)));
            CONNECT_ERROR.to_string()
        })?;
        Box::new(resp.into_body().into_reader())
    } else {
        let file = File::open(PathBuf::from(loc)).map_err(|e| {
            logger::log_error(&format!("File open failed: {e}"));
            FILE_ERROR.to_string()
        })?;
        Box::new(file)
    };

    let mut buf = BufReader::with_capacity(64 * 1024, raw_reader);
    let is_gzip = buf
        .fill_buf()
        .map(|b| b.len() >= 2 && b[0] == 0x1f && b[1] == 0x8b)
        .unwrap_or(false)
        || loc.ends_with(".gz");

    // The limit counts what is read AFTER unpacking, so a small gzip bomb is stopped too.
    if is_gzip {
        Ok(Box::new(BufReader::with_capacity(
            64 * 1024,
            LimitedRead {
                inner: GzDecoder::new(buf),
                left: max_bytes,
            },
        )))
    } else {
        Ok(Box::new(BufReader::with_capacity(
            64 * 1024,
            LimitedRead {
                inner: buf,
                left: max_bytes,
            },
        )))
    }
}

impl IptiviApp {
    pub(super) fn start_import(&mut self) {
        let m3u_loc = self.m3u_input.trim().to_string();
        let xml_loc = self.xmltv_input.trim().to_string();
        if m3u_loc.is_empty() && xml_loc.is_empty() {
            self.settings_notice = Some("Вставьте ссылку на список".to_string());
            return;
        }
        let acceptable = |loc: &str| {
            loc.is_empty() || crate::phone_setup::valid_location(loc) || std::path::Path::new(loc).is_file()
        };
        if !acceptable(&m3u_loc) || !acceptable(&xml_loc) {
            self.settings_notice = Some("Это не похоже на ссылку. Вставьте ссылку, которую дал провайдер".to_string());
            return;
        }
        let editing = self.editing_catalog;
        // Adding the same link again would silently rename the existing list.
        if editing.is_none() && !m3u_loc.is_empty() && self.sources.iter().any(|s| s.m3u_location == m3u_loc) {
            self.settings_notice =
                Some("Такой список уже добавлен. Чтобы поменять его, нажмите «Изменить» рядом с ним".to_string());
            return;
        }
        let name = {
            let typed = self.catalog_name_input.trim();
            if !typed.is_empty() {
                typed.to_string()
            } else {
                let taken: Vec<String> = self
                    .sources
                    .iter()
                    .filter(|s| Some(s.id) != editing)
                    .map(|s| s.name.clone())
                    .collect();
                catalog_view::unique_name(&catalog_view::catalog_name_from_location(&m3u_loc), &taken)
            }
        };
        self.settings_notice = None;
        self.import_manual = true;
        if self
            .import_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            self.status_msg = "Список уже загружается".to_string();
            return;
        }
        self.status_msg = "Список загружается".to_string();
        self.import_started = Some(std::time::Instant::now());
        self.import_stage.store(0, Ordering::Relaxed);
        let stage = Arc::clone(&self.import_stage);
        let db = Arc::clone(&self.db);
        let result_slot = Arc::clone(&self.import_result);
        let in_progress = Arc::clone(&self.import_in_progress);

        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<String, String> {
                let mut msg_parts = Vec::new();
                let mut auto_epg: Option<String> = None;

                // Own connection: the UI-thread connection stays free during the download.
                let mut idb = db.lock().map_err(|_| "DB lock error".to_string())?.reopen()?;

                let mut import_sid = 0i64;
                if !m3u_loc.is_empty() {
                    let reader = open_location_reader(&m3u_loc, MAX_M3U_BYTES)?;
                    // Editing: the new link is saved only now that it answered, so a typo
                    // never replaces a working link.
                    if let Some(id) = editing {
                        idb.update_source(id, &name, &m3u_loc, &xml_loc)?;
                    }
                    let sid = idb.upsert_source(&name, &m3u_loc, &xml_loc, Self::now_ts())?;
                    import_sid = sid;
                    let (count, epg_hdr) = idb.import_m3u_atomic(sid, reader)?;
                    auto_epg = epg_hdr;
                    msg_parts.push(format!("Добавлено каналов: {count}"));
                }

                let effective_xml = if !xml_loc.is_empty() { Some(xml_loc) } else { auto_epg };
                if let Some(epg) = effective_xml {
                    stage.store(1, Ordering::Relaxed);
                    let reader = open_location_reader(&epg, MAX_XMLTV_BYTES)?;
                    let _programmes = idb.import_xmltv_atomic(import_sid, reader)?;
                    msg_parts.push("Телепрограмма загружена".to_string());
                }

                Ok(format!("{}.", msg_parts.join(". ")))
            }))
            .unwrap_or_else(|_| Err(LOAD_FAILED.to_string()));
            release_free_memory();

            if let Err(ref e) = res {
                logger::log_error(&format!("Import failed: {e}"));
            } else if let Ok(ref msg) = res {
                logger::log_info(msg);
            }

            in_progress.store(false, Ordering::SeqCst);
            if let Ok(mut slot) = result_slot.lock() {
                *slot = Some(res);
            }
        });
    }

    pub(super) fn poll_import_result(&mut self) -> bool {
        let taken = self.import_result.lock().ok().and_then(|mut slot| slot.take());
        let Some(res) = taken else {
            return false;
        };
        match res {
            Ok(msg) => {
                let manual = std::mem::take(&mut self.import_manual);
                self.status_msg = msg;
                if let Ok(guard) = self.db.lock() {
                    self.sources = guard.list_sources().unwrap_or_default();
                }
                if let Some((pid, _)) = self.pending_delete {
                    self.sources.retain(|s| s.id != pid);
                }
                // Only the viewer's own load switches the catalog and goes to the dashboard;
                // an automatic refresh must not move anybody away from what they are doing.
                let loaded = self.m3u_input.trim().to_string();
                let target = manual
                    .then(|| {
                        self.sources
                            .iter()
                            .find(|s| !loaded.is_empty() && s.m3u_location == loaded)
                            .map(|s| s.id)
                    })
                    .flatten();
                let on_phone = self.active_view == ActiveView::Phone;
                match target {
                    Some(id) if self.active_catalog != Some(id) => self.set_active_catalog(id),
                    _ => self.reload_channels(),
                }
                // The phone screen stays: it shows "Список добавлен" and its own "Готово" button.
                if on_phone {
                    self.active_view = ActiveView::Phone;
                } else if manual && self.active_view == ActiveView::Settings {
                    self.open_home();
                } else if self.active_view == ActiveView::Home {
                    self.rebuild_home();
                }
                // A refresh in the background is silent: nobody asked for it, so no "Готово" banner.
                if manual || on_phone {
                    self.home_notice = Some(format!("{IMPORT_OK} {}", self.status_msg));
                    self.settings_notice = Some(self.status_msg.clone());
                }
                if manual {
                    self.add_form_open = false;
                    // The form must not keep the old link: it contains the secret key.
                    self.editing_catalog = None;
                    self.catalog_name_input.clear();
                    self.m3u_input.clear();
                    self.xmltv_input.clear();
                }
            }
            Err(err) => {
                let manual = std::mem::take(&mut self.import_manual);
                logger::log_error(&format!("Import shown as failed: {err}"));
                self.status_msg = load_error_message(&err);
                // A failed background refresh is not shown: the old list works and the next try is automatic.
                if manual || self.active_view == ActiveView::Phone {
                    self.home_notice = Some(self.status_msg.clone());
                    self.settings_notice = Some(self.status_msg.clone());
                }
            }
        }
        true
    }

    /// Runs periodic EPG cleanup (every 6h on a background thread) and checks
    /// if any playlist source is due for auto-refresh (guarded against concurrent runs).
    pub(super) fn maybe_run_maintenance(&mut self) {
        let now = Self::now_ts();
        if now - self.last_maintenance_ts < 60 {
            return;
        }
        self.last_maintenance_ts = now;
        self.refresh_care_note(now);

        if now - self.last_cleanup_ts >= 6 * 3600 && now > 7 * 86_400 {
            self.last_cleanup_ts = now;
            let db = Arc::clone(&self.db);
            std::thread::spawn(move || {
                // Own connection: the interface keeps the shared one free while old entries are deleted.
                let own = db.lock().ok().and_then(|g| g.reopen().ok());
                if let Some(own) = own {
                    let _ = own.cleanup_old_epg(now - 7 * 86_400);
                }
            });
        }

        if self.auto_refresh_hours == 0 || self.import_in_progress.load(Ordering::SeqCst) {
            return;
        }
        // After a failed attempt (bad internet) wait 15 minutes instead of retrying every minute.
        if now - self.last_auto_refresh_try < 900 {
            return;
        }
        let interval_secs = (self.auto_refresh_hours as i64) * 3600;
        let due_source = self
            .sources
            .iter()
            // A clock that was far in the future once must not stop refreshing for good.
            .find(|s| now - s.updated_at >= interval_secs || s.updated_at > now + 86_400)
            .cloned();

        if let Some(src) = due_source {
            if self
                .import_in_progress
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return;
            }
            self.import_manual = false; // a refresh in the background shows no banner
            let db = Arc::clone(&self.db);
            let result_slot = Arc::clone(&self.import_result);
            let in_progress = Arc::clone(&self.import_in_progress);
            let m3u_loc = src.m3u_location.clone();
            let xml_loc = src.xmltv_location.clone();
            let src_name = src.name.clone();
            self.last_auto_refresh_try = now;
            logger::log_info(&format!("Auto-refreshing playlist: {}", logger::redact_url(&m3u_loc)));
            std::thread::spawn(move || {
                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<String, String> {
                    let mut idb = db.lock().map_err(|_| "DB lock error".to_string())?.reopen()?;
                    let reader = open_location_reader(&m3u_loc, MAX_M3U_BYTES)?;
                    let sid = idb.upsert_source(&src_name, &m3u_loc, &xml_loc, Self::now_ts())?;
                    let (count, auto_epg) = idb.import_m3u_atomic(sid, reader)?;
                    let effective_xml = if !xml_loc.is_empty() { Some(xml_loc) } else { auto_epg };
                    if let Some(epg) = effective_xml {
                        let r = open_location_reader(&epg, MAX_XMLTV_BYTES)?;
                        let _ = idb.import_xmltv_atomic(sid, r)?;
                    }
                    Ok(format!("Автообновление завершено (каналов: {count})"))
                }))
                .unwrap_or_else(|_| Err(LOAD_FAILED.to_string()));
                if let Err(ref e) = res {
                    logger::log_error(&format!("Auto-refresh failed: {e}"));
                }
                in_progress.store(false, Ordering::SeqCst);
                if let Ok(mut slot) = result_slot.lock() {
                    *slot = Some(res);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_errors_never_show_technical_text() {
        let raw = "Нет связи: http://tv.example.com/SECRET/list.m3u: connection refused";
        let shown = load_error_message(raw);
        assert_eq!(shown, LOAD_FAILED);
        assert!(!shown.contains("example.com") && !shown.contains("SECRET"));
        assert_eq!(
            load_error_message(CONNECT_ERROR),
            "Не удалось связаться с сервером. Проверьте интернет и ссылку. Прежний список сохранён"
        );
        assert!(load_error_message(FILE_ERROR).contains("файл"));
    }

    #[test]
    fn a_missing_file_gives_plain_words() {
        let err = match open_location_reader("/nonexistent/iptivi-test.m3u", 10) {
            Err(e) => e,
            Ok(_) => panic!("must fail"),
        };
        assert_eq!(err, FILE_ERROR);
    }

    #[test]
    fn source_limit_fails_instead_of_cutting() {
        use std::io::Read;
        let mut r = super::LimitedRead {
            inner: std::io::repeat(b'a'),
            left: 1000,
        };
        let mut sink = Vec::new();
        let err = r.read_to_end(&mut sink).unwrap_err();
        assert!(err.to_string().contains("слишком большой"));
        assert!(sink.len() <= 1000);
    }
}
