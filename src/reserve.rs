//! "Reserve" viewing: watch a few minutes behind the live edge while the player stores the stream on disk,
//! so that a weak or unstable connection no longer freezes the picture. Pure rules only (presets, how much
//! the disk allows, when to offer the mode, which way the reserve moves); mpv is driven from `player.rs`.

use std::collections::VecDeque;

/// Presets of the setting, minutes (0 = off).
pub const PRESETS: [u32; 5] = [0, 1, 3, 10, 30];
/// Used for the "available N min" line before a stream tells its real rate.
pub const ASSUMED_KBIT: u64 = 5000;
/// The preset offered when the picture keeps freezing and the setting is off.
pub const OFFER_MINUTES: u32 = 3;

/// Window in which freezes are counted, and when to offer the mode.
const WINDOW_SECS: f64 = 180.0;
const OFFER_COUNT: usize = 3;
const OFFER_TOTAL_SECS: f64 = 25.0;
/// A freeze shorter than this is not counted (the poll runs twice a second).
const MIN_STALL_SECS: f64 = 1.0;
/// After a channel change, a seek or an archive start the picture is allowed to wait.
pub const GRACE_SECS: f64 = 20.0;
/// How long a declined offer stays quiet on the same channel.
pub const DECLINE_QUIET_SECS: f64 = 600.0;

/// Seconds the disk cap can hold at `kbit`: the forward part plus the rewind part is 1.5x the stream.
pub fn affordable_secs(cap_bytes: u64, kbit: u64) -> u64 {
    let per_sec = (kbit.max(64) * 1000 / 8) as f64 * 1.5;
    (cap_bytes as f64 / per_sec) as u64
}

/// The reserve that will really be kept: what was asked for, cut to what the free disk space allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Depth {
    pub secs: u64,
    pub clamped: bool,
}

pub fn depth(minutes: u32, cap_bytes: u64, kbit: u64) -> Depth {
    let want = u64::from(minutes) * 60;
    let room = affordable_secs(cap_bytes, kbit);
    Depth {
        secs: want.min(room),
        clamped: room < want,
    }
}

/// After the first start the player waits this long (seconds) before it continues from a dry reserve.
pub fn rebuffer_wait(reserve_secs: u64) -> u64 {
    (reserve_secs / 3).clamp(20, 120).min(reserve_secs.max(1))
}

/// "2:40" for 160 seconds, "12:05" for 725.
pub fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Short form for lines of the bar: "3 мин" (non-breaking space).
pub fn minutes_short(minutes: u64) -> String {
    format!("{minutes}\u{a0}мин")
}

/// "2 мин 40 с", "3 мин", "40 с": the size of the stored reserve in words.
pub fn spoken(secs: u64) -> String {
    match (secs / 60, secs % 60) {
        (0, s) => format!("{s}\u{a0}с"),
        (m, 0) => format!("{m}\u{a0}мин"),
        (m, s) => format!("{m}\u{a0}мин {s}\u{a0}с"),
    }
}

/// After "около": "1 минуты", "2 минут", "21 минуты" (the genitive: "около 2 минут").
pub fn minutes_after_about(minutes: u64) -> String {
    let word = if minutes % 10 == 1 && minutes % 100 != 11 {
        "минуты"
    } else {
        "минут"
    };
    format!("{minutes}\u{a0}{word}")
}

/// Words for the settings line: "3 минуты".
pub fn minutes_words(minutes: u64) -> String {
    let m10 = minutes % 10;
    let m100 = minutes % 100;
    let word = if m10 == 1 && m100 != 11 {
        "минута"
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        "минуты"
    } else {
        "минут"
    };
    format!("{minutes} {word}")
}

/// Counts the freezes (the picture waiting for data) of the last three minutes.
/// Times are seconds of any steady clock; the caller feeds every poll.
#[derive(Debug, Default)]
pub struct StallWindow {
    done: VecDeque<(f64, f64)>,
    open_since: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    pub count: usize,
    pub total_secs: f64,
}

impl StallWindow {
    /// `waiting`: the picture waits for data now. `countable`: false while the wait is expected anyway
    /// (just after a channel change, a seek or an archive start, a pause, the reserve filling, an archive stream).
    pub fn feed(&mut self, now: f64, waiting: bool, countable: bool) {
        match (self.open_since, waiting && countable) {
            (None, true) => self.open_since = Some(now),
            (Some(start), false) => {
                self.open_since = None;
                // An expected wait (or a wait that ended in the grace time) is not a freeze.
                if countable && now - start >= MIN_STALL_SECS {
                    self.done.push_back((start, now));
                }
            }
            _ => {}
        }
        while self.done.front().is_some_and(|(_, end)| now - end > WINDOW_SECS) {
            self.done.pop_front();
        }
    }

    pub fn verdict(&self, now: f64) -> Verdict {
        // Old freezes count no more even when nobody has fed the window since.
        let recent = || self.done.iter().filter(|(_, end)| now - end <= WINDOW_SECS);
        let mut count = recent().count();
        let mut total: f64 = recent().map(|(s, e)| e - s).sum();
        if let Some(start) = self.open_since
            && now - start >= MIN_STALL_SECS
        {
            count += 1;
            total += now - start;
        }
        Verdict {
            count,
            total_secs: total,
        }
    }

    /// True when the viewing has become uncomfortable: several freezes, or long ones in total.
    pub fn uncomfortable(&self, now: f64) -> bool {
        let v = self.verdict(now);
        v.count >= OFFER_COUNT || v.total_secs >= OFFER_TOTAL_SECS
    }

    pub fn clear(&mut self) {
        self.done.clear();
        self.open_since = None;
    }
}

/// Which way the reserve moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    Up,
    Down,
    Flat,
}

/// From (time, reserve seconds) samples of the last ~10 seconds.
pub fn trend(samples: &VecDeque<(f64, f64)>) -> Trend {
    let (Some(first), Some(last)) = (samples.front(), samples.back()) else {
        return Trend::Flat;
    };
    if last.0 - first.0 < 5.0 {
        return Trend::Flat;
    }
    // The reserve is counted in whole segments: ±1 s over ten seconds is noise.
    let per_sec = (last.1 - first.1) / (last.0 - first.0);
    if per_sec > 0.1 {
        Trend::Up
    } else if per_sec < -0.1 {
        Trend::Down
    } else {
        Trend::Flat
    }
}

/// What the reserve preset should be right now: a one-channel override beats the saved setting.
pub fn effective_minutes(setting: u32, temporary: Option<u32>) -> u32 {
    temporary.unwrap_or(setting)
}

/// The one-channel choice after a tune: kept for the same channel (a re-tune), gone for another one.
pub fn temp_after_tune(temp: Option<u32>, same_channel: bool) -> Option<u32> {
    if same_channel { temp } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reserve_is_said_in_short_words() {
        assert_eq!(spoken(160), "2\u{a0}мин 40\u{a0}с");
        assert_eq!(spoken(180), "3\u{a0}мин");
        assert_eq!(spoken(40), "40\u{a0}с");
        assert_eq!(minutes_short(3), "3\u{a0}мин");
        // "около 2 минут", not "около 2 минуты"
        assert_eq!(minutes_after_about(2), "2\u{a0}минут");
        assert_eq!(minutes_after_about(1), "1\u{a0}минуты");
        assert_eq!(minutes_after_about(11), "11\u{a0}минут");
        assert_eq!(minutes_after_about(21), "21\u{a0}минуты");
        assert_eq!(minutes_after_about(5), "5\u{a0}минут");
    }

    #[test]
    fn one_channel_choice_ends_with_the_channel() {
        assert_eq!(temp_after_tune(Some(3), true), Some(3));
        assert_eq!(temp_after_tune(Some(3), false), None);
        assert_eq!(temp_after_tune(None, false), None);
    }

    #[test]
    fn depth_is_cut_by_the_disk() {
        // 10 min at 5 Mbit/s needs 375 MB, with the rewind part 562 MB.
        let ample = depth(10, 4 << 30, ASSUMED_KBIT);
        assert_eq!(
            ample,
            Depth {
                secs: 600,
                clamped: false
            }
        );
        let small = depth(30, 300 << 20, ASSUMED_KBIT);
        assert!(small.clamped && small.secs > 300 && small.secs < 500, "{small:?}");
        assert_eq!(depth(0, 4 << 30, ASSUMED_KBIT).secs, 0);
    }

    #[test]
    fn rebuffer_wait_stays_within_the_reserve() {
        assert_eq!(rebuffer_wait(60), 20);
        assert_eq!(rebuffer_wait(180), 60);
        assert_eq!(rebuffer_wait(1800), 120);
        assert_eq!(rebuffer_wait(10), 10);
    }

    #[test]
    fn words_and_clock() {
        assert_eq!(clock(160), "2:40");
        assert_eq!(clock(725), "12:05");
        assert_eq!(minutes_words(1), "1 минута");
        assert_eq!(minutes_words(3), "3 минуты");
        assert_eq!(minutes_words(10), "10 минут");
        assert_eq!(minutes_words(21), "21 минута");
        assert_eq!(minutes_words(11), "11 минут");
    }

    #[test]
    fn three_freezes_in_three_minutes_are_uncomfortable() {
        let mut w = StallWindow::default();
        let mut t = 0.0;
        for _ in 0..3 {
            w.feed(t, true, true);
            t += 2.0;
            w.feed(t, false, true);
            t += 10.0;
        }
        assert!(w.uncomfortable(t));
        // Old freezes leave the window.
        assert!(!w.uncomfortable(t + 400.0));
    }

    #[test]
    fn one_long_freeze_counts_while_it_lasts() {
        let mut w = StallWindow::default();
        w.feed(0.0, true, true);
        assert!(!w.uncomfortable(10.0));
        assert!(w.uncomfortable(26.0));
    }

    #[test]
    fn expected_waits_are_not_freezes() {
        let mut w = StallWindow::default();
        // Waiting that is not countable (grace time, own filling, pause) never opens a freeze.
        for i in 0..40 {
            w.feed(f64::from(i), true, false);
        }
        assert_eq!(w.verdict(40.0).count, 0);
        // A freeze that starts countable but ends inside the grace time is dropped.
        let mut w = StallWindow::default();
        w.feed(0.0, true, true);
        w.feed(3.0, false, false);
        assert_eq!(w.verdict(3.0).count, 0);
        // Sub-second blinks are noise.
        w.feed(5.0, true, true);
        w.feed(5.5, false, true);
        assert_eq!(w.verdict(6.0).count, 0);
    }

    #[test]
    fn trend_follows_the_sign() {
        let mk = |a: f64, b: f64| VecDeque::from([(0.0, a), (10.0, b)]);
        assert_eq!(trend(&mk(100.0, 110.0)), Trend::Up);
        assert_eq!(trend(&mk(100.0, 90.0)), Trend::Down);
        assert_eq!(trend(&mk(100.0, 100.5)), Trend::Flat);
        assert_eq!(trend(&VecDeque::from([(0.0, 5.0), (2.0, 50.0)])), Trend::Flat);
    }

    #[test]
    fn temporary_choice_beats_the_setting() {
        assert_eq!(effective_minutes(3, None), 3);
        assert_eq!(effective_minutes(3, Some(0)), 0);
        assert_eq!(effective_minutes(0, Some(10)), 10);
    }
}
