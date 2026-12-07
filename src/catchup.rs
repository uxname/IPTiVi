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
    if channel.catchup_days > 0 {
        let min_ts = now_ts - (channel.catchup_days as i64) * 86_400;
        if program.end_ts < min_ts {
            return None;
        }
    }

    let shift_secs = (channel.tvg_shift_hours as i64) * 3600;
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
}
