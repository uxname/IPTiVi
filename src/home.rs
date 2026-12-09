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

/// One counted viewing: channel url, start time, local hour of the day (0..23), seconds watched.
pub type Watch = (String, i64, i64, i64);

fn weight(now: i64, ts: i64) -> f64 {
    let days = (now - ts).max(0) as f64 / 86_400.0;
    0.5f64.powf(days / HALF_LIFE_DAYS)
}

/// Score of every channel over all hours.
pub fn frequent_scores(log: &[Watch], now: i64) -> HashMap<&str, f64> {
    let mut m = HashMap::new();
    for (url, ts, _, _) in log {
        *m.entry(url.as_str()).or_insert(0.0) += weight(now, *ts);
    }
    m
}

/// Score of every channel counting only viewings near `hour` (one hour either side, around midnight too).
pub fn typical_scores(log: &[Watch], now: i64, hour: i64) -> HashMap<&str, f64> {
    let mut m = HashMap::new();
    for (url, ts, h, _) in log {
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

/// Russian plural form for `n`: one (1, 21), few (2-4, 22-24), many (0, 5-20, 25-30, 11-14).
pub fn plural(n: i64, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    match (n % 100, n % 10) {
        (11..=14, _) => many,
        (_, 1) => one,
        (_, 2..=4) => few,
        _ => many,
    }
}

/// "5\u{a0}каналов": the number, a non-breaking space and the right form of the word.
pub fn count_words(n: i64, one: &'static str, few: &'static str, many: &'static str) -> String {
    format!("{n}\u{a0}{}", plural(n, one, few, many))
}

/// "12 минут", "1 час 5 минут".
pub fn duration_words(secs: i64) -> String {
    let mins = (secs.max(0) + 30) / 60;
    let (h, m) = (mins / 60, mins % 60);
    let hours = format!("{h}\u{a0}{}", plural(h, "час", "часа", "часов"));
    let minutes = format!("{m}\u{a0}{}", plural(m, "минуту", "минуты", "минут"));
    match (h, m) {
        (0, 0) => "меньше минуты".to_string(),
        (0, _) => minutes,
        (_, 0) => hours,
        _ => format!("{hours} {minutes}"),
    }
}

/// The big sentence shown while watching a recording.
pub fn lag_sentence(secs: i64) -> String {
    // "на меньше минуты" is not Russian: this case needs its own wording.
    if (secs.max(0) + 30) / 60 == 0 {
        return "Вы отстаёте от эфира меньше чем на минуту".to_string();
    }
    format!("Вы отстаёте от эфира на {}", duration_words(secs))
}

/// One interesting thing about the viewer (or the catalog) for the home screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub title: &'static str,
    pub body: String,
}

fn daypart(hour: i64) -> &'static str {
    match hour {
        0..=5 => "ночью",
        6..=11 => "утром",
        12..=17 => "днём",
        _ => "вечером",
    }
}

/// Facts for the home tile. `tz_offset` is the local time zone in seconds (to cut days correctly);
/// `name_of` turns a channel url into its name. Rows from before durations were stored count as one viewing.
pub fn facts(
    log: &[Watch],
    now: i64,
    tz_offset: i64,
    name_of: &dyn Fn(&str) -> Option<String>,
    channels: usize,
    with_archive: usize,
) -> Vec<Fact> {
    let mut out = Vec::new();
    let secs_of = |w: &Watch| if w.3 > 0 { w.3 } else { MIN_WATCH_SECS };
    let day = |ts: i64| (ts + tz_offset).div_euclid(86_400);
    let today = day(now);

    let day_secs: i64 = log.iter().filter(|w| day(w.1) == today).map(secs_of).sum();
    if day_secs > 0 {
        out.push(Fact {
            title: "Сегодня",
            body: format!("Вы смотрели телевизор {}", duration_words(day_secs)),
        });
    }
    let week: Vec<&Watch> = log.iter().filter(|w| today - day(w.1) < 7).collect();
    let week_secs: i64 = week.iter().map(|w| secs_of(w)).sum();
    if week_secs > day_secs && week_secs > 0 {
        out.push(Fact {
            title: "За неделю",
            body: format!("Вы провели у телевизора {}", duration_words(week_secs)),
        });
    }
    let mut per_channel: HashMap<&str, i64> = HashMap::new();
    for w in &week {
        *per_channel.entry(w.0.as_str()).or_insert(0) += secs_of(w);
    }
    if let Some((url, _)) = per_channel
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        && let Some(name) = name_of(url)
    {
        out.push(Fact {
            title: "Любимый канал недели",
            body: name,
        });
    }
    if per_channel.len() >= 2 {
        out.push(Fact {
            title: "Разнообразие",
            body: format!(
                "За неделю вы посмотрели {}",
                count_words(
                    per_channel.len() as i64,
                    "разный канал",
                    "разных канала",
                    "разных каналов"
                )
            ),
        });
    }
    let mut by_part: HashMap<&'static str, i64> = HashMap::new();
    for w in log {
        *by_part.entry(daypart(w.2)).or_insert(0) += secs_of(w);
    }
    if let Some((part, _)) = by_part.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0))) {
        out.push(Fact {
            title: "Любимое время",
            body: format!("Чаще всего вы смотрите {part}"),
        });
    }
    // Days in a row, counting back from today (or from yesterday if today has no viewing yet).
    let days: std::collections::HashSet<i64> = log.iter().map(|w| day(w.1)).collect();
    let mut d = if days.contains(&today) { today } else { today - 1 };
    let mut streak = 0;
    while days.contains(&d) {
        streak += 1;
        d -= 1;
    }
    if streak >= 2 {
        out.push(Fact {
            title: "Серия",
            body: format!(
                "{streak} {} подряд вы смотрите телевизор",
                plural(streak, "день", "дня", "дней")
            ),
        });
    }
    if channels > 0 {
        let body = if with_archive > 0 {
            format!(
                "{}, у {with_archive} из них есть архив: можно смотреть прошедшие передачи",
                count_words(channels as i64, "канал", "канала", "каналов")
            )
        } else {
            count_words(channels as i64, "канал", "канала", "каналов")
        };
        out.push(Fact {
            title: "В списке каналов",
            body,
        });
    }
    out
}

/// "Осталось 38 мин", "Осталось 1 ч 5 мин" for the big "continue" tile.
pub fn left_words(secs: i64) -> String {
    let mins = (secs.max(0) + 59) / 60;
    match (mins / 60, mins % 60) {
        (0, 0) => "Почти закончилась".to_string(),
        (0, m) => format!("Осталось {m}\u{a0}мин"),
        (h, 0) => format!("Осталось {h}\u{a0}ч"),
        (h, m) => format!("Осталось {h}\u{a0}ч {m}\u{a0}мин"),
    }
}

/// "1 раз", "3 раза", "12 раз".
pub fn times_words(n: usize) -> String {
    let n = n as i64;
    format!("{n} {}", plural(n, "раз", "раза", "раз"))
}

/// Tile grid of the home screen: (columns, tile width) for a window width at interface scale `k`.
/// All sizes below are for k = 1 and grow with k, so a 1920x1080 window (k = 1.5) looks like a
/// 1280x720 one, only bigger. Tiles are 260-340 px wide (times k) and fill the row; 96 px go to
/// side margins and the scroll bar, 24 px to the room for the lifted tile.
pub const GRID_GAP: f32 = 24.0;
const GRID_SIDE: f32 = 96.0 + 24.0 + 52.0;

pub fn grid_layout(win_w: f32, k: f32) -> (usize, f32) {
    let width = (win_w / k - GRID_SIDE).max(260.0);
    let mut cols = (((width + GRID_GAP) / (260.0 + GRID_GAP)).floor() as usize).max(1);
    let tile = |c: usize| (width - (c - 1) as f32 * GRID_GAP) / c as f32;
    // fewer columns would make tiles too wide: take one more if tiles stay wide enough
    if tile(cols) > 340.0 && tile(cols + 1) >= 260.0 {
        cols += 1;
    }
    (cols, tile(cols).min(340.0) * k)
}

/// Kind of a home shelf: every kind has its own tile shape (tvOS: the shape tells the section).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Resume,
    Favorites,
    Typical,
    Frequent,
    New,
    Facts,
}

/// Height of the "continue" poster in a low window (below 640 px): lower than a plain tile, so
/// the next shelf peeks out on the first screen.
pub const LOW_POSTER_H: f32 = 160.0;

/// Tiles of a shelf: (tiles per line, tile width, tile height) for a grid of `cols` columns of
/// `tile_w` (already scaled by `k`). Every shape fills the same row width as the plain grid.
/// `low`: the window is low, the poster shrinks.
pub fn shelf_layout(kind: Shelf, cols: usize, tile_w: f32, k: f32, low: bool) -> (usize, f32, f32) {
    let cols = cols.max(1);
    let gap = GRID_GAP * k;
    let row_w = cols as f32 * tile_w + (cols - 1) as f32 * gap;
    let fill = |n: usize| (row_w - (n - 1) as f32 * gap) / n as f32;
    let double = 2.0 * tile_w + gap;
    match kind {
        // same width as the plain tiles (aligned to the grid, no stretched empty strip); only the height differs
        Shelf::Resume => (cols, tile_w, if low { LOW_POSTER_H } else { 200.0 } * k),
        Shelf::Favorites | Shelf::New => (cols, tile_w, 200.0 * k),
        // wider and lower than a plain tile
        Shelf::Typical => {
            let n = (cols * 2 / 3).max(1);
            (n, fill(n), 170.0 * k)
        }
        // small squares, about 200 px
        Shelf::Frequent => {
            let n = (((row_w + gap) / (200.0 * k + gap)).floor() as usize).max(cols);
            let w = fill(n);
            (n, w, w.max(200.0 * k))
        }
        Shelf::Facts => (1, row_w.min(double), 170.0 * k),
    }
}

/// Where a click on the scroll arrows moves the content: to the top of the farthest shelf that
/// starts within one screen, so a shelf is never cut through its title; a shelf taller than the
/// screen is scrolled by one screen. `tops` are shelf tops inside the content, top to bottom.
pub fn snap_scroll(tops: &[f32], off: f32, page: f32, max: f32, down: bool) -> f32 {
    let near = tops.iter().copied();
    let target = if down {
        near.filter(|&t| t > off + 4.0 && t <= off + page)
            .reduce(f32::max)
            .unwrap_or(off + page)
    } else {
        near.filter(|&t| t < off - 4.0 && t >= off - page)
            .reduce(f32::min)
            .unwrap_or(off - page)
    };
    target.clamp(0.0, max.max(0.0))
}

/// Moves the focus over sections of tiles; each section is `(tiles, columns)` because shelves
/// have tiles of different shapes. Left/right walk along the tiles, up/down walk by rows; at the
/// edge of a section the focus goes to the neighbouring non-empty section; at the very edge it stays.
pub fn move_focus(sections: &[(usize, usize)], focus: (usize, usize), key: &str) -> (usize, usize) {
    let Some(last) = sections.iter().rposition(|&(n, _)| n > 0) else {
        return (0, 0);
    };
    let s = focus.0.min(last);
    let (len, cols) = sections[s];
    let cols = cols.max(1);
    if len == 0 {
        return (sections.iter().position(|&(n, _)| n > 0).unwrap_or(0), 0);
    }
    let i = focus.1.min(len - 1);
    let prev = || (0..s).rev().find(|&k| sections[k].0 > 0);
    let next = || (s + 1..sections.len()).find(|&k| sections[k].0 > 0);
    let col = i % cols;
    match key {
        "left" if i > 0 => (s, i - 1),
        "left" => prev().map_or((s, i), |p| (p, sections[p].0 - 1)),
        "right" if i + 1 < len => (s, i + 1),
        "right" => next().map_or((s, i), |n| (n, 0)),
        "up" if i >= cols => (s, i - cols),
        "up" => prev().map_or((s, i), |p| {
            let (n, c) = (sections[p].0, sections[p].1.max(1));
            (p, ((n - 1) / c * c + col.min(c - 1)).min(n - 1))
        }),
        "down" if i + cols < len => (s, i + cols),
        // the last row is shorter than the column: go to its last tile
        "down" if i / cols < (len - 1) / cols => (s, len - 1),
        "down" => next().map_or((s, i), |n| (n, col.min(sections[n].0 - 1))),
        _ => (s, i),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn w(url: &str, days_ago: i64, hour: i64) -> Watch {
        (url.to_string(), 100 * DAY - days_ago * DAY, hour, 600)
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
    fn plural_forms_for_1_2_5_11_21() {
        let f = |n| count_words(n, "канал", "канала", "каналов");
        assert_eq!(f(1), "1\u{a0}канал");
        assert_eq!(f(2), "2\u{a0}канала");
        assert_eq!(f(5), "5\u{a0}каналов");
        assert_eq!(f(11), "11\u{a0}каналов");
        assert_eq!(f(21), "21\u{a0}канал");
        assert_eq!(f(22), "22\u{a0}канала");
        assert_eq!(f(0), "0\u{a0}каналов");
    }

    #[test]
    fn russian_wording() {
        assert_eq!(duration_words(0), "меньше минуты");
        assert_eq!(duration_words(60), "1\u{a0}минуту");
        assert_eq!(duration_words(12 * 60), "12\u{a0}минут");
        assert_eq!(duration_words(22 * 60), "22\u{a0}минуты");
        assert_eq!(duration_words(11 * 60), "11\u{a0}минут");
        assert_eq!(duration_words(3600), "1\u{a0}час");
        assert_eq!(duration_words(3600 + 5 * 60), "1\u{a0}час 5\u{a0}минут");
        assert_eq!(duration_words(2 * 3600 + 60), "2\u{a0}часа 1\u{a0}минуту");
        assert_eq!(lag_sentence(20), "Вы отстаёте от эфира меньше чем на минуту");
        assert_eq!(lag_sentence(12 * 60), "Вы отстаёте от эфира на 12\u{a0}минут");
        assert_eq!(left_words(38 * 60), "Осталось 38\u{a0}мин");
        assert_eq!(left_words(65 * 60), "Осталось 1\u{a0}ч 5\u{a0}мин");
        assert_eq!(left_words(10), "Осталось 1\u{a0}мин");
        assert_eq!(left_words(0), "Почти закончилась");
        assert_eq!(times_words(1), "1 раз");
        assert_eq!(times_words(3), "3 раза");
        assert_eq!(times_words(12), "12 раз");
        assert_eq!(times_words(22), "22 раза");
    }

    #[test]
    fn facts_cover_today_week_streak_and_catalog() {
        let tz = 3 * 3600;
        let now = 100 * DAY + 20 * 3600; // 20:00 UTC = 23:00 local, local day 100
        let name = |u: &str| Some(format!("name-{u}"));
        let log: Vec<Watch> = vec![
            ("a".into(), now - 3600, 22, 1800),
            ("a".into(), now - DAY, 21, 3600),
            ("b".into(), now - 2 * DAY, 21, 600),
        ];
        let f = facts(&log, now, tz, &name, 100, 40);
        let title = |t: &str| f.iter().find(|x| x.title == t).map(|x| x.body.clone());
        assert_eq!(title("Сегодня").unwrap(), "Вы смотрели телевизор 30\u{a0}минут");
        assert!(title("За неделю").unwrap().contains("1\u{a0}час"));
        assert_eq!(title("Любимый канал недели").unwrap(), "name-a");
        assert_eq!(title("Любимое время").unwrap(), "Чаще всего вы смотрите вечером");
        assert_eq!(title("Серия").unwrap(), "3 дня подряд вы смотрите телевизор");
        assert!(
            title("В списке каналов")
                .unwrap()
                .starts_with("100\u{a0}каналов, у 40 из них")
        );
        assert_eq!(
            title("Разнообразие").unwrap(),
            "За неделю вы посмотрели 2\u{a0}разных канала"
        );
        // nothing watched yet: only the catalog fact
        let only = facts(&[], now, tz, &name, 5, 0);
        assert_eq!(only.len(), 1);
        assert_eq!(only[0].body, "5\u{a0}каналов");
        assert!(facts(&[], now, tz, &name, 0, 0).is_empty());
    }

    const SCALES: [(f32, f32); 6] = [
        (960.0, 540.0),
        (1280.0, 720.0),
        (1600.0, 900.0),
        (1920.0, 1080.0),
        (2560.0, 1440.0),
        (3840.0, 2160.0),
    ];
    /// The scale the app really uses for a window (viewer's multiplier 1.0).
    fn k_of(w: f32, h: f32) -> f32 {
        crate::app::scale::ui_k_for(w, h, 1.0)
    }

    #[test]
    fn grid_fills_width() {
        // up to 3.0 (4K) and 6.0 (the largest viewer multiplier on a 4K screen)
        for k in [1.0f32, 1.25, 1.5, 3.0, 6.0] {
            for w in [800.0f32, 1000.0, 1280.0, 1600.0, 1920.0, 2560.0, 3840.0] {
                let (cols, t) = grid_layout(w, k);
                assert!((260.0 * k - 0.01..=340.0 * k + 0.01).contains(&t), "{w} {k}: {t}");
                let used = cols as f32 * t + (cols - 1) as f32 * GRID_GAP * k + GRID_SIDE * k;
                assert!(used <= w.max(GRID_SIDE * k + 260.0 * k) + 0.01, "{w} {k}");
            }
        }
        assert_eq!(grid_layout(100.0, 1.0).0, 1);
        // 1920x1080 looks like 1280x720, only bigger
        let (c720, t720) = grid_layout(1280.0, 1.0);
        let (c1080, t1080) = grid_layout(1920.0, 1.5);
        assert_eq!(c720, c1080);
        assert!((t1080 - t720 * 1.5).abs() < 0.01);
    }

    #[test]
    fn shelves_fill_the_same_width() {
        for (w, h) in SCALES {
            let k = k_of(w, h);
            let low = h < 640.0;
            let (cols, t) = grid_layout(w, k);
            let row_w = cols as f32 * t + (cols - 1) as f32 * GRID_GAP * k;
            assert!(row_w + GRID_SIDE * k <= w + 0.01, "{w}");
            for s in [
                Shelf::Resume,
                Shelf::Favorites,
                Shelf::Typical,
                Shelf::Frequent,
                Shelf::New,
                Shelf::Facts,
            ] {
                let (n, tw, th) = shelf_layout(s, cols, t, k, low);
                assert!(n >= 1 && th > 0.0);
                assert!(
                    n as f32 * tw + (n - 1) as f32 * GRID_GAP * k <= row_w + 0.01,
                    "{w} {s:?}"
                );
            }
            // the continue tile is a plain tile wide, the squares are smaller and more per line
            assert_eq!(shelf_layout(Shelf::Resume, cols, t, k, low).1, t);
            let (fn_, fw, fh) = shelf_layout(Shelf::Frequent, cols, t, k, low);
            assert!(fn_ > cols && fw < t && fh >= fw);
            assert!(shelf_layout(Shelf::Typical, cols, t, k, low).1 > t);
            // heights grow with the scale
            assert_eq!(shelf_layout(Shelf::Favorites, cols, t, k, low).2, 200.0 * k);
        }
        // a low window gets a poster lower than a plain tile
        let (cols, t) = grid_layout(960.0, 1.0);
        assert!(
            shelf_layout(Shelf::Resume, cols, t, 1.0, true).2 < shelf_layout(Shelf::Favorites, cols, t, 1.0, true).2
        );
    }

    #[test]
    fn continue_tile_is_as_wide_as_a_plain_tile() {
        for cols in 1..=7usize {
            let (n, w, _) = shelf_layout(Shelf::Resume, cols, 300.0, 1.0, false);
            assert_eq!((n, w), (cols, 300.0));
        }
    }

    #[test]
    fn scroll_snaps_to_shelf_tops() {
        let tops = [0.0, 300.0, 900.0, 1400.0];
        assert_eq!(snap_scroll(&tops, 0.0, 600.0, 2000.0, true), 300.0);
        assert_eq!(snap_scroll(&tops, 300.0, 600.0, 2000.0, true), 900.0);
        // shelf taller than the screen: one screen down
        assert_eq!(snap_scroll(&[0.0, 2000.0], 0.0, 600.0, 3000.0, true), 600.0);
        assert_eq!(snap_scroll(&tops, 900.0, 600.0, 2000.0, false), 300.0);
        assert_eq!(snap_scroll(&tops, 300.0, 600.0, 2000.0, false), 0.0);
        assert_eq!(snap_scroll(&tops, 1400.0, 600.0, 1000.0, true), 1000.0); // never past the end
    }

    #[test]
    fn focus_moves_in_sections() {
        let s = [(5, 3), (0, 3), (2, 3), (7, 3)];
        // 3 columns: section 0 has rows [0 1 2] [3 4]
        assert_eq!(move_focus(&s, (0, 0), "left"), (0, 0));
        assert_eq!(move_focus(&s, (0, 1), "right"), (0, 2));
        assert_eq!(move_focus(&s, (0, 4), "right"), (2, 0)); // empty section skipped
        assert_eq!(move_focus(&s, (2, 0), "left"), (0, 4));
        assert_eq!(move_focus(&s, (0, 0), "down"), (0, 3));
        assert_eq!(move_focus(&s, (0, 2), "down"), (0, 4)); // short last row
        assert_eq!(move_focus(&s, (0, 4), "down"), (2, 1)); // same column in next section
        assert_eq!(move_focus(&s, (0, 3), "down"), (2, 0));
        assert_eq!(move_focus(&s, (2, 1), "up"), (0, 4));
        assert_eq!(move_focus(&s, (3, 4), "up"), (3, 1));
        assert_eq!(move_focus(&s, (3, 1), "up"), (2, 1));
        assert_eq!(move_focus(&s, (3, 6), "down"), (3, 6)); // bottom edge
        assert_eq!(move_focus(&s, (0, 1), "up"), (0, 1)); // top edge
    }

    #[test]
    fn focus_crosses_shelves_of_different_shapes() {
        // a poster shelf (1 per line), then 5 squares per line
        let s = [(2, 1), (8, 5)];
        assert_eq!(move_focus(&s, (0, 0), "down"), (0, 1));
        assert_eq!(move_focus(&s, (0, 1), "down"), (1, 0));
        assert_eq!(move_focus(&s, (1, 4), "up"), (0, 1)); // column clamped to the poster
        assert_eq!(move_focus(&s, (1, 6), "up"), (1, 1));
    }

    #[test]
    fn focus_single_column_and_empty() {
        let s = [(2, 1), (3, 1)];
        assert_eq!(move_focus(&s, (0, 0), "down"), (0, 1));
        assert_eq!(move_focus(&s, (0, 1), "down"), (1, 0));
        assert_eq!(move_focus(&s, (1, 0), "up"), (0, 1));
        assert_eq!(move_focus(&s, (1, 2), "right"), (1, 2));
        assert_eq!(move_focus(&[(2, 0), (3, 0)], (0, 0), "down"), (0, 1)); // zero columns treated as one
        assert_eq!(move_focus(&[], (4, 4), "down"), (0, 0));
        assert_eq!(move_focus(&[(0, 3), (0, 3)], (1, 1), "left"), (0, 0));
        assert_eq!(move_focus(&[(0, 3), (4, 3)], (0, 0), "right"), (1, 0)); // focus on empty section
        assert_eq!(move_focus(&[(3, 3)], (9, 9), "left"), (0, 1)); // out of range is clamped
    }
}
