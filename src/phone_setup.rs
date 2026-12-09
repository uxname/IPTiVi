//! "Set up from a phone": a tiny web page the TV serves for a few minutes, so nobody has to type a
//! long playlist address with a keyboard. The viewer scans a QR code, pastes the link on the phone.
//!
//! Safety rules (each one is covered by a test or is visible below):
//! - the server exists only while the setup screen is open, and stops after 15 minutes or on success;
//! - every address contains a random secret; any other request gets a plain 404;
//! - only `http://` and `https://` addresses are accepted (never local file paths);
//! - requests are small (16 KB) and slow clients are cut off after 5 seconds;
//! - the connection is plain HTTP inside the home network (no certificate is possible for a LAN address).

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Shown on screen; the technical reason goes to the log.
const SETUP_FAILED: &str =
    "Не получилось подготовить настройку с телефона. Проверьте, что телефон и компьютер в одной домашней сети";
const MAX_REQUEST: usize = 16 * 1024;
const LIFETIME: Duration = Duration::from_secs(15 * 60);
const MAX_NAME: usize = 60;

/// What the phone sent: what to do (`target`: None = add a new list, Some(id) = replace that list),
/// the list name (may be empty) and the playlist / programme-guide addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub name: String,
    pub target: Option<i64>,
    pub m3u: String,
    pub xmltv: String,
}

pub struct PhoneSetup {
    /// Address to show and to put into the QR code.
    pub url: String,
    started: Instant,
    stop: Arc<AtomicBool>,
    /// False once the server thread has ended (time is up, or it was stopped).
    alive: Arc<AtomicBool>,
    received: Arc<Mutex<Option<Received>>>,
}

impl PhoneSetup {
    /// `catalogs`: (id, name) of lists that can be replaced. Only names go to the page, never addresses.
    pub fn start(catalogs: Vec<(i64, String)>) -> Result<Self, String> {
        let ip = local_ip().ok_or("Нет подключения к домашней сети")?;
        // Only on the chosen home-network card, not on VPN or docker cards.
        let fail = |e: std::io::Error| {
            crate::logger::log_error(&format!("Phone setup: {e}"));
            SETUP_FAILED.to_string()
        };
        let listener = TcpListener::bind((ip, 0)).map_err(fail)?;
        listener.set_nonblocking(true).map_err(fail)?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = random_token();
        let url = format!("http://{ip}:{port}/{token}");
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let received = Arc::new(Mutex::new(None));

        let (stop2, alive2, received2) = (Arc::clone(&stop), Arc::clone(&alive), Arc::clone(&received));
        std::thread::spawn(move || {
            serve(listener, &token, Arc::new(catalogs), &stop2, &received2);
            alive2.store(false, Ordering::SeqCst);
        });
        Ok(Self {
            url,
            started: Instant::now(),
            stop,
            alive,
            received,
        })
    }

    /// The page still answers (the screen shows "time is up" otherwise).
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Whole minutes until the page closes by itself (shown on the screen).
    pub fn minutes_left(&self) -> u64 {
        LIFETIME.saturating_sub(self.started.elapsed()).as_secs().div_ceil(60)
    }

    pub fn take_received(&self) -> Option<Received> {
        self.received.lock().ok().and_then(|mut g| g.take())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for PhoneSetup {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Picks the address a phone on the home Wi-Fi can reach: skips VPN and virtual cards
/// and prefers 192.168.x.x, then 172.16-31.x.x, then 10.x.x.x.
pub fn pick_home_ip(cards: &[(String, Ipv4Addr)]) -> Option<Ipv4Addr> {
    const VIRTUAL: [&str; 11] = [
        "lo",
        "tun",
        "tap",
        "wg",
        "docker",
        "br-",
        "veth",
        "virbr",
        "vmnet",
        "tailscale",
        "zt",
    ];
    let rank = |ip: &Ipv4Addr| {
        let o = ip.octets();
        match (o[0], o[1]) {
            (192, 168) => 0,
            (172, 16..=31) => 1,
            (10, _) => 2,
            _ => 3,
        }
    };
    cards
        .iter()
        .filter(|(name, ip)| !VIRTUAL.iter().any(|p| name.starts_with(p)) && !ip.is_loopback() && !ip.is_link_local())
        .map(|(_, ip)| *ip)
        .min_by_key(rank)
}

/// (card name, IPv4 address) of every network card that is up.
fn network_cards() -> Vec<(String, Ipv4Addr)> {
    let mut out = Vec::new();
    // Safety: plain libc calls; the list is freed before returning and never used afterwards.
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return out;
        }
        let mut cur = head;
        while !cur.is_null() {
            let a = &*cur;
            if !a.ifa_addr.is_null()
                && (*a.ifa_addr).sa_family as i32 == libc::AF_INET
                && a.ifa_flags & (libc::IFF_UP as u32) != 0
            {
                let sin = &*(a.ifa_addr as *const libc::sockaddr_in);
                let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                let name = std::ffi::CStr::from_ptr(a.ifa_name).to_string_lossy().into_owned();
                out.push((name, ip));
            }
            cur = a.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    out
}

/// Address of this machine in the home network (see `pick_home_ip`); as a last resort the
/// card the system would use for the internet. Nothing is sent: connecting a UDP socket only
/// asks the system which card that would be.
fn local_ip() -> Option<IpAddr> {
    if let Some(ip) = pick_home_ip(&network_cards()) {
        return Some(IpAddr::V4(ip));
    }
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

fn random_token() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 10];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !ok {
        // Extremely unlikely; fall back to the clock rather than a fixed value.
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1);
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (n >> (i * 5)) as u8;
        }
    }
    bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

/// Handles every connection in its own thread (at most `MAX_CONNECTIONS` at once), so one stuck
/// client cannot keep the others waiting. The secret in the address is long enough (about 49 bits)
/// that guessing it is hopeless, so no lock-out counter is needed.
fn serve(
    listener: TcpListener,
    token: &str,
    catalogs: Arc<Vec<(i64, String)>>,
    stop: &AtomicBool,
    received: &Arc<Mutex<Option<Received>>>,
) {
    const MAX_CONNECTIONS: usize = 8;
    let started = Instant::now();
    let done = Arc::new(AtomicBool::new(false));
    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) && started.elapsed() < LIFETIME && !done.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                    continue; // dropped: too many at once
                }
                active.fetch_add(1, Ordering::SeqCst);
                let (token, catalogs, received) = (token.to_string(), Arc::clone(&catalogs), Arc::clone(received));
                let (done, active) = (Arc::clone(&done), Arc::clone(&active));
                std::thread::spawn(move || {
                    if matches!(handle(stream, peer, &token, &catalogs, &received), Outcome::Done) {
                        done.store(true, Ordering::SeqCst);
                    }
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

enum Outcome {
    /// A valid form was received: setup is finished.
    Done,
    /// Anything else (a page view, a wrong request, an empty connection).
    Other,
}

fn handle(
    mut stream: TcpStream,
    _peer: SocketAddr,
    token: &str,
    catalogs: &[(i64, String)],
    received: &Mutex<Option<Received>>,
) -> Outcome {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_nonblocking(false);
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    // One deadline for the whole request: a client that sends one byte at a time cannot hold a thread.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(left));
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_REQUEST || request_complete(&buf) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if buf.is_empty() {
        return Outcome::Other;
    }
    let (reply, outcome) = match respond(&buf, token, catalogs) {
        Reply::Page(html) => (http(200, &html), Outcome::Other),
        Reply::Done(r, html) => {
            if let Ok(mut g) = received.lock() {
                *g = Some(r);
            }
            (http(200, &html), Outcome::Done)
        }
        Reply::Bad(html) => (http(400, &html), Outcome::Other),
        Reply::NotFound => (http(404, "Not found"), Outcome::Other),
    };
    let _ = stream.write_all(reply.as_bytes());
    outcome
}

fn http(status: u16, body: &str) -> String {
    let text = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    format!(
        "HTTP/1.1 {status} {text}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Page(String),
    Done(Received, String),
    Bad(String),
    NotFound,
}

fn request_complete(buf: &[u8]) -> bool {
    let Some(head_end) = find(buf, b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    let len = head
        .lines()
        .find_map(|l| l.strip_prefix("content-length:"))
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    buf.len() >= head_end + 4 + len
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decides what to answer. Pure, so it is tested without any network.
fn respond(raw: &[u8], token: &str, catalogs: &[(i64, String)]) -> Reply {
    let Some(head_end) = find(raw, b"\r\n\r\n") else {
        return Reply::NotFound;
    };
    let head = String::from_utf8_lossy(&raw[..head_end]);
    let mut parts = head.lines().next().unwrap_or("").split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if path.trim_matches('/') != token {
        return Reply::NotFound;
    }
    match method {
        "GET" => Reply::Page(form_page(catalogs, None)),
        "POST" => {
            let body = String::from_utf8_lossy(&raw[head_end + 4..]);
            let m3u = form_field(&body, "m3u");
            let xmltv = form_field(&body, "xmltv");
            let name: String = form_field(&body, "name").chars().take(MAX_NAME).collect();
            let target = match form_field(&body, "target").as_str() {
                "" | "new" => None,
                t => match t.parse::<i64>() {
                    Ok(id) if catalogs.iter().any(|(c, _)| *c == id) => Some(id),
                    _ => {
                        return Reply::Bad(form_page(
                            catalogs,
                            Some("Такого списка нет. Выберите список из перечня или «Добавить новый список»"),
                        ));
                    }
                },
            };
            if !valid_location(&m3u) {
                return Reply::Bad(form_page(
                    catalogs,
                    Some("Вставьте ссылку на список каналов: она начинается с http:// или https://"),
                ));
            }
            if !xmltv.is_empty() && !valid_location(&xmltv) {
                return Reply::Bad(form_page(
                    catalogs,
                    Some("Ссылка на телепрограмму должна начинаться с http:// или https://"),
                ));
            }
            Reply::Done(
                Received {
                    name,
                    target,
                    m3u,
                    xmltv,
                },
                done_page(),
            )
        }
        _ => Reply::NotFound,
    }
}

/// Only web addresses; local file paths must never be accepted from the network.
pub fn valid_location(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && s.len() <= 2000
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && s.len() > "http://x".len()
}

fn form_field(body: &str, name: &str) -> String {
    body.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| url_decode(v).trim().to_string())
        .unwrap_or_default()
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                // from_str_radix would also accept "+1": only real hex digits count.
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn form_page(catalogs: &[(i64, String)], error: Option<&str>) -> String {
    let err = error
        .map(|e| format!("<p style=\"color:#b91c1c;font-weight:bold\">{}</p>", html_escape(e)))
        .unwrap_or_default();
    let field = "style=\"width:100%;box-sizing:border-box;font-size:20px;padding:10px\"";
    // Only names are shown: the secret addresses of existing lists never leave the TV.
    let options: String = catalogs
        .iter()
        .map(|(id, name)| format!("<option value=\"{id}\">Заменить ссылку: {}</option>", html_escape(name)))
        .collect();
    format!(
        "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Настройка телевизора</title></head>\
<body style=\"font-family:sans-serif;max-width:560px;margin:24px auto;padding:0 16px;font-size:20px\">\
<h1>Настройка телевизора</h1>{err}\
<form method=\"post\"><p><b>Что сделать</b><br>\
<select name=\"target\" {field}><option value=\"new\" selected>Добавить новый список</option>{options}</select></p>\
<p><b>Название</b> (если хотите)<br><input name=\"name\" maxlength=\"{MAX_NAME}\" {field} placeholder=\"Например: Дом\"></p>\
<p><b>Ссылка на список каналов</b><br><input name=\"m3u\" {field} placeholder=\"http://...\" autofocus></p>\
<p><b>Ссылка на телепрограмму</b> (если есть)<br><input name=\"xmltv\" {field} placeholder=\"http://...\"></p>\
<p><button style=\"font-size:22px;padding:12px 24px\">Отправить на телевизор</button></p></form></body></html>"
    )
}

fn done_page() -> String {
    "<!doctype html><html lang=\"ru\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"></head>\
<body style=\"font-family:sans-serif;max-width:560px;margin:24px auto;padding:0 16px;font-size:22px\">\
<h1>Готово</h1><p>Ссылки отправлены. Смотрите на телевизор: каналы загружаются.</p></body></html>"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(path: &str, body: &str) -> Vec<u8> {
        format!(
            "POST {path} HTTP/1.1\r\nHost: tv\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    fn cats() -> Vec<(i64, String)> {
        vec![(7, "Дом".to_string()), (9, "<b>Дача</b>".to_string())]
    }

    fn done(body: &str) -> Received {
        match respond(&post("/abc", body), "abc", &cats()) {
            Reply::Done(r, _) => r,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn replaces_an_existing_list() {
        let r = done("target=7&name=%D0%94%D0%BE%D0%BC+2&m3u=http%3A%2F%2Fx.tv%2Fp&xmltv=");
        assert_eq!((r.target, r.name.as_str()), (Some(7), "Дом 2"));
    }

    #[test]
    fn target_new_adds_and_missing_target_too() {
        assert_eq!(done("target=new&m3u=http%3A%2F%2Fx.tv%2Fp").target, None);
        assert_eq!(done("m3u=http%3A%2F%2Fx.tv%2Fp").target, None);
    }

    #[test]
    fn foreign_id_is_rejected_with_400_text() {
        for t in ["8", "-1", "abc", "7x", "99999999999999999999"] {
            let body = format!("target={t}&m3u=http%3A%2F%2Fx.tv%2Fp");
            match respond(&post("/abc", &body), "abc", &cats()) {
                Reply::Bad(h) => assert!(h.contains("Такого списка нет"), "{t}"),
                other => panic!("{t}: {other:?}"),
            }
        }
    }

    #[test]
    fn name_is_cut_to_60_chars() {
        let r = done(&format!("name={}&m3u=http%3A%2F%2Fx.tv%2Fp", "я".repeat(100)));
        assert_eq!(r.name.chars().count(), 60);
    }

    #[test]
    fn form_shows_names_but_no_addresses() {
        let html = form_page(&cats(), None);
        assert!(html.contains("Заменить ссылку: Дом"));
        assert!(html.contains("&lt;b&gt;Дача&lt;/b&gt;") && !html.contains("<b>Дача"));
        // The only "http" allowed is the placeholder hint; no catalog address is printed.
        assert_eq!(html.matches("http").count(), html.matches("http://...").count());
        assert!(!html.contains("value=\"http"));
    }

    #[test]
    fn wrong_secret_or_method_gets_404() {
        assert_eq!(respond(b"GET /nope HTTP/1.1\r\n\r\n", "abc", &cats()), Reply::NotFound);
        assert_eq!(respond(b"GET / HTTP/1.1\r\n\r\n", "abc", &cats()), Reply::NotFound);
        assert_eq!(
            respond(b"DELETE /abc HTTP/1.1\r\n\r\n", "abc", &cats()),
            Reply::NotFound
        );
        assert_eq!(respond(b"garbage", "abc", &cats()), Reply::NotFound);
    }

    #[test]
    fn right_secret_serves_the_form() {
        assert!(matches!(
            respond(b"GET /abc HTTP/1.1\r\n\r\n", "abc", &cats()),
            Reply::Page(_)
        ));
        assert!(matches!(
            respond(b"GET /abc/ HTTP/1.1\r\n\r\n", "abc", &cats()),
            Reply::Page(_)
        ));
    }

    #[test]
    fn accepts_web_addresses_only() {
        let ok = respond(&post("/abc", "m3u=http%3A%2F%2Fx.tv%2Fp.m3u8&xmltv="), "abc", &cats());
        assert_eq!(
            ok,
            Reply::Done(
                Received {
                    name: String::new(),
                    target: None,
                    m3u: "http://x.tv/p.m3u8".into(),
                    xmltv: String::new()
                },
                done_page()
            )
        );
        for bad in [
            "m3u=%2Fetc%2Fpasswd",
            "m3u=file%3A%2F%2F%2Fetc%2Fpasswd",
            "m3u=",
            "m3u=http%3A%2F%2F",
        ] {
            assert!(
                matches!(respond(&post("/abc", bad), "abc", &cats()), Reply::Bad(_)),
                "{bad}"
            );
        }
        assert!(matches!(
            respond(
                &post("/abc", "m3u=http%3A%2F%2Fx.tv%2Fp&xmltv=ftp%3A%2F%2Fy"),
                "abc",
                &cats()
            ),
            Reply::Bad(_)
        ));
    }

    #[test]
    fn decodes_form_values() {
        assert_eq!(url_decode("a%20b+c%2F%D0%B0"), "a b c/а");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(form_field("m3u=1&xmltv=2", "xmltv"), "2");
    }

    #[test]
    fn rejects_whitespace_and_huge_addresses() {
        assert!(!valid_location("http://a b"));
        assert!(!valid_location(&format!("http://{}", "a".repeat(2100))));
        assert!(valid_location("HTTPS://tv.example/x.m3u8?k=1&t=2"));
    }

    #[test]
    fn home_address_skips_vpn_and_prefers_192_168() {
        let c = |n: &str, a: [u8; 4]| (n.to_string(), Ipv4Addr::from(a));
        let cards = vec![
            c("lo", [127, 0, 0, 1]),
            c("tun0", [10, 8, 0, 3]),
            c("docker0", [172, 17, 0, 1]),
            c("wlan0", [192, 168, 1, 40]),
            c("eth0", [10, 0, 0, 5]),
        ];
        assert_eq!(pick_home_ip(&cards), Some(Ipv4Addr::new(192, 168, 1, 40)));
        assert_eq!(pick_home_ip(&cards[..3]), None);
        assert_eq!(
            pick_home_ip(&[c("eth0", [10, 1, 2, 3])]),
            Some(Ipv4Addr::new(10, 1, 2, 3))
        );
    }

    #[test]
    fn real_server_roundtrip_on_localhost() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let got = Arc::new(Mutex::new(None));
        let (s2, g2) = (Arc::clone(&stop), Arc::clone(&got));
        let t = std::thread::spawn(move || serve(listener, "tok", Arc::new(vec![(1, "Дом".to_string())]), &s2, &g2));

        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(&post("/tok", "target=1&m3u=http%3A%2F%2Fa.tv%2Fp&xmltv="))
            .unwrap();
        let mut resp = String::new();
        c.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200"));
        t.join().unwrap();
        let g = got.lock().unwrap();
        let g = g.as_ref().unwrap();
        assert_eq!((g.m3u.as_str(), g.target), ("http://a.tv/p", Some(1)));
    }

    #[test]
    fn pages_have_no_stray_backslashes_and_decoding_is_strict() {
        assert!(!done_page().contains('\\'));
        assert!(!form_page(&[(1, "Дом".to_string())], None).contains('\\'));
        // "%+1" is not a hex byte (from_str_radix would accept the sign)
        assert_eq!(url_decode("%+1"), "% 1"); // the percent stays, "+" is a space in a form
        assert_eq!(url_decode("%2b"), "+");
    }
}
