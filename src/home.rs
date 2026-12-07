//! Pure logic for the home screen: viewing statistics, picks, wording of time.
//! No UI and no I/O here, so every rule can be tested.

use std::collections::HashMap;

/// A viewing counts only after this many seconds on one channel (zapping does not count).
pub const MIN_WATCH_SECS: i64 = 120;
/// Old viewings fade: after this many days a viewing weighs half as much.
const HALF_LIFE_DAYS: f64 = 30.0;
/// Viewings older than this are deleted.
pub const KEEP_DAYS: i64 = 90;
/// A channel needs at least this score to appear in "often watched" rows.
const MIN_SCORE: f64 = 0.8;

/// One counted viewing: channel url, start time, local hour of the day (0..23).
pub type Watch = (String, i64, i64);

fn weight(now: i64, ts: i64) -> f64 {
    let days = (now - ts).max(0) as f64 / 86_400.0;
    0.5f64.powf(days / HALF_LIFE_DAYS)
}

/// Score of every channel over all hours.
pub fn frequent_scores(log: &[Watch], now: i64) -> HashMap<&str, f64> {
    let mut m = HashMap::new();
    for (url, ts, _) in log {
        *m.entry(url.as_str()).or_insert(0.0) += weight(now, *ts);
    }
    m
}

/// Score of every channel counting only viewings near `hour` (one hour either side, around midnight too).
pub fn typical_scores(log: &[Watch], now: i64, hour: i64) -> HashMap<&str, f64> {
    let mut m = HashMap::new();
    for (url, ts, h) in log {
        let diff = (h - hour).rem_euclid(24);
        if diff <= 1 || diff >= 23 {
            *m.entry(url.as_str()).or_insert(0.0) += weight(now, *ts);
        }
    }
    m
}

/// The `n` best urls; ties are broken by url so the order never jumps between redraws.
pub fn top_urls(scores: &HashMap<&str, f64>, n: usize) -> Vec<String> {
    let mut v: Vec<(&str, f64)> = scores
        .iter()
        .filter(|(_, s)| **s >= MIN_SCORE)
        .map(|(u, s)| (*u, *s))
        .collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(u, _)| u.to_string()).collect()
}

/// Same input and seed always give the same order (the "new" row must not change on every redraw).
pub fn shuffled<T>(mut items: Vec<T>, seed: u64) -> Vec<T> {
    let mut x = seed | 1;
    for i in (1..items.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        items.swap(i, (x % (i as u64 + 1)) as usize);
    }
    items
}

fn plural(n: i64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match (n % 100, n % 10) {
        (11..=14, _) => many,
        (_, 1) => one,
        (_, 2..=4) => few,
        _ => many,
    }
}

/// "12 минут", "1 час 5 минут".
pub fn duration_words(secs: i64) -> String {
    let mins = (secs.max(0) + 30) / 60;
    let (h, m) = (mins / 60, mins % 60);
    let hours = format!("{h} {}", plural(h, "час", "часа", "часов"));
    let minutes = format!("{m} {}", plural(m, "минуту", "минуты", "минут"));
    match (h, m) {
        (0, 0) => "меньше минуты".to_string(),
        (0, _) => minutes,
        (_, 0) => hours,
        _ => format!("{hours} {minutes}"),
    }
}

/// The big sentence shown while watching a recording.
pub fn lag_sentence(secs: i64) -> String {
    format!("Вы отстаёте от эфира на {}", duration_words(secs))
}

/// "Вы остановились на 23-й минуте" for the "continue watching" tile.
pub fn resume_sentence(pos_secs: i64) -> String {
    format!("Вы остановились на {}-й минуте", pos_secs.max(0) / 60 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn w(url: &str, days_ago: i64, hour: i64) -> Watch {
        (url.to_string(), 100 * DAY - days_ago * DAY, hour)
    }

    #[test]
    fn old_viewings_weigh_less() {
        let log = vec![w("a", 0, 20), w("b", 60, 20), w("b", 60, 20), w("b", 60, 20)];
        let s = frequent_scores(&log, 100 * DAY);
        // three viewings two half-lives ago (0.75) are worth less than one today (1.0)
        assert!(s["a"] > s["b"]);
    }

    #[test]
    fn typical_hour_wraps_around_midnight() {
        let log = vec![w("night", 0, 23), w("noon", 0, 12)];
        let s = typical_scores(&log, 100 * DAY, 0);
        assert!(s.contains_key("night"));
        assert!(!s.contains_key("noon"));
    }

    #[test]
    fn top_urls_skips_rare_and_is_stable() {
        let log = vec![w("x", 0, 9), w("y", 0, 9), w("rare", 80, 9)];
        let s = frequent_scores(&log, 100 * DAY);
        assert_eq!(top_urls(&s, 5), vec!["x".to_string(), "y".to_string()]);
    }

    #[test]
    fn shuffle_is_repeatable_and_keeps_items() {
        let a = shuffled((0..20).collect::<Vec<_>>(), 7);
        let b = shuffled((0..20).collect::<Vec<_>>(), 7);
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
        assert_ne!(a, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn russian_wording() {
        assert_eq!(duration_words(0), "меньше минуты");
        assert_eq!(duration_words(60), "1 минуту");
        assert_eq!(duration_words(12 * 60), "12 минут");
        assert_eq!(duration_words(22 * 60), "22 минуты");
        assert_eq!(duration_words(11 * 60), "11 минут");
        assert_eq!(duration_words(3600), "1 час");
        assert_eq!(duration_words(3600 + 5 * 60), "1 час 5 минут");
        assert_eq!(duration_words(2 * 3600 + 60), "2 часа 1 минуту");
        assert_eq!(resume_sentence(22 * 60 + 10), "Вы остановились на 23-й минуте");
    }
}
