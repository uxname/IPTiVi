//! Words and colours of the player bar that need no window, so they can be tested:
//! the one line above the timeline, the status pill, the labels of the rewind buttons.
//! Units are short ("мин", "ч", "с") and glued to their numbers with a non-breaking space.

use crate::theme;

const NB: char = '\u{a0}';
/// Text on the dark-on-light pills: the page background (readable on orange).
const DARK_TEXT: u32 = theme::BG;
const WHITE: u32 = 0xFFFFFF;

/// "12 мин", "1 ч 5 мин", "меньше 1 мин". `round_up`: for "left" (a started minute still counts).
pub(super) fn span_short(secs: i64, round_up: bool) -> String {
    let secs = secs.max(0);
    let mins = if round_up { (secs + 59) / 60 } else { secs / 60 };
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, 0) => format!("меньше{NB}1{NB}мин"),
        (0, _) => format!("{m}{NB}мин"),
        (_, 0) => format!("{h}{NB}ч"),
        _ => format!("{h}{NB}ч {m}{NB}мин"),
    }
}

/// The programme the bar talks about (times already shifted to the wall clock).
pub(super) struct Programme<'a> {
    pub(super) title: &'a str,
    pub(super) start: i64,
    pub(super) end: i64,
    /// Made up by the app for a channel without a guide (half-hour slots): no countdown for it.
    pub(super) synthetic: bool,
}

/// The line above the timeline: "Новости · 22:55–23:55 · осталось 12 мин"; in an archive recording
/// "Новости · 22:55–23:55 · пройдено 12 мин · осталось 43 мин". `archive_wall` is the moment shown on the
/// screen (only in a recording), `now` the clock. Empty when there is nothing to say.
pub(super) fn info_line(p: Option<&Programme>, archive_wall: Option<i64>, now: i64, hhmm: fn(i64) -> String) -> String {
    let Some(p) = p else {
        return String::new();
    };
    if p.synthetic {
        // No guide: only the time of day, never a countdown.
        return archive_wall.map_or(String::new(), |w| format!("Архив · {}", hhmm(w)));
    }
    let mut parts = vec![p.title.to_string(), format!("{}–{}", hhmm(p.start), hhmm(p.end))];
    match archive_wall {
        Some(w) => {
            parts.push(format!("пройдено {}", span_short(w - p.start, false)));
            parts.push(format!("осталось {}", span_short(p.end - w, true)));
        }
        None if p.end > now => parts.push(format!("осталось {}", span_short(p.end - now, true))),
        None => {}
    }
    parts.join(" · ")
}

/// What decides the pill.
pub(super) struct PillInput {
    pub(super) reconnecting: bool,
    pub(super) buffering: bool,
    pub(super) reserve_filling: bool,
    pub(super) archive: bool,
    pub(super) paused: bool,
    /// "Запас 2 мин 40 с" while the reserve plays.
    pub(super) reserve_label: Option<String>,
}

/// A coloured word on the left of the info line. Live has no pill: the grey "В эфире" button says it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Pill {
    pub(super) label: String,
    pub(super) fill: u32,
    pub(super) text: u32,
    /// A spinner next to the word (waiting).
    pub(super) spinner: bool,
}

pub(super) fn status_pill(i: &PillInput) -> Option<Pill> {
    let pill = |label: &str, fill: u32, text: u32, spinner: bool| {
        Some(Pill {
            label: label.to_string(),
            fill,
            text,
            spinner,
        })
    };
    if i.reconnecting {
        pill("НЕТ СВЯЗИ", theme::ERROR_FILL, WHITE, false)
    } else if i.buffering && i.reserve_filling {
        pill("ЗАПАС", theme::OK_FILL, WHITE, true)
    } else if i.buffering {
        pill("ЗАГРУЗКА", theme::PAUSE, DARK_TEXT, true)
    } else if i.archive {
        pill("АРХИВ", theme::OK_FILL, WHITE, false)
    } else if i.paused {
        pill("ПАУЗА", theme::PAUSE, DARK_TEXT, false)
    } else {
        i.reserve_label
            .as_deref()
            .and_then(|l| pill(l, theme::OK_FILL, WHITE, false))
    }
}

/// Label of a rewind button when there is room for words. In a recording the stream is cut into
/// pieces of about ten seconds, so the number would promise too much: only the word.
pub(super) fn seek_label(word: &str, secs: Option<i64>, exact: bool) -> String {
    match secs {
        Some(n) if exact => format!("{word} {n}{NB}с"),
        _ => word.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hhmm(ts: i64) -> String {
        format!("{:02}:{:02}", ts / 3600 % 24, ts / 60 % 60)
    }
    const H: i64 = 3600;

    #[test]
    fn spans_use_short_units_and_round_the_way_they_are_used() {
        assert_eq!(span_short(12 * 60, true), "12\u{a0}мин");
        assert_eq!(span_short(12 * 60 + 5, true), "13\u{a0}мин"); // a started minute is still left
        assert_eq!(span_short(12 * 60 + 59, false), "12\u{a0}мин"); // passed: whole minutes only
        assert_eq!(span_short(3600, true), "1\u{a0}ч");
        assert_eq!(span_short(3600 + 5 * 60, true), "1\u{a0}ч 5\u{a0}мин");
        assert_eq!(span_short(20, false), "меньше\u{a0}1\u{a0}мин");
        assert_eq!(span_short(-5, true), "меньше\u{a0}1\u{a0}мин");
    }

    #[test]
    fn live_line_counts_down_and_a_recording_shows_both_sides() {
        let p = Programme {
            title: "Новости",
            start: 22 * H + 55 * 60,
            end: 23 * H + 55 * 60,
            synthetic: false,
        };
        let now = 23 * H + 43 * 60;
        assert_eq!(
            info_line(Some(&p), None, now, hhmm),
            "Новости · 22:55–23:55 · осталось 12\u{a0}мин"
        );
        assert_eq!(
            info_line(Some(&p), Some(23 * H + 7 * 60), now, hhmm),
            "Новости · 22:55–23:55 · пройдено 12\u{a0}мин · осталось 48\u{a0}мин"
        );
        // the programme is over (a stale guide): no negative countdown
        assert_eq!(info_line(Some(&p), None, 24 * H, hhmm), "Новости · 22:55–23:55");
        assert_eq!(info_line(None, None, now, hhmm), "");
    }

    #[test]
    fn no_guide_means_no_countdown() {
        let p = Programme {
            title: "Эфир",
            start: 22 * H,
            end: 22 * H + 1800,
            synthetic: true,
        };
        assert_eq!(info_line(Some(&p), Some(22 * H + 600), 23 * H, hhmm), "Архив · 22:10");
        assert_eq!(info_line(Some(&p), None, 22 * H + 600, hhmm), "");
    }

    fn input() -> PillInput {
        PillInput {
            reconnecting: false,
            buffering: false,
            reserve_filling: false,
            archive: false,
            paused: false,
            reserve_label: None,
        }
    }

    #[test]
    fn live_has_no_pill_and_the_other_states_keep_their_words() {
        assert_eq!(status_pill(&input()), None);
        let label = |i: PillInput| status_pill(&i).map(|p| p.label);
        assert_eq!(
            label(PillInput {
                paused: true,
                ..input()
            })
            .as_deref(),
            Some("ПАУЗА")
        );
        assert_eq!(
            label(PillInput {
                archive: true,
                ..input()
            })
            .as_deref(),
            Some("АРХИВ")
        );
        assert_eq!(
            label(PillInput {
                buffering: true,
                ..input()
            })
            .as_deref(),
            Some("ЗАГРУЗКА")
        );
        assert_eq!(
            label(PillInput {
                buffering: true,
                reserve_filling: true,
                ..input()
            })
            .as_deref(),
            Some("ЗАПАС")
        );
        assert_eq!(
            label(PillInput {
                reconnecting: true,
                paused: true,
                ..input()
            })
            .as_deref(),
            Some("НЕТ СВЯЗИ")
        );
        let reserve = PillInput {
            reserve_label: Some("Запас 2\u{a0}мин".into()),
            ..input()
        };
        assert_eq!(label(reserve).as_deref(), Some("Запас 2\u{a0}мин"));
    }

    fn lin(c: u32) -> f64 {
        let c = c as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn lum(h: u32) -> f64 {
        0.2126 * lin(h >> 16 & 255) + 0.7152 * lin(h >> 8 & 255) + 0.0722 * lin(h & 255)
    }

    #[test]
    fn pill_text_reads_on_its_fill() {
        let mut states = vec![];
        for (r, b, f, a, p) in [
            (true, false, false, false, false),
            (false, true, true, false, false),
            (false, true, false, false, false),
            (false, false, false, true, false),
            (false, false, false, false, true),
        ] {
            states.push(PillInput {
                reconnecting: r,
                buffering: b,
                reserve_filling: f,
                archive: a,
                paused: p,
                reserve_label: None,
            });
        }
        states.push(PillInput {
            reserve_label: Some("Запас".into()),
            ..input()
        });
        for s in states {
            let p = status_pill(&s).unwrap();
            let (x, y) = (lum(p.fill), lum(p.text));
            let c = (x.max(y) + 0.05) / (x.min(y) + 0.05);
            assert!(c >= 4.5, "{}: contrast {c:.2}", p.label);
        }
    }

    #[test]
    fn rewind_labels_promise_seconds_only_when_exact() {
        assert_eq!(seek_label("Назад", Some(15), true), "Назад 15\u{a0}с");
        assert_eq!(seek_label("Назад", Some(15), false), "Назад");
        assert_eq!(seek_label("Вперёд", None, true), "Вперёд");
    }
}
