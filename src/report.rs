//! "Сохранить отчёт о проблеме": one text file with the program log and a few facts about the system,
//! with every address, key and name cut out. Nothing is sent anywhere: the user opens the file,
//! looks at it and sends it to the developer.
//!
//! `redact_text` is the single place that decides what may leave the computer. The principle:
//! better to cut too much than to leak a provider key.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Hosts that are public project addresses or documentation examples: not secrets.
const SAFE_HOSTS: &[&str] = &[
    "github.com",
    "example.com",
    "example.net",
    "example.org",
    "example.test",
];
/// A last label that is a file extension, not a top-level domain ("iptivi.log", "libmpv.so").
const FILE_EXTS: &[&str] = &[
    "log", "db", "so", "rs", "txt", "toml", "json", "png", "jpg", "jpeg", "webp", "m3u", "m3u8", "xml", "gz", "ts",
    "tmp", "part", "dat", "lock", "desktop", "appimage", "sh", "md", "conf", "ini", "cfg", "svg", "wal", "shm",
];
/// `key=value` pairs whose value is never printed.
const SECRET_KEYS: &[&str] = &[
    "sig",
    "token",
    "key",
    "pass",
    "password",
    "passwd",
    "pwd",
    "secret",
    "utc",
    "lutc",
    "login",
    "user",
    "username",
    "auth",
    "session",
    "signature",
    "access_token",
    "apikey",
    "api_key",
    "hash",
    "code",
];
/// Words of our own log format: a list or channel named like this is not cut out of the text.
const LOG_WORDS: &[&str] = &["INFO", "WARN", "ERROR", "PANIC"];

const HIDDEN_LINK: &str = "<ссылка>";
const HIDDEN_ADDR: &str = "<адрес>";
const HIDDEN_HOST: &str = "<хост>";
const HIDDEN_MAIL: &str = "<почта>";
const HIDDEN_TOKEN: &str = "<токен>";
const HIDDEN_VALUE: &str = "<скрыто>";
const HIDDEN_NAME: &str = "<название>";
const HIDDEN_USER: &str = "<пользователь>";

/// Cuts out of `text` everything that could identify the provider, the account or the owner:
/// links, IP addresses, host names, e-mails, MAC addresses, secret `key=value` pairs, long tokens,
/// the home folder, the user name and `names` (lists and channels, 3 characters or longer).
pub fn redact_text(text: &str, names: &[String]) -> String {
    let mut s = hide_names(text, names);
    s = hide_home(&s);
    s = hide_urls(&s);
    hide_words(&s)
}

fn hide_names(text: &str, names: &[String]) -> String {
    let mut sorted: Vec<&String> = names
        .iter()
        .filter(|n| n.chars().count() >= 3 && !LOG_WORDS.iter().any(|w| w.eq_ignore_ascii_case(n)))
        .collect();
    // Longer names first: "Кино HD" must go before "Кино".
    sorted.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
    let mut s = text.to_string();
    for n in sorted {
        if s.contains(n.as_str()) {
            s = s.replace(n.as_str(), HIDDEN_NAME);
        }
    }
    s
}

/// "/home/<name>/..." -> "~/...", the user name as a separate word -> "<пользователь>".
fn hide_home(text: &str) -> String {
    let mut s = text.to_string();
    if let Some(h) = dirs::home_dir().and_then(|p| p.to_str().map(str::to_string))
        && h.len() > 1
    {
        s = s.replace(&h, "~");
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(i) = rest.find("/home/") {
        out.push_str(&rest[..i]);
        let after = &rest[i + "/home/".len()..];
        let end = after
            .find(|c: char| c == '/' || c.is_whitespace() || "'\"):,;".contains(c))
            .unwrap_or(after.len());
        out.push('~');
        rest = &after[end..];
    }
    out.push_str(rest);
    match std::env::var("USER").or_else(|_| std::env::var("LOGNAME")) {
        Ok(u) if u.chars().count() >= 3 => replace_word(&out, &u, HIDDEN_USER),
        _ => out,
    }
}

/// Replaces `word` where it stands alone (not inside a longer word).
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(word) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + word.len()..].chars().next();
        let alone = !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric);
        out.push_str(&rest[..i]);
        out.push_str(if alone { with } else { word });
        rest = &rest[i + word.len()..];
    }
    out.push_str(rest);
    out
}

/// `scheme://anything` up to a space or a quote becomes "<ссылка>".
fn hide_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let head = &rest[..i];
        let scheme_len = head
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            .map(char::len_utf8)
            .sum::<usize>();
        out.push_str(&head[..head.len() - scheme_len]);
        let tail = &rest[i + 3..];
        let end = tail
            .find(|c: char| c.is_whitespace() || "'\"<>)]}`".contains(c))
            .unwrap_or(tail.len());
        // Punctuation that ends a sentence is not part of the link.
        let url = tail[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        out.push_str(HIDDEN_LINK);
        rest = &tail[url.len()..];
    }
    out.push_str(rest);
    out
}

fn is_token_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | ':' | '@' | '%' | '/' | '+' | '=' | '-' | '~' | '[' | ']')
}

/// Goes over the words of the text and replaces the ones that look like secrets.
fn hide_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    for c in text.chars() {
        if is_token_char(c) {
            token.push(c);
        } else {
            flush_token(&mut out, &mut token);
            out.push(c);
        }
    }
    flush_token(&mut out, &mut token);
    out
}

fn flush_token(out: &mut String, token: &mut String) {
    if token.is_empty() {
        return;
    }
    let t = std::mem::take(token);
    let core_start = t.len() - t.trim_start_matches(['[', '(']).len();
    let core_end = t
        .trim_end_matches([']', '.', ',', ';', ':', '!', '?'])
        .len()
        .max(core_start);
    out.push_str(&t[..core_start]);
    out.push_str(&hide_core(&t[core_start..core_end]));
    out.push_str(&t[core_end..]);
}

fn hide_core(core: &str) -> String {
    if core.is_empty() {
        return String::new();
    }
    if let Some((k, v)) = core.split_once('=') {
        let key = k.to_ascii_lowercase();
        if SECRET_KEYS.contains(&key.as_str()) || SECRET_KEYS.iter().any(|s| key.ends_with(&format!("_{s}"))) {
            return format!("{k}={HIDDEN_VALUE}");
        }
        return format!("{k}={}", hide_core(v));
    }
    if core.contains('@') && !core.starts_with('@') && !core.ends_with('@') {
        return HIDDEN_MAIL.to_string();
    }
    if let Some(p) = core.find('/') {
        // "host:port/path/..." is a link without a scheme; a plain path keeps its shape, only secrets go.
        let (head, path) = core.split_at(p);
        if p > 0 && !head.starts_with('~') && is_address(head) {
            return HIDDEN_LINK.to_string();
        }
        let parts: Vec<String> = path.split('/').map(hide_long).collect();
        return format!("{head}{}", parts.join("/"));
    }
    if is_address(core) {
        return if core.parse::<std::net::Ipv4Addr>().is_ok() || core.contains(':') {
            HIDDEN_ADDR.to_string()
        } else {
            HIDDEN_HOST.to_string()
        };
    }
    hide_long(core)
}

/// A long run of letters and digits (a key, a hash) or a mixed-case id with digits.
fn hide_long(seg: &str) -> String {
    let pure = seg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'));
    let digits = seg.chars().any(|c| c.is_ascii_digit());
    let upper = seg.chars().any(|c| c.is_ascii_uppercase());
    let n = seg.chars().count();
    if pure && digits && (n >= 24 || (n >= 12 && upper)) {
        HIDDEN_TOKEN.to_string()
    } else {
        seg.to_string()
    }
}

/// An IPv4/IPv6/MAC address, "host:port" or a domain name that is not known to be safe.
fn is_address(s: &str) -> bool {
    let s = s.trim_matches(['[', ']']);
    if s.is_empty() {
        return false;
    }
    // "name:12345" -> name
    let host = match s.rsplit_once(':') {
        Some((h, port))
            if !h.contains(':') && !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()) =>
        {
            h
        }
        _ => s,
    };
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    let colons = host.matches(':').count();
    let hexish = host.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'));
    if colons >= 2 && hexish && (host.contains("::") || colons >= 5) {
        return true; // IPv6 (a clock "12:34:56" has only two colons and is left alone)
    }
    let mac: Vec<&str> = host.split([':', '-']).collect();
    if mac.len() == 6
        && mac
            .iter()
            .all(|g| g.len() == 2 && g.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return true;
    }
    is_domain(host)
}

fn is_domain(host: &str) -> bool {
    let lower = host.to_lowercase();
    if SAFE_HOSTS
        .iter()
        .any(|h| lower == *h || lower.ends_with(&format!(".{h}")))
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || labels
            .iter()
            .any(|l| l.is_empty() || !l.chars().all(|c| c.is_alphanumeric() || c == '-'))
    {
        return false;
    }
    let tld = labels[labels.len() - 1];
    let n = tld.chars().count();
    (2..=24).contains(&n) && tld.chars().all(char::is_alphabetic) && !FILE_EXTS.contains(&tld.to_lowercase().as_str())
}

// ---- The report file ------------------------------------------------------------------------

/// The last `n` lines of the log files given from the oldest to the newest.
pub fn tail_lines(files: &[PathBuf], n: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for f in files {
        // Files are at most a few MiB (the logger rotates them).
        if let Ok(text) = fs::read_to_string(f) {
            lines.extend(text.lines().map(str::to_string));
        }
    }
    let skip = lines.len().saturating_sub(n);
    lines.split_off(skip)
}

/// Log files from the oldest to the newest (rotated copies first).
pub fn log_files() -> Vec<PathBuf> {
    let base = crate::logger::log_file_path();
    let mut v: Vec<PathBuf> = (1..=3)
        .rev()
        .map(|i| PathBuf::from(format!("{}.{i}", base.display())))
        .collect();
    v.push(base);
    v.retain(|p| p.exists());
    v
}

/// The whole report text: `facts` (already collected, plain words and numbers) and the log tail.
/// The result is cleaned again as a whole: whatever slips into any part is cut here.
pub fn build_text(facts: &[(String, String)], log_lines: &[String], names: &[String], stamp: &str) -> String {
    let mut s = String::new();
    s.push_str("IPTiVi: отчёт о проблеме\n");
    s.push_str(&format!("Создан: {stamp}\n"));
    s.push_str("Ссылки, адреса, пароли и названия списков и каналов из этого файла вырезаны.\n");
    s.push_str("Файл можно открыть и посмотреть перед отправкой.\n\n== О программе и системе ==\n");
    for (k, v) in facts {
        s.push_str(&format!("{k}: {v}\n"));
    }
    s.push_str(&format!("\n== Журнал (последние {} строк) ==\n", log_lines.len()));
    for l in log_lines {
        s.push_str(l);
        s.push('\n');
    }
    redact_text(&s, names)
}

/// Folder for the report: Documents, else the home folder, else the current one.
pub fn report_dir() -> PathBuf {
    dirs::document_dir()
        .filter(|d| d.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Writes the report into `dir` (private to the owner) and returns the path.
pub fn write_report(dir: &Path, stamp_for_name: &str, text: &str) -> Result<PathBuf, String> {
    let path = dir.join(format!("iptivi-report-{stamp_for_name}.txt"));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts
        .open(&path)
        .map_err(|e| format!("Не удалось создать файл отчёта в папке «{}»: {e}", dir.display()))?;
    f.write_all(text.as_bytes())
        .map_err(|e| format!("Не удалось записать отчёт: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Secrets of every kind that a log or a report could carry. ALL INVENTED: hosts come from the
    /// documentation ranges (203.0.113.0/24, 198.51.100.0/24, 2001:db8::/32) and made-up names.
    fn leaky() -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "http://tv.provider-x.net/iptv/AAAA1111BBBB2222CCCC/9053/index.m3u8?utc=1796725941&sig=Zq9XkR",
                "provider-x",
            ),
            (
                "https://login77:Passw0rdZ@cdn.tv-secret.org:8443/live/k.m3u8",
                "Passw0rdZ",
            ),
            ("rtmp://stream.hidden-tv.ru/app/KEYKEY999", "KEYKEY999"),
            ("udp://239.1.2.3:1234", "239.1.2.3"),
            (
                "Cannot reuse HTTP connection for different host: 203.0.113.50:80 != 198.51.100.35:80",
                "203.0.113.50",
            ),
            (
                "keepalive failed for 198.51.100.35:80/iptv/FAKEACCOUNTKEY1/9053/1.ts",
                "FAKEACCOUNTKEY1",
            ),
            ("connect to 2001:db8:85a3::8a2e:370:7334 failed", "2001:db8"),
            ("peer fe80::1 refused", "fe80::1"),
            ("mail me at secret.person@mail-box.example.org please", "secret.person"),
            ("mac 00:1A:2B:3C:4D:5E and 00-1a-2b-3c-4d-5e", "3C:4D"),
            (
                "token=abcDEF123456 password=hunter2 key=zzz sig=QQQ lutc=1796725941",
                "hunter2",
            ),
            ("failed host.provider-y.tv: timeout", "provider-y"),
            (
                "blob 0123456789abcdef0123456789abcdef0123456789abcdef end",
                "0123456789abcdef0123",
            ),
            ("blob2 QWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXowMTIzNDU2 end", "QWJjZGVmZ2hp"),
            (
                "path /home/ivan_petrov/Documents/x.m3u and /home/ivan_petrov/.local",
                "ivan_petrov",
            ),
            ("playlist «Мой секретный список» loaded", "секретный"),
            ("channel Super Kanal HD started", "Super Kanal"),
        ]
    }

    fn names() -> Vec<String> {
        vec!["Мой секретный список".to_string(), "Super Kanal HD".to_string()]
    }

    #[test]
    fn no_secret_survives_and_the_words_around_stay() {
        for (line, secret) in leaky() {
            let out = redact_text(line, &names());
            assert!(!out.contains(secret), "leaked {secret:?}: {out}");
            assert!(!out.contains("://"), "link left: {out}");
        }
        let out = redact_text("Cannot reuse HTTP connection for different host: 203.0.113.50:80", &[]);
        assert!(
            out.starts_with("Cannot reuse HTTP connection for different host: "),
            "{out}"
        );
        assert_eq!(
            redact_text("mpv loadfile error for http://h.example.net/…", &[]),
            "mpv loadfile error for <ссылка>"
        );
        assert_eq!(redact_text("sig=QQQ&x", &[]), format!("sig={HIDDEN_VALUE}&x"));
    }

    #[test]
    fn harmless_things_are_kept() {
        for keep in [
            "[2026-12-08 13:32:10] [INFO] iptivi started",
            "Playing: vo=gpu hwdec=auto-copy 1280x720",
            "libmpv has no option input-cursor-passthrough, skipped",
            "file iptivi.log and libmpv.so.2 and iptivi.db.corrupt-1796725941",
            "version 0.1.2 build iptivi-0.1.2-f106c3d-x86_64.AppImage",
            "see src/app/state.rs:381:12",
            "github.com and example.test are public",
        ] {
            assert_eq!(redact_text(keep, &[]), keep, "changed a harmless line");
        }
    }

    #[test]
    fn report_text_has_no_forbidden_patterns_and_the_file_is_private() {
        let facts = vec![
            ("Версия".to_string(), "0.1.2".to_string()),
            ("Система".to_string(), "Debian GNU/Linux 12 (bookworm)".to_string()),
            (
                "Ошибка".to_string(),
                "open http://tv.provider-x.net/k/ABCDEF1234567890ABCDEF12/x failed for 10.0.0.5".to_string(),
            ),
        ];
        let log: Vec<String> = leaky()
            .iter()
            .map(|(l, _)| format!("[2026-12-08 10:00:00] [WARN] {l}"))
            .collect();
        let text = build_text(&facts, &log, &names(), "2026-12-08 10:00");
        assert!(text.contains("== Журнал (последние 17 строк) =="), "{text}");
        for (_, secret) in leaky() {
            assert!(!text.contains(secret), "leaked {secret:?}");
        }
        assert!(!text.contains("://") && !text.contains("10.0.0.5") && !text.contains('@'));
        // No long token of letters and digits is left.
        for w in text.split(|c: char| !c.is_ascii_alphanumeric()) {
            assert!(w.len() < 24, "long token left: {w}");
        }
        let dir = std::env::temp_dir().join(format!("iptivi-report-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = write_report(&dir, "20261208-1000", &text).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tail_keeps_the_last_lines_across_files() {
        let dir = std::env::temp_dir().join(format!("iptivi-tail-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.log"), dir.join("b.log"));
        fs::write(&a, "1\n2\n3\n").unwrap();
        fs::write(&b, "4\n5\n").unwrap();
        assert_eq!(tail_lines(&[a, b], 4), vec!["2", "3", "4", "5"]);
        let _ = fs::remove_dir_all(&dir);
    }
}
