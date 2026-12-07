use crate::models::{CatchupType, Channel, EpgProgram};
use chrono::{DateTime, Utc};

/// Builds a catch-up (archive) playback URL for a past/current `program` on `channel`,
/// starting at `offset_secs` seconds into the programme (e.g., `minute * 60`).
pub fn build_catchup_url_at(
    channel: &Channel,
    program: &EpgProgram,
    offset_secs: i64,
    now_ts: i64,
) -> Option<String> {
    if channel.catchup == CatchupType::None && channel.catchup_source.is_empty() {
        return None;
    }

    // Check catchup-days retention window if specified (> 0)
    let shift_secs = (channel.tvg_shift_hours as i64) * 3600;
    if channel.catchup_days > 0 {
        let min_ts = now_ts - (channel.catchup_days as i64) * 86_400;
        if program.end_ts + shift_secs < min_ts {
            return None;
        }
    }

    let prog_dur = (program.end_ts - program.start_ts).max(60);
    let clamped_offset = offset_secs.clamp(0, prog_dur - 30);
    let start = program.start_ts + shift_secs + clamped_offset;
    let end = program.end_ts + shift_secs;
    let duration = (end - start).max(30);
    let offset = (now_ts - start).max(0);

    let effective_type = if channel.catchup == CatchupType::None && !channel.catchup_source.is_empty()
    {
        CatchupType::Default
    } else {
        channel.catchup.clone()
    };

    match effective_type {
        CatchupType::None => None,
        CatchupType::Default | CatchupType::Append => {
            let tpl = if channel.catchup_source.is_empty() {
                "?utc={utc}&lutc={lutc}".to_string()
            } else {
                channel.catchup_source.clone()
            };
            let rendered = render_template(&tpl, start, end, duration, offset, now_ts);
            if effective_type == CatchupType::Append
                || tpl.starts_with('?')
                || tpl.starts_with('&')
            {
                Some(append_query(&channel.url, &rendered))
            } else {
                Some(rendered)
            }
        }
        CatchupType::Shift => {
            let query = format!("utc={start}&lutc={now_ts}");
            Some(append_query(&channel.url, &query))
        }
        CatchupType::Flussonic => {
            if !channel.catchup_source.is_empty() {
                return Some(render_template(
                    &channel.catchup_source,
                    start,
                    end,
                    duration,
                    offset,
                    now_ts,
                ));
            }
            // Standard Flussonic archive URL transformation:
            // .../index.m3u8 -> .../timeshift_abs-{start}.m3u8 or archive-{start}-{duration}.m3u8
            if let Some((base, _tail)) = channel.url.rsplit_once('/') {
                if channel.url.contains("index.m3u8") || channel.url.contains("mono.m3u8") {
                    Some(format!("{base}/archive-{start}-{duration}.m3u8"))
                } else {
                    Some(append_query(
                        &channel.url,
                        &format!("utc={start}&lutc={now_ts}"),
                    ))
                }
            } else {
                None
            }
        }
        CatchupType::Xtream => {
            if !channel.catchup_source.is_empty() {
                Some(render_template(
                    &channel.catchup_source,
                    start,
                    end,
                    duration,
                    offset,
                    now_ts,
                ))
            } else {
                let dt = DateTime::<Utc>::from_timestamp(start, 0)?;
                let formatted = dt.format("%Y-%m-%d:%H-%M").to_string();
                let mins = duration / 60;
                Some(append_query(
                    &channel.url,
                    &format!("utc={formatted}&duration={mins}"),
                ))
            }
        }
    }
}

/// Every address worth trying for the same moment. Providers differ: the same channel may serve a
/// real archive only through `archive-S-D.m3u8` or only through `index.m3u8?utc=S&lutc=now`, and a
/// wrong form silently returns the LIVE stream. The caller probes them and keeps the one that works.
pub fn candidate_urls(
    channel: &Channel,
    program: &EpgProgram,
    offset_secs: i64,
    now_ts: i64,
) -> Vec<String> {
    let Some(primary) = build_catchup_url_at(channel, program, offset_secs, now_ts) else {
        return Vec::new();
    };
    let mut out = vec![primary];
    if channel.catchup_source.is_empty() && matches!(channel.catchup, CatchupType::Flussonic) {
        let shift_secs = (channel.tvg_shift_hours as i64) * 3600;
        let prog_dur = (program.end_ts - program.start_ts).max(60);
        let start = program.start_ts + shift_secs + offset_secs.clamp(0, prog_dur - 30);
        let alt = append_query(&channel.url, &format!("utc={start}&lutc={now_ts}"));
        if !out.contains(&alt) {
            out.push(alt);
        }
    }
    out
}

/// A time (unix seconds) written into a segment address: 13 digits (ms) or 10 digits (s).
fn digits_to_secs(name: &str) -> Option<i64> {
    let mut run = String::new();
    for c in name.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            run.push(c);
            continue;
        }
        let v = match run.len() {
            13 => run.parse::<i64>().ok().map(|v| v / 1000),
            10 => run.parse::<i64>().ok(),
            _ => None,
        };
        if v.is_some_and(|t| (1_000_000_000..4_000_000_000).contains(&t)) {
            return v;
        }
        run.clear();
    }
    None
}

/// Wall-clock time of the first segment of a playlist (PROGRAM-DATE-TIME, or a time in the
/// first segment address). `None` when the playlist does not say.
pub fn playlist_start_ts(text: &str) -> Option<i64> {
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("#EXT-X-PROGRAM-DATE-TIME:") {
            if let Ok(dt) = DateTime::parse_from_rfc3339(v.trim()) {
                return Some(dt.timestamp());
            }
        }
    }
    let first = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let name = first.split('?').next().unwrap_or(first).rsplit('/').next().unwrap_or(first);
    digits_to_secs(name)
}

/// Times of all segments of a playlist, in order (segments whose address carries no time are skipped).
pub fn playlist_segment_times(text: &str) -> Vec<i64> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let name = l.split('?').next().unwrap_or(l).rsplit('/').next().unwrap_or(l);
            digits_to_secs(name)
        })
        .collect()
}

/// The wall-clock time where mpv starts a live stream: ffmpeg opens live playlists at the
/// third segment from the end (measured: the first picture is 33-40 s old with 10 s segments).
pub fn live_start_ts(times: &[i64]) -> Option<i64> {
    match times.len() {
        0 => None,
        1..=2 => times.first().copied(),
        n => times.get(n - 3).copied(),
    }
}

/// Which probed address to play. `probed` is (address, time of its first segment).
/// A real archive starts near the wanted moment; an address that returns "now" is the live stream.
/// `None` = the provider has no recording for that moment.
pub fn choose_candidate(probed: &[(String, Option<i64>)], want_ts: i64) -> Option<usize> {
    const TOLERANCE: i64 = 90;
    // The CLOSEST start wins: the live stream's first segment is only about a minute behind
    // "now", which would pass for a short rewind if the first acceptable address were taken.
    // Differences within 4 s count as equal, and then the LATER address wins: the first one is
    // the standard form that quietly returns live TV on some providers.
    if let Some((i, _)) = probed
        .iter()
        .enumerate()
        .filter_map(|(i, (_, ts))| ts.map(|t| (i, (t - want_ts).abs())))
        .filter(|(_, diff)| *diff <= TOLERANCE)
        .min_by_key(|(i, diff)| (*diff / 4, usize::MAX - *i))
    {
        return Some(i);
    }
    // Nobody could tell (unknown naming): trust the primary address.
    if probed.iter().all(|(_, ts)| ts.is_none()) && !probed.is_empty() {
        return Some(0);
    }
    None
}

/// Builds a catch-up (archive) playback URL starting from the beginning of `program`.
pub fn build_catchup_url(channel: &Channel, program: &EpgProgram, now_ts: i64) -> Option<String> {
    build_catchup_url_at(channel, program, 0, now_ts)
}

fn append_query(base_url: &str, suffix: &str) -> String {
    let clean = suffix.trim_start_matches(['?', '&']);
    if base_url.contains('?') {
        format!("{base_url}&{clean}")
    } else {
        format!("{base_url}?{clean}")
    }
}

fn render_template(
    tpl: &str,
    start: i64,
    end: i64,
    duration: i64,
    offset: i64,
    now_ts: i64,
) -> String {
    let dt_start = DateTime::<Utc>::from_timestamp(start, 0).unwrap_or_default();
    let dt_end = DateTime::<Utc>::from_timestamp(end, 0).unwrap_or_default();

    tpl.replace("{utc}", &start.to_string())
        .replace("${start}", &start.to_string())
        .replace("{start}", &start.to_string())
        .replace("{utcend}", &end.to_string())
        .replace("${end}", &end.to_string())
        .replace("{end}", &end.to_string())
        .replace("{lutc}", &now_ts.to_string())
        .replace("{duration}", &duration.to_string())
        .replace("${duration}", &duration.to_string())
        .replace("{offset}", &offset.to_string())
        .replace("{Y}", &dt_start.format("%Y").to_string())
        .replace("{m}", &dt_start.format("%m").to_string())
        .replace("{d}", &dt_start.format("%d").to_string())
        .replace("{H}", &dt_start.format("%H").to_string())
        .replace("{M}", &dt_start.format("%M").to_string())
        .replace("{S}", &dt_start.format("%S").to_string())
        .replace("${timestamp}", &dt_start.format("%Y-%m-%d:%H-%M").to_string())
        .replace("{end_Y}", &dt_end.format("%Y").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_channel(catchup: CatchupType, source: &str, shift: i32) -> Channel {
        Channel {
            id: 1,
            source_id: 1,
            name: "News HD".to_string(),
            group_title: "News".to_string(),
            url: "http://example.com/live/ch1/index.m3u8".to_string(),
            tvg_id: "ch1".to_string(),
            tvg_name: "News HD".to_string(),
            tvg_logo: String::new(),
            tvg_shift_hours: shift,
            catchup,
            catchup_source: source.to_string(),
            catchup_days: 7,
            is_favorite: false,
            sort_order: 1,
        }
    }

    #[test]
    fn test_flussonic_url_and_timezone_shift() {
        let ch = sample_channel(CatchupType::Flussonic, "", 3);
        let prog = EpgProgram {
            id: 10,
            channel_tvg_id: "ch1".to_string(),
            title: "Morning".to_string(),
            description: String::new(),
            category: String::new(),
            start_ts: 1_700_000_000,
            end_ts: 1_700_003_600,
        };
        let url = build_catchup_url(&ch, &prog, 1_700_010_000).unwrap();
        // start + 3h = 1_700_010_800, duration = 3600
        assert_eq!(
            url,
            "http://example.com/live/ch1/archive-1700010800-3600.m3u8"
        );
    }

    #[test]
    fn test_append_template_and_expired_days() {
        let ch = sample_channel(
            CatchupType::Append,
            "?utc={utc}&dur={duration}",
            0,
        );
        let prog = EpgProgram {
            id: 1,
            channel_tvg_id: "ch1".to_string(),
            title: "Old".to_string(),
            description: String::new(),
            category: String::new(),
            start_ts: 1_700_000_000,
            end_ts: 1_700_001_800,
        };
        // Within 7 days
        let ok = build_catchup_url(&ch, &prog, 1_700_100_000).unwrap();
        assert_eq!(
            ok,
            "http://example.com/live/ch1/index.m3u8?utc=1700000000&dur=1800"
        );
        // Expired (> 7 days)
        let expired = build_catchup_url(&ch, &prog, 1_700_001_800 + 8 * 86_400);
        assert!(expired.is_none());
    }

    #[test]
    fn test_catchup_url_at_specific_minute() {
        let ch = sample_channel(CatchupType::Flussonic, "", 0);
        let prog = EpgProgram {
            id: 10,
            channel_tvg_id: "ch1".to_string(),
            title: "Show".to_string(),
            description: String::new(),
            category: String::new(),
            start_ts: 1_700_000_000,
            end_ts: 1_700_003_600,
        };
        // Start 15 minutes (900s) into the programme -> remaining duration 2700s
        let url = build_catchup_url_at(&ch, &prog, 900, 1_700_010_000).unwrap();
        assert_eq!(
            url,
            "http://example.com/live/ch1/archive-1700000900-2700.m3u8"
        );
    }

    #[test]
    fn playlist_start_from_segment_name_or_date_time() {
        let live = "#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:10.0,\nhttp://h:80/iptv/K/106/1796649555000.ts?sig=abc123\n";
        assert_eq!(playlist_start_ts(live), Some(1_796_649_555));
        let secs = "#EXTM3U\n#EXTINF:6,\nseg_1796649555.ts\n";
        assert_eq!(playlist_start_ts(secs), Some(1_796_649_555));
        let dated = "#EXTM3U\n#EXT-X-PROGRAM-DATE-TIME:2026-12-07T13:19:15Z\n#EXTINF:6,\nchunk-0001.ts\n";
        assert_eq!(playlist_start_ts(dated), Some(1_796_649_555));
        assert_eq!(playlist_start_ts("#EXTM3U\n#EXTINF:6,\nchunk-0001.ts\n"), None);
    }

    #[test]
    fn archive_form_that_returns_live_is_rejected() {
        let want = 1_796_645_400;
        let live = ("a".to_string(), Some(want + 4_185)); // archive-S-D form answered with "now"
        let real = ("b".to_string(), Some(want + 5)); // ?utc=S form
        assert_eq!(choose_candidate(&[live.clone(), real.clone()], want), Some(1));
        // a short rewind: live starts ~45 s away, the real archive ~5 s away: the real one is chosen
        let now_want = 1_796_649_600;
        let live_now = ("live".to_string(), Some(now_want + 45));
        let real_now = ("real".to_string(), Some(now_want + 5));
        assert_eq!(choose_candidate(&[live_now, real_now], now_want), Some(1));
        assert_eq!(choose_candidate(&[real.clone(), live.clone()], want), Some(0));
        assert_eq!(choose_candidate(&[live], want), None); // no recording at all
        assert_eq!(choose_candidate(&[("a".into(), None), ("b".into(), None)], want), Some(0));
        assert_eq!(choose_candidate(&[], want), None);
        // equal closeness: the later address (the ?utc= form) is preferred
        let a = ("a".to_string(), Some(want + 8));
        let b = ("b".to_string(), Some(want + 10));
        assert_eq!(choose_candidate(&[a, b], want), Some(1));
    }

    #[test]
    fn flussonic_without_template_offers_both_forms() {
        let ch = Channel {
            id: 1,
            source_id: 1,
            name: "X".into(),
            group_title: String::new(),
            url: "http://h/iptv/K/106/index.m3u8".into(),
            tvg_id: String::new(),
            tvg_name: String::new(),
            tvg_logo: String::new(),
            tvg_shift_hours: 0,
            catchup: CatchupType::Flussonic,
            catchup_source: String::new(),
            catchup_days: 7,
            is_favorite: false,
            sort_order: 0,
        };
        let p = EpgProgram { id: 0, channel_tvg_id: String::new(), title: "t".into(), description: String::new(), category: String::new(), start_ts: 1_000_000, end_ts: 1_003_000 };
        let c = candidate_urls(&ch, &p, 0, 1_005_000);
        assert_eq!(c.len(), 2);
        assert!(c[0].contains("archive-1000000-3000.m3u8"));
        assert!(c[1].ends_with("index.m3u8?utc=1000000&lutc=1005000"));
    }

    #[test]
    fn live_start_is_third_segment_from_the_end() {
        let pl = "#EXTM3U\n#EXTINF:10,\nh/1000000000000.ts?s=1\n#EXTINF:10,\nh/1000000010000.ts?s=2\n#EXTINF:10,\nh/1000000020000.ts?s=3\n#EXTINF:10,\nh/1000000030000.ts?s=4\n#EXTINF:10,\nh/1000000040000.ts?s=5\n#EXTINF:10,\nh/1000000050000.ts?s=6\n";
        let t = playlist_segment_times(pl);
        assert_eq!(t, vec![1_000_000_000, 1_000_000_010, 1_000_000_020, 1_000_000_030, 1_000_000_040, 1_000_000_050]);
        assert_eq!(live_start_ts(&t), Some(1_000_000_030));
        assert_eq!(live_start_ts(&t[..2]), Some(1_000_000_000));
        assert_eq!(live_start_ts(&[]), None);
    }
}

