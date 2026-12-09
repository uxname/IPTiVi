//! "Сохранить отчёт о проблеме": the button in the settings, the facts that go into the file and the
//! background thread that writes it. What may be written is decided in `crate::report`.

use super::*;
use crate::report;

/// What the card shows after the button was pressed (None: not pressed yet).
pub(super) type ReportResult = Result<PathBuf, String>;

fn yes_no(b: bool) -> &'static str {
    if b { "да" } else { "нет" }
}

fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "неизвестно".to_string())
}

impl IptiviApp {
    /// Plain words and numbers about the program and the computer. No addresses, no titles.
    fn report_facts(&self) -> Vec<(String, String)> {
        let mut f: Vec<(String, String)> = vec![
            ("Версия программы".into(), env!("CARGO_PKG_VERSION").into()),
            (
                "Запуск".into(),
                std::env::var_os("APPIMAGE")
                    .and_then(|p| {
                        PathBuf::from(p)
                            .file_name()
                            .map(|n| format!("AppImage {}", n.to_string_lossy()))
                    })
                    .unwrap_or_else(|| "обычный (не AppImage)".into()),
            ),
            ("Система".into(), os_name()),
            (
                "Ядро".into(),
                std::fs::read_to_string("/proc/sys/kernel/osrelease")
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            ),
            (
                "Сеанс".into(),
                format!(
                    "{} (DISPLAY: {}, WAYLAND_DISPLAY при запуске: {})",
                    std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "неизвестно".into()),
                    yes_no(std::env::var_os("DISPLAY").is_some()),
                    yes_no(std::env::var_os("WAYLAND_DISPLAY").is_some()),
                ),
            ),
        ];
        if let Some(m) = &self.mpv {
            f.extend(m.diag());
        }
        f.push((
            "Режим картинки".into(),
            if self.hwdec_mode == "no" {
                "экономный".into()
            } else {
                "обычный".into()
            },
        ));
        f.push((
            "Окно".into(),
            format!(
                "{:.0}x{:.0}, масштаб {:.2}, полный экран: {}",
                self.last_win_w,
                self.last_win_h,
                self.ui_k,
                yes_no(self.fullscreen)
            ),
        ));
        f.push((
            "Автообновление списка, часов".into(),
            self.auto_refresh_hours.to_string(),
        ));
        if let Some(m) = &self.mpv {
            let free = crate::housekeeping::free_bytes(&crate::housekeeping::timeshift_dir());
            f.push((
                "Память паузы, МиБ / свободно на диске, ГиБ".into(),
                format!(
                    "{} / {}",
                    crate::housekeeping::pause_cap_mb(m.timeshift_max_mb(), free),
                    free.map_or("?".to_string(), |b| format!("{:.1}", b as f64 / (1u64 << 30) as f64))
                ),
            ));
        }
        let (lists, channels) = self.db.lock().map(|g| g.counts()).unwrap_or((0, 0));
        let db_size = std::fs::metadata(crate::default_db_path())
            .map(|m| m.len())
            .unwrap_or(0);
        f.push((
            "База".into(),
            format!(
                "списков: {lists}, каналов: {channels}, файл: {:.1} МиБ",
                db_size as f64 / (1u64 << 20) as f64
            ),
        ));
        f.push((
            "Просмотр сейчас".into(),
            format!(
                "архив: {}, пауза: {}, буферизация: {}, обрыв потока: {}, нет интернета: {}",
                yes_no(self.is_playing_archive),
                yes_no(self.paused),
                self.buffering_since
                    .map_or("нет".to_string(), |t| format!("идёт {} с", t.elapsed().as_secs())),
                yes_no(self.last_reconnecting),
                yes_no(self.offline),
            ),
        ));
        f
    }

    /// Button pressed: facts are taken here (they live in the window), the rest is done in a thread.
    pub(super) fn start_report(&mut self) {
        if self.report_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        self.report_result = None;
        let facts = self.report_facts();
        let db = Arc::clone(&self.db);
        let slot = Arc::clone(&self.report_slot);
        let busy = Arc::clone(&self.report_busy);
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let names = db.lock().map(|g| g.all_names()).unwrap_or_default();
                let log = report::tail_lines(&report::log_files(), 500);
                let now = Local::now();
                let text = report::build_text(&facts, &log, &names, &now.format("%Y-%m-%d %H:%M:%S").to_string());
                report::write_report(&report::report_dir(), &now.format("%Y%m%d-%H%M").to_string(), &text)
            }))
            .unwrap_or_else(|_| Err("Не получилось создать отчёт. Попробуйте ещё раз".to_string()));
            if let Ok(mut s) = slot.lock() {
                *s = Some(res);
            }
            busy.store(false, Ordering::SeqCst);
        });
    }

    /// Picks up the finished report (called every tick). True when the card must be redrawn.
    pub(super) fn poll_report(&mut self) -> bool {
        let opened = self.open_slot.lock().ok().and_then(|mut s| s.take());
        let mut changed = opened.is_some();
        if opened.is_some() {
            self.open_note = opened;
        }
        if let Some(r) = self.report_slot.lock().ok().and_then(|mut s| s.take()) {
            self.report_result = Some(r);
            self.open_note = None;
            changed = true;
        }
        changed
    }

    /// Opens the folder of the saved file in the file manager (if the system has one).
    fn open_report_folder(&mut self) {
        let Some(Ok(path)) = &self.report_result else { return };
        let Some(dir) = path.parent().map(PathBuf::from) else {
            return;
        };
        self.open_note = Some((true, "Открываем папку…".to_string()));
        let slot = Arc::clone(&self.open_slot);
        std::thread::spawn(move || {
            let note = if crate::extproc::open_path(&dir) {
                (true, "Папка открыта".to_string())
            } else {
                crate::logger::log_warn("Could not open the report folder with any opener");
                (
                    false,
                    format!(
                        "Не удалось открыть папку. Откройте папку «Документы» вручную: {}",
                        dir.display()
                    ),
                )
            };
            if let Ok(mut s) = slot.lock() {
                *s = Some(note);
            }
        });
    }

    /// The part of the "Помощь" card with the button and its answer.
    pub(super) fn report_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        let busy = self.report_busy.load(Ordering::SeqCst);
        div()
            .pt_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(crate::theme::TEXT))
                    .child("Что-то не работает?"),
            )
            .child(div().text_base().text_color(rgb(HINT)).child(
                "IPTiVi сохранит в папку «Документы» один файл: журнал работы, версию и сведения о системе. \
                 Ссылки, пароли и названия списков и каналов в него не попадают. Файл можно открыть и посмотреть \
                 перед отправкой разработчику.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(big_btn(
                        if busy {
                            "Собираем отчёт…"
                        } else {
                            "Сохранить отчёт о проблеме"
                        },
                        !busy,
                        cx.listener(|this, _, _, cx| {
                            this.start_report();
                            cx.notify();
                        }),
                    ))
                    .when(matches!(self.report_result, Some(Ok(_))), |d| {
                        d.child(big_btn(
                            "Открыть папку",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.open_report_folder();
                                cx.notify();
                            }),
                        ))
                    }),
            )
            .when_some(self.report_result.clone(), |d, r| match r {
                Ok(p) => d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_lg()
                        .text_color(rgb(crate::theme::OK_TEXT))
                        .child(format!(
                            "Отчёт сохранён: {}. Отправьте этот файл разработчику.",
                            p.display()
                        )),
                ),
                Err(e) => d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_lg()
                        .text_color(rgb(crate::theme::ERROR_TEXT))
                        .child(e),
                ),
            })
            .when_some(self.open_note.clone(), |d, (ok, text)| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_lg()
                        .text_color(if ok {
                            rgb(crate::theme::OK_TEXT)
                        } else {
                            rgb(crate::theme::ERROR_TEXT)
                        })
                        .child(text),
                )
            })
    }
}
