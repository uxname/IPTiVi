//! Keeps the screen from going dark or locking while a channel is on: asks the desktop over the session bus.
//! Two services are asked, because desktops split the work: `org.freedesktop.ScreenSaver` (the lock and the
//! screen saver: GNOME, KDE, XFCE) and `org.freedesktop.PowerManagement.Inhibit` (switching the screen off:
//! KDE's power manager). Asking both is what players such as VLC do. The desktop drops the requests by itself
//! when the program ends or crashes, because they belong to our bus connection.
//! The bus calls run in their own thread: a slow or missing service must never stop the picture or the interface.

use std::sync::mpsc::{Sender, channel};

/// (service, interface, paths where it may live; KDE and GNOME differ).
const TARGETS: [(&str, &str, [&str; 2]); 2] = [
    (
        "org.freedesktop.ScreenSaver",
        "org.freedesktop.ScreenSaver",
        ["/org/freedesktop/ScreenSaver", "/ScreenSaver"],
    ),
    (
        "org.freedesktop.PowerManagement.Inhibit",
        "org.freedesktop.PowerManagement.Inhibit",
        [
            "/org/freedesktop/PowerManagement/Inhibit",
            "/org/freedesktop/PowerManagement",
        ],
    ),
];

/// One accepted request: where it was made and the number the desktop gave to cancel it.
struct Held {
    service: &'static str,
    interface: &'static str,
    path: &'static str,
    cookie: u32,
}

pub struct ScreenLock {
    tx: Sender<bool>,
    asked: bool,
}

impl ScreenLock {
    pub fn new() -> Self {
        let (tx, rx) = channel::<bool>();
        std::thread::spawn(move || {
            let Ok(conn) = zbus::blocking::Connection::session() else {
                crate::logger::log_info("Screen lock: no session bus, the desktop settings decide");
                return;
            };
            let mut held: Vec<Held> = Vec::new();
            while let Ok(want) = rx.recv() {
                if want && held.is_empty() {
                    held = inhibit(&conn);
                    crate::logger::log_info(&format!(
                        "Screen lock: {} of {} desktop services accepted",
                        held.len(),
                        TARGETS.len()
                    ));
                } else if !want {
                    for h in held.drain(..) {
                        let _ = conn.call_method(Some(h.service), h.path, Some(h.interface), "UnInhibit", &(h.cookie,));
                    }
                }
            }
        });
        Self { tx, asked: false }
    }

    /// Cheap to call often: only a change of the wish goes to the thread.
    pub fn set(&mut self, want: bool) {
        if self.asked != want {
            self.asked = want;
            let _ = self.tx.send(want);
        }
    }
}

fn inhibit(conn: &zbus::blocking::Connection) -> Vec<Held> {
    TARGETS
        .iter()
        .filter_map(|&(service, interface, paths)| {
            paths.into_iter().find_map(|path| {
                let reply = conn
                    .call_method(
                        Some(service),
                        path,
                        Some(interface),
                        "Inhibit",
                        &("IPTiVi", "Идёт просмотр"),
                    )
                    .ok()?;
                let cookie: u32 = reply.body().deserialize().ok()?;
                Some(Held {
                    service,
                    interface,
                    path,
                    cookie,
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::ScreenLock;

    #[test]
    fn set_only_sends_changes() {
        let mut lock = ScreenLock::new();
        lock.set(false);
        assert!(!lock.asked);
        lock.set(true);
        lock.set(true);
        assert!(lock.asked);
    }
}
