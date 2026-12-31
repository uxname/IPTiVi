//! Calm behaviour: undo instead of "are you sure", a check whether the internet is gone,
//! the first-run hint and a hidden mouse pointer while watching in full screen.

use super::*;
use crate::theme;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::AtomicU8;

/// How long "Отменить" stays on screen after a list is deleted.
const UNDO_SECS: i64 = 8;
/// Probe states in `IptiviApp.net_probe`.
const PROBE_IDLE: u8 = 0;
const PROBE_RUNNING: u8 = 1;
const PROBE_OK: u8 = 2;
const PROBE_FAIL: u8 = 3;

/// "host:port" of a stream address, for a quick reachability check of the provider.
pub(super) fn net_target(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let auth = rest.split(['/', '?', '#']).next()?;
    let host = auth.rsplit('@').next()?;
    if host.is_empty() {
        return None;
    }
    if host.contains(':') && !host.ends_with(']') {
        return Some(host.to_string());
    }
    Some(format!("{host}:{}", if scheme == "https" { 443 } else { 80 }))
}

/// True when the server of this address accepts a connection (a few seconds at most).
pub(super) fn reachable(url: &str) -> bool {
    net_target(url)
        .and_then(|t| t.to_socket_addrs().ok().and_then(|mut a| a.next()))
        .is_none_or(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok())
}

pub(super) fn new_probe() -> Arc<AtomicU8> {
    Arc::new(AtomicU8::new(PROBE_IDLE))
}

impl IptiviApp {
    // ---- Undo for deleting a list -------------------------------------------------------

    /// The list disappears at once; the real deletion happens after `UNDO_SECS` (or on exit).
    pub(super) fn request_delete_catalog(&mut self, id: i64) {
        self.commit_pending_delete();
        let Some(name) = self.sources.iter().find(|s| s.id == id).map(|s| s.name.clone()) else {
            return;
        };
        if self.editing_catalog == Some(id) {
            self.cancel_edit_catalog();
        }
        if self.active_catalog == Some(id) {
            self.cancel_archive_search();
            if let Some(m) = &self.mpv {
                m.stop();
            }
            self.selected_channel_id = None;
            self.prev_channel_id = None;
            self.watch_started = None;
            self.active_catalog = None;
            self.is_playing_archive = false;
            self.paused = false;
            self.pause_started_ts = None;
            self.paused_at_wall = None;
            self.archive_ctx = None;
            self.archive_start_ts = None;
        }
        self.pending_delete = Some((id, Self::now_ts() + UNDO_SECS));
        self.pending_delete_name = name;
        self.reload_channels();
        self.status_msg.clear();
    }

    /// Deletes for real what is waiting for the undo time to run out.
    pub(super) fn commit_pending_delete(&mut self) {
        let Some((id, _)) = self.pending_delete.take() else {
            return;
        };
        if let Ok(mut guard) = self.db.lock()
            && let Err(e) = guard.delete_catalog(id)
        {
            self.status_msg = e;
        }
    }

    pub(super) fn undo_delete(&mut self) {
        if self.pending_delete.take().is_some() {
            self.reload_channels();
            self.status_msg = "Список возвращён".to_string();
        }
    }

    /// Bottom pill "Список «…» удалён — Отменить". Not drawn over the video (it would be hidden).
    pub(super) fn undo_bar(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (_, until) = self.pending_delete?;
        if matches!(self.active_view, ActiveView::Player | ActiveView::EpgGrid) {
            return None;
        }
        let left = (until - Self::now_ts()).max(0);
        Some(
            div()
                .absolute()
                .bottom(self.u(32.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_5()
                        .pl_6()
                        .pr_2()
                        .py_2()
                        .rounded_full()
                        .bg(rgb(theme::RAISED))
                        .border_1()
                        .border_color(rgb(theme::LINE_CONTROL))
                        .child(
                            div()
                                .text_xl()
                                .text_color(rgb(theme::TEXT))
                                .child(format!("Список «{}» удалён", self.pending_delete_name)),
                        )
                        .child(big_btn(
                            format!("Отменить ({left})"),
                            true,
                            cx.listener(|this, _, _, cx| {
                                this.undo_delete();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    // ---- Is the internet gone? ----------------------------------------------------------

    /// Called every tick. While the picture is stuck, asks (in a thread) whether the provider's
    /// server answers at all: "no internet" and "this channel is dead" need different words.
    /// Returns true when the answer changed.
    pub(super) fn poll_net(&mut self) -> bool {
        let archive_lost = self.is_playing_archive && self.mpv.as_ref().is_some_and(|m| m.is_idle());
        let trouble = self.last_reconnecting || self.slow_wait() || archive_lost;
        match self.net_probe.load(Ordering::SeqCst) {
            PROBE_OK | PROBE_FAIL => {
                let failed = self.net_probe.swap(PROBE_IDLE, Ordering::SeqCst) == PROBE_FAIL;
                let changed = self.offline != failed;
                self.offline = failed;
                return changed;
            }
            PROBE_RUNNING => return false,
            _ => {}
        }
        if !trouble && !self.offline {
            return false;
        }
        if !trouble {
            // Healthy again: the banner goes away without asking anybody.
            self.offline = false;
            return true;
        }
        if self.last_net_check.elapsed() < Duration::from_secs(8) {
            return false;
        }
        let Some(target) = self.selected_channel().and_then(|c| net_target(&c.url)) else {
            return false;
        };
        self.last_net_check = std::time::Instant::now();
        self.net_probe.store(PROBE_RUNNING, Ordering::SeqCst);
        let probe = Arc::clone(&self.net_probe);
        std::thread::spawn(move || {
            let ok = target
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.next())
                .is_some_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(4)).is_ok());
            probe.store(if ok { PROBE_OK } else { PROBE_FAIL }, Ordering::SeqCst);
        });
        false
    }

    /// Checked once a minute. The words say what to do, in the order of what matters most.
    pub(super) fn refresh_care_note(&mut self, now: i64) {
        const LOW_DISK: u64 = 2 * 1024 * 1024 * 1024;
        let dir = dirs::data_local_dir().unwrap_or_default().join("iptivi");
        let newest = self.sources.iter().map(|s| s.updated_at).max().unwrap_or(0);
        self.care_note = if self.mpv.is_none() {
            Some("Видео не запустилось. Закройте программу и откройте снова".to_string())
        } else if crate::housekeeping::free_bytes(&dir).is_some_and(|f| f < LOW_DISK) {
            Some(
                "Мало места на диске: удалите ненужные файлы, иначе пауза и обновления перестанут работать".to_string(),
            )
        } else if self.auto_refresh_hours > 0 && newest > 0 && now - newest > 3 * 86_400 {
            Some(format!(
                "Список каналов не обновлялся уже {} дн. Проверьте интернет и ссылку в настройках",
                (now - newest) / 86_400
            ))
        } else {
            None
        };
    }

    /// One calm strip at the bottom of the screens without video; on the player the bottom line says it.
    pub(super) fn offline_bar(&self) -> Option<gpui::AnyElement> {
        if matches!(self.active_view, ActiveView::Player | ActiveView::EpgGrid) {
            return None;
        }
        // No internet is the bigger trouble: it is shown first; the care note takes the strip otherwise.
        let note = if self.offline {
            "Нет интернета. Программа сама повторит, как только связь появится".to_string()
        } else {
            self.care_note.clone()?
        };
        Some(
            div()
                .absolute()
                // Bottom, like the undo pill (above it when both show): on top it covered the screen title.
                .bottom(self.u(if self.pending_delete.is_some() { 104.0 } else { 32.0 }))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_6()
                        .py_2p5()
                        .rounded_full()
                        .bg(rgb(theme::RAISED))
                        .border_1()
                        .border_color(rgb(theme::PAUSE))
                        .when(self.offline, |d| {
                            d.child(self.spinner("offline-spinner", 20.0, rgb(theme::PAUSE)))
                        })
                        .child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::PAUSE))
                                .child(note),
                        ),
                )
                .into_any_element(),
        )
    }

    // ---- First-run hint -----------------------------------------------------------------

    pub(super) fn intro_visible(&self) -> bool {
        !self.intro_seen && self.active_view == ActiveView::Home && !self.sources.is_empty()
    }

    pub(super) fn dismiss_intro(&mut self) {
        self.intro_seen = true;
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting("intro_seen", "1");
        }
    }

    pub(super) fn intro_overlay(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let card = |title: &'static str, text: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .p_6()
                .rounded_2xl()
                .bg(rgb(theme::RAISED))
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_2xl().font_weight(gpui::FontWeight::BOLD).child(title))
                .child(div().text_lg().text_color(rgb(CAPTION)).child(text))
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(rgb(theme::BG))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, _| {})
            .child(
                div()
                    .w_full()
                    .max_w(self.u(1100.0))
                    .px_8()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_8()
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Как пользоваться"),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap_5()
                            .child(card(
                                "Выберите канал",
                                "Стрелки двигают выбор, Enter включает канал. Мышью просто нажмите на плитку.",
                            ))
                            .child(card(
                                "Перематывайте",
                                "В просмотре стрелки влево и вправо перематывают назад, если у канала есть архив.",
                            ))
                            .child(card(
                                "Смотрите программу",
                                "Клавиша G открывает телепрограмму: что идёт сейчас и что будет дальше.",
                            ))
                            .into_any_element(),
                    )
                    .child(big_btn(
                        "Понятно",
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.dismiss_intro();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    // ---- The panel that does not fade -------------------------------------------------------

    /// True while the panel must stay: the pointer is on it, a pause, or "Не прятать панель".
    pub(super) fn panel_held(&self) -> bool {
        self.keep_panel
            || self.bar_hovered
            || self.drawer_open
            || (self.paused && self.active_view == ActiveView::Player)
    }

    /// Every tick: a held panel keeps its fading time in the future (and with "Не прятать панель" it is
    /// always up). True when the screen must be redrawn.
    pub(super) fn keep_panel_alive(&mut self) -> bool {
        if let Some(m) = &self.mpv {
            m.set_blur_enabled(!self.reduce_motion);
        }
        let active = self.last_osd_mouse_at.elapsed() < Duration::from_secs(4)
            || self.last_key_at.elapsed() < Duration::from_secs(4);
        if self.osd_visible
            && active
            && self.active_view == ActiveView::Player
            && let Some(m) = &self.mpv
        {
            m.refresh_blur_snapshot(); // the blurred picture for the next switch is made while the controls are up
        }
        let soon = Self::now_ts() + OSD_MIN_SECS;
        if self.active_view == ActiveView::Player {
            self.osd_hide_at_ts = released_deadline(self.osd_hide_at_ts, self.panel_held(), soon);
        }
        if self.active_view != ActiveView::Player || !self.panel_held() {
            return false;
        }
        let was_visible = self.osd_visible;
        if !was_visible && self.keep_panel || self.osd_visible && self.osd_hide_at_ts.is_none_or(|t| t < soon) {
            self.osd_visible = true;
            self.osd_hide_at_ts = Some(soon);
        }
        was_visible != self.osd_visible
    }

    // ---- Hidden pointer in full screen ----------------------------------------------------

    /// Hide the pointer while the picture is alone on the screen; any movement shows the controls
    /// (that makes `osd_visible` true) and the pointer with them.
    pub(super) fn sync_cursor(&mut self) {
        let want = self.fullscreen
            && self.window_active
            && self.active_view == ActiveView::Player
            && !self.osd_visible
            && !self.drawer_open;
        if want != self.cursor_hidden
            && let Some(s) = &self.x11_surface
        {
            s.set_cursor_hidden(want);
            self.cursor_hidden = want;
        }
    }
}

/// A panel that is no longer held (list closed, pointer left it) hides after the usual wait, not after the long one.
fn released_deadline(hide_at: Option<i64>, held: bool, soon: i64) -> Option<i64> {
    match hide_at {
        Some(t) if !held && t > soon => Some(soon),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{net_target, released_deadline};

    #[test]
    fn a_released_panel_hides_after_the_usual_wait_but_a_held_one_keeps_its_time() {
        assert_eq!(released_deadline(Some(4000), false, 108), Some(108)); // long wait cut short
        assert_eq!(released_deadline(Some(4000), true, 108), Some(4000)); // still held
        assert_eq!(released_deadline(Some(50), false, 108), Some(50)); // already sooner
        assert_eq!(released_deadline(None, false, 108), None);
    }

    #[test]
    fn target_from_stream_address() {
        assert_eq!(net_target("http://a.tv/live/1.m3u8").as_deref(), Some("a.tv:80"));
        assert_eq!(net_target("https://u:p@a.tv:8443/x?y=1").as_deref(), Some("a.tv:8443"));
        assert_eq!(net_target("https://a.tv").as_deref(), Some("a.tv:443"));
        assert_eq!(net_target("rtmp-no-scheme"), None);
    }
}
