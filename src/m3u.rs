use crate::models::{CatchupType, Channel};
use std::io::BufRead;

/// Metadata extracted from the `#EXTM3U` header line (e.g., `url-tvg="..."`).
#[derive(Debug, Default, Clone)]
pub struct M3uHeader {
    pub epg_url: Option<String>,
}

/// Longest line the parser looks at. Real entries are a few hundred bytes; a source that never
/// ends a line must not make the program hold the whole body in memory.
const MAX_LINE_BYTES: u64 = 64 * 1024;

/// Reads one line of at most `MAX_LINE_BYTES`; the rest of a longer line is thrown away and the
/// line is returned empty (it is skipped like a comment).
fn read_line_capped<R: BufRead>(reader: &mut R, line: &mut String) -> std::io::Result<usize> {
    use std::io::Read;
    let n = reader.by_ref().take(MAX_LINE_BYTES).read_line(line)?;
    if n as u64 >= MAX_LINE_BYTES && !line.ends_with('\n') {
        loop {
            let (used, done) = {
                let buf = reader.fill_buf()?;
                if buf.is_empty() {
                    break;
                }
                match buf.iter().position(|&b| b == b'\n') {
                    Some(i) => (i + 1, true),
                    None => (buf.len(), false),
                }
            };
            reader.consume(used);
            if done {
                break;
            }
        }
        line.clear();
    }
    Ok(n)
}

/// A guide address from the header is accepted only as a plain http(s) address: the playlist is
/// not trusted to name a local file, a device or any other scheme.
fn plain_http_url(s: &str) -> Option<String> {
    let ok = (s.starts_with("http://") || s.starts_with("https://"))
        && s.len() <= 2000
        && !s.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| s.to_string())
}

/// Streams an M3U/M3U8 file line by line without loading the whole file into RAM,
/// invoking `on_channel` for every parsed channel entry.
pub fn parse_m3u_stream<R: BufRead, F>(mut reader: R, mut on_channel: F) -> Result<M3uHeader, String>
where
    F: FnMut(Channel) -> Result<(), String>,
{
    let mut header = M3uHeader::default();
    let mut line = String::new();
    let mut pending_extinf: Option<Channel> = None;
    let mut pending_group: Option<String> = None;
    let mut order: i64 = 0;

    loop {
        line.clear();
        let bytes = read_line_capped(&mut reader, &mut line)
            .map_err(|e| format!("M3U read error: {e}"))?;
        if bytes == 0 {
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with("#EXTM3U") {
            if let Some(epg) = extract_attr(trimmed, "url-tvg")
                .or_else(|| extract_attr(trimmed, "x-tvg-url"))
                .and_then(|u| plain_http_url(u.trim()))
            {
                header.epg_url = Some(epg);
            }
            continue;
        }

        if trimmed.starts_with("#EXTINF:") {
            order += 1;
            let mut ch = parse_extinf_line(trimmed, order);
            if let Some(grp) = pending_group.take() {
                if ch.group_title.is_empty() {
                    ch.group_title = grp;
                }
            }
            pending_extinf = Some(ch);
            continue;
        }

        if let Some(grp) = trimmed.strip_prefix("#EXTGRP:") {
            let g = grp.trim().to_string();
            if let Some(ch) = pending_extinf.as_mut() {
                if ch.group_title.is_empty() {
                    ch.group_title = g;
                }
            } else {
                pending_group = Some(g);
            }
            continue;
        }

        if trimmed.starts_with('#') {
            continue;
        }

        // Stream URL line
        if let Some(mut ch) = pending_extinf.take() {
            ch.url = trimmed.to_string();
            if ch.group_title.is_empty() {
                ch.group_title = "Без группы".to_string();
            }
            on_channel(ch)?;
        }
    }

    Ok(header)
}

fn parse_extinf_line(line: &str, sort_order: i64) -> Channel {
    // Split at the comma outside quotes to separate attributes from channel title
    let title = split_extinf_title(line);
    let tvg_id = extract_attr(line, "tvg-id").unwrap_or_default();
    let tvg_name = extract_attr(line, "tvg-name").unwrap_or_else(|| title.clone());
    let tvg_logo = extract_attr(line, "tvg-logo").unwrap_or_default();
    let group_title = extract_attr(line, "group-title").unwrap_or_default();
    let tvg_shift_hours = extract_attr(line, "tvg-shift")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0);
    let mut catchup = extract_attr(line, "catchup")
        .map(|s| CatchupType::from_str(&s))
        .unwrap_or(CatchupType::None);
    let catchup_source = extract_attr(line, "catchup-source").unwrap_or_default();
    let mut catchup_days = extract_attr(line, "catchup-days")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);
    if catchup_days == 0 {
        if let Some(rec) = extract_attr(line, "tvg-rec").and_then(|s| s.trim().parse::<u32>().ok())
        {
            if rec > 0 {
                catchup_days = rec;
                if catchup == CatchupType::None {
                    catchup = CatchupType::Flussonic;
                }
            }
        }
    }

    Channel {
        id: 0,
        source_id: 0,
        name: if title.is_empty() {
            tvg_name.clone()
        } else {
            title
        },
        group_title,
        url: String::new(),
        tvg_id,
        tvg_name,
        tvg_logo,
        tvg_shift_hours,
        catchup,
        catchup_source,
        catchup_days,
        is_favorite: false,
        sort_order,
    }
}

fn split_extinf_title(line: &str) -> String {
    let mut in_quotes = false;
    let mut last_comma = None;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => last_comma = Some(idx),
            _ => {}
        }
    }
    match last_comma {
        Some(idx) => line[idx + 1..].trim().to_string(),
        None => String::new(),
    }
}

fn extract_attr(line: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=\"");
    let start = line.find(&pattern)? + pattern.len();
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_parse_m3u_stream() {
        let data = r#"#EXTM3U url-tvg="http://example.com/epg.xml"
#EXTINF:-1 tvg-id="pervy" tvg-name="Первый" tvg-logo="http://img/1.png" group-title="Общие" catchup="flussonic" catchup-days="5" tvg-shift="3",Первый канал HD
http://stream.example.com/1/index.m3u8
#EXTINF:-1 group-title="Кино, сериалы",Кино ТВ
#EXTGRP:Фильмы
http://stream.example.com/2/index.m3u8
"#;
        let mut channels = Vec::new();
        let header = parse_m3u_stream(Cursor::new(data), |ch| {
            channels.push(ch);
            Ok(())
        })
        .unwrap();

        assert_eq!(header.epg_url.as_deref(), Some("http://example.com/epg.xml"));
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "Первый канал HD");
        assert_eq!(channels[0].group_title, "Общие");
        assert_eq!(channels[0].catchup, CatchupType::Flussonic);
        assert_eq!(channels[0].catchup_days, 5);
        assert_eq!(channels[0].tvg_shift_hours, 3);
        assert_eq!(channels[1].name, "Кино ТВ");
        assert_eq!(channels[1].group_title, "Кино, сериалы");
    }

    #[test]
    fn endless_line_is_skipped_and_header_url_must_be_http() {
        let mut data = String::from("#EXTM3U url-tvg=\"file:///etc/passwd\"\n");
        data.push_str(&"a".repeat(200_000));
        data.push_str("\n#EXTINF:-1,One\nhttp://x/1\n");
        let mut names = Vec::new();
        let h = parse_m3u_stream(std::io::Cursor::new(data), |c| {
            names.push(c.name);
            Ok(())
        })
        .unwrap();
        assert_eq!(h.epg_url, None);
        assert_eq!(names, vec!["One".to_string()]);
        assert!(super::plain_http_url("https://tv.example/epg.xml.gz").is_some());
        assert!(super::plain_http_url("/dev/zero").is_none());
        assert!(super::plain_http_url("http://a b").is_none());
    }
}
