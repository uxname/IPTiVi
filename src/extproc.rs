//! Starting other programs (file manager, `xdg-open`) from inside the AppImage.
//! `AppRun` points the loader at the libraries bundled in the AppImage (Debian 12); a desktop program
//! started with that environment loads the wrong libraries and dies silently. Children get the
//! environment the user had before `AppRun`.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Variables `AppRun` leaves for us: the loader path as it was, and the AppImage's own directory.
const ORIG_LD: &str = "IPTIVI_ORIG_LD_LIBRARY_PATH";
const APPDIR: &str = "IPTIVI_APPDIR";
/// Variables that `AppRun` points into the AppImage.
const OWN_DIR_VARS: [&str; 2] = ["SPA_PLUGIN_DIR", "PIPEWIRE_MODULE_DIR"];

/// What to change in the environment of a child: `(name, Some(value))` = set, `(name, None)` = remove.
/// Pure on purpose (tested): `vars` is a snapshot of our own environment.
pub fn child_env_changes(vars: &[(String, String)]) -> Vec<(String, Option<String>)> {
    let get = |k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let Some(appdir) = get(APPDIR).filter(|d| !d.is_empty()) else {
        return Vec::new(); // not started through our AppRun: nothing of ours in the environment
    };
    let mut out = Vec::new();
    // The loader path: the original one, or none at all when the user had none.
    out.push((
        "LD_LIBRARY_PATH".to_string(),
        get(ORIG_LD).filter(|v| !v.is_empty()).map(str::to_string),
    ));
    for k in OWN_DIR_VARS {
        if get(k).is_some_and(|v| v.starts_with(appdir)) {
            out.push((k.to_string(), None));
        }
    }
    out.push((ORIG_LD.to_string(), None));
    out.push((APPDIR.to_string(), None));
    out
}

/// A command for a program outside the AppImage: clean environment, no input/output.
pub fn command(program: &str) -> Command {
    let vars: Vec<(String, String)> = std::env::vars().collect();
    let mut c = Command::new(program);
    for (k, v) in child_env_changes(&vars) {
        match v {
            Some(v) => c.env(k, v),
            None => c.env_remove(k),
        };
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c
}

/// Waits for the child; a helper that keeps running after `limit` is a viewer that was opened (true).
fn started_ok(child: &mut Child, limit: Duration) -> bool {
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if t0.elapsed() >= limit => return true,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return false,
        }
    }
}

/// Opens a folder or file in the user's viewer: the first opener that works wins.
/// Blocks for a few seconds at most per opener: call it from a thread.
pub fn open_path(path: &Path) -> bool {
    let openers: [(&str, &[&str]); 4] = [
        ("xdg-open", &[]),
        ("gio", &["open"]),
        ("kde-open", &[]),
        ("gnome-open", &[]),
    ];
    for (program, args) in openers {
        let Ok(mut child) = command(program).args(args).arg(path).spawn() else {
            continue; // the program is not installed
        };
        if started_ok(&mut child, Duration::from_secs(4)) {
            // Maybe still running (a file manager that holds on): reap it later, no zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn outside_the_appimage_nothing_changes() {
        assert!(child_env_changes(&env(&[("LD_LIBRARY_PATH", "/opt/x")])).is_empty());
    }

    #[test]
    fn appimage_paths_go_and_the_original_loader_path_returns() {
        let ch = child_env_changes(&env(&[
            ("IPTIVI_APPDIR", "/tmp/.mount_x"),
            ("IPTIVI_ORIG_LD_LIBRARY_PATH", "/opt/user/lib"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_x/usr/lib:/opt/user/lib"),
            ("SPA_PLUGIN_DIR", "/tmp/.mount_x/usr/lib/spa-0.2"),
            ("PIPEWIRE_MODULE_DIR", "/tmp/.mount_x/usr/lib/pipewire-0.3"),
        ]));
        let find = |k: &str| ch.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(find("LD_LIBRARY_PATH"), Some(Some("/opt/user/lib".to_string())));
        assert_eq!(find("SPA_PLUGIN_DIR"), Some(None));
        assert_eq!(find("PIPEWIRE_MODULE_DIR"), Some(None));
        assert_eq!(find("IPTIVI_APPDIR"), Some(None));
    }

    #[test]
    fn no_original_loader_path_means_none() {
        let ch = child_env_changes(&env(&[
            ("IPTIVI_APPDIR", "/tmp/.mount_x"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_x/usr/lib"),
        ]));
        assert!(ch.contains(&("LD_LIBRARY_PATH".to_string(), None)));
    }

    #[test]
    fn a_user_set_plugin_dir_outside_the_appimage_stays() {
        let ch = child_env_changes(&env(&[
            ("IPTIVI_APPDIR", "/tmp/.mount_x"),
            ("SPA_PLUGIN_DIR", "/usr/lib/spa-0.2"),
        ]));
        assert!(!ch.iter().any(|(k, _)| k == "SPA_PLUGIN_DIR"));
    }
}
