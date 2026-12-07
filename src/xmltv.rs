use crate::models::EpgProgram;
use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::io::BufRead;

/// Metadata for an XMLTV `<channel>` entry used to match channels lacking `tvg-id`.
#[derive(Debug, Clone)]
pub struct XmltvChannelMeta {
    pub id: String,
    pub display_names: Vec<String>,
    pub icon_url: String,
}

/// Streams an XMLTV file (up to hundreds of MB) using `quick_xml::Reader`
/// with a reusable buffer, emitting `<programme>` entries.
#[cfg(test)]
pub fn parse_xmltv_stream<R: BufRead, F>(reader: R, on_program: F) -> Result<usize, String>
where
    F: FnMut(EpgProgram) -> Result<(), String>,
{
    parse_xmltv_stream_with_channels(reader, |_| Ok(()), on_program)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTag {
    DisplayName,
    Title,
    Desc,
    Category,
}

/// Streams an XMLTV file, emitting both `<channel>` metadata and `<programme>` entries.
pub fn parse_xmltv_stream_with_channels<R: BufRead, C, P>(
    reader: R,
    mut on_channel: C,
    mut on_program: P,
) -> Result<usize, String>
where
    C: FnMut(XmltvChannelMeta) -> Result<(), String>,
    P: FnMut(EpgProgram) -> Result<(), String>,
{
    let mut xml = Reader::from_reader(reader);
    xml.config_mut().trim_text(true);

    let mut buf = Vec::with_capacity(8192);
    let mut current_prog: Option<EpgProgram> = None;
    let mut current_chan: Option<XmltvChannelMeta> = None;
    let mut active_tag: Option<ActiveTag> = None;
    let mut count = 0usize;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = e.name();
                let tag_bytes = name.as_ref();
                if tag_bytes == "channel" {
                    let mut id = String::new();
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "id" {
                            id = attr
                                .normalized_value(Default::default())
                                .unwrap_or_default()
                                .into_owned();
                        }
                    }
                    if !id.is_empty() {
                        current_chan = Some(XmltvChannelMeta {
                            id,
                            display_names: Vec::new(),
                            icon_url: String::new(),
                        });
                    }
                } else if tag_bytes == "programme" {
                    let mut channel_id = String::new();
                    let mut start_ts = 0i64;
                    let mut end_ts = 0i64;
                    for attr in e.attributes().flatten() {
                        let k = attr.key.as_ref();
                        let v = attr
                            .normalized_value(Default::default())
                            .unwrap_or_default();
                        match k {
                            "channel" => channel_id = v.into_owned(),
                            "start" => start_ts = parse_xmltv_time(&v).unwrap_or(0),
                            "stop" => end_ts = parse_xmltv_time(&v).unwrap_or(0),
                            _ => {}
                        }
                    }
                    if !channel_id.is_empty() && start_ts > 0 && end_ts >= start_ts {
                        current_prog = Some(EpgProgram {
                            id: 0,
                            channel_tvg_id: channel_id,
                            title: String::new(),
                            description: String::new(),
                            category: String::new(),
                            start_ts,
                            end_ts,
                        });
                    }
                } else if let Some(chan) = current_chan.as_mut() {
                    if tag_bytes == "icon" {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "src" && chan.icon_url.is_empty() {
                                chan.icon_url = attr
                                    .normalized_value(Default::default())
                                    .unwrap_or_default()
                                    .into_owned();
                            }
                        }
                    } else if tag_bytes == "display-name" {
                        active_tag = Some(ActiveTag::DisplayName);
                    }
                } else if current_prog.is_some() {
                    active_tag = match tag_bytes {
                        "title" => Some(ActiveTag::Title),
                        "desc" => Some(ActiveTag::Desc),
                        "category" => Some(ActiveTag::Category),
                        _ => None,
                    };
                }
            }
            Ok(Event::Empty(ref e)) => {
                if let Some(chan) = current_chan.as_mut() {
                    if e.name().as_ref() == "icon" {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "src" && chan.icon_url.is_empty() {
                                chan.icon_url = attr
                                    .normalized_value(Default::default())
                                    .unwrap_or_default()
                                    .into_owned();
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                let txt: &str = e.as_ref();
                if let (Some(chan), Some(ActiveTag::DisplayName)) =
                    (current_chan.as_mut(), active_tag)
                {
                    if !txt.is_empty() {
                        chan.display_names.push(txt.to_string());
                    }
                } else if let (Some(prog), Some(tag)) = (current_prog.as_mut(), active_tag) {
                    match tag {
                        ActiveTag::Title if prog.title.is_empty() => prog.title.push_str(txt),
                        ActiveTag::Desc if prog.description.is_empty() => {
                            prog.description.push_str(txt)
                        }
                        ActiveTag::Category if prog.category.is_empty() => {
                            prog.category.push_str(txt)
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.name();
                if name.as_ref() == "channel" {
                    if let Some(chan) = current_chan.take() {
                        on_channel(chan)?;
                    }
                } else if name.as_ref() == "programme" {
                    if let Some(prog) = current_prog.take() {
                        if !prog.title.is_empty() {
                            on_program(prog)?;
                            count += 1;
                        }
                    }
                }
                active_tag = None;
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("XMLTV parse error: {e}")),
            _ => {}
        }
    }

    Ok(count)
}

/// Parses XMLTV timestamp like `20261207120000 +0300` or `20261207120000`.
pub fn parse_xmltv_time(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.len() < 14 {
        return None;
    }
    // `get` instead of slicing: a multi-byte character at byte 14 must give None, not a panic.
    let dt_part = trimmed.get(..14)?;
    let naive = NaiveDateTime::parse_from_str(dt_part, "%Y%m%d%H%M%S").ok()?;
    let rest = trimmed.get(14..)?.trim();
    if rest.is_empty() {
        return Some(naive.and_utc().timestamp());
    }
    let b = rest.as_bytes();
    let sign = if b[0] == b'-' { -1 } else { 1 };
    let idx = if b[0] == b'+' || b[0] == b'-' { 1 } else { 0 };
    if b.len() >= idx + 4 && b[idx..idx + 4].iter().all(|c| c.is_ascii_digit()) {
        let hours = ((b[idx] - b'0') as i32) * 10 + ((b[idx + 1] - b'0') as i32);
        let mins = ((b[idx + 2] - b'0') as i32) * 10 + ((b[idx + 3] - b'0') as i32);
        let offset_secs = sign * (hours * 3600 + mins * 60);
        let offset = FixedOffset::east_opt(offset_secs)?;
        offset
            .from_local_datetime(&naive)
            .single()
            .map(|dt| dt.timestamp())
    } else {
        Some(naive.and_utc().timestamp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_parse_xmltv_time_with_offset() {
        let utc = parse_xmltv_time("20261207120000 +0000").unwrap();
        let msk = parse_xmltv_time("20261207150000 +0300").unwrap();
        assert_eq!(utc, msk);
    }

    #[test]
    fn test_parse_xmltv_stream() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="ch1">
    <display-name lang="ru">Первый</display-name>
    <icon src="http://example.com/1.png" />
  </channel>
  <programme start="20261207100000 +0000" stop="20261207110000 +0000" channel="ch1">
    <title lang="ru">Новости</title>
    <desc>Утренний выпуск</desc>
    <category>News</category>
  </programme>
</tv>"#;
        let mut chans = Vec::new();
        let mut items = Vec::new();
        let n = parse_xmltv_stream_with_channels(
            Cursor::new(xml),
            |c| {
                chans.push(c);
                Ok(())
            },
            |p| {
                items.push(p);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(chans.len(), 1);
        assert_eq!(chans[0].icon_url, "http://example.com/1.png");
        assert_eq!(n, 1);
        assert_eq!(items[0].channel_tvg_id, "ch1");
        assert_eq!(items[0].title, "Новости");
        assert_eq!(items[0].end_ts - items[0].start_ts, 3600);
    }

    #[test]
    fn time_with_multibyte_char_at_byte_14_is_none_not_a_panic() {
        assert_eq!(parse_xmltv_time("2026120712000Ж"), None);
        assert!(parse_xmltv_time("20261207120000 Ж").is_some());
    }
}
