pub(super) fn format_signed_delta(delta_secs: i64) -> String {
    let sign = if delta_secs < 0 { "−" } else { "+" };
    let abs = delta_secs.abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    let s = abs % 60;
    // short units glued to the numbers with a non-breaking space
    if h > 0 {
        format!("{sign}{h}\u{a0}ч {m}\u{a0}мин")
    } else if m > 0 {
        format!("{sign}{m}\u{a0}мин {s}\u{a0}с")
    } else {
        format!("{sign}{s}\u{a0}с")
    }
}

/// Which rewind buttons make sense: (back, forward). Back needs an archive, an archive stream or a pause;
/// forward only exists while we are behind the live picture.
/// What the "back" and "forward" buttons can really do right now.
pub(super) struct SeekState {
    pub(super) archive: bool,
    pub(super) paused: bool,
    pub(super) has_archive: bool,
    /// Recording: seconds between the picture and the live picture.
    pub(super) behind_live: Option<i64>,
    /// Recording: seconds back to the oldest moment the provider still keeps.
    pub(super) retention_left: Option<i64>,
    /// The player's own buffer: seconds behind and ahead of the picture.
    pub(super) buffer_back: Option<f64>,
    pub(super) buffer_forward: Option<f64>,
    /// Live (not a recording): how far the picture is behind the live edge (see `behind_live`).
    pub(super) behind_buffer: Option<i64>,
}

/// Seconds the buttons move, at most `step` and never a useless 1-2 s; `None` = the button is hidden.
/// The labels show these numbers, so they tell the truth ("Назад 8 с" when only 8 s are left).
pub(super) fn seek_amounts(s: &SeekState, step: i64) -> (Option<i64>, Option<i64>) {
    let fit = |x: i64| (x >= 3).then_some(x.min(step));
    let buffer = |x: Option<f64>| x.and_then(|v| fit(v as i64));
    // Forward inside the buffer exists on a pause and after a rewind inside the buffer (behind the edge).
    let forward_in_buffer = s.paused || s.behind_buffer.is_some();
    if s.archive {
        (
            s.retention_left.map_or(Some(step), fit),
            s.behind_live.map_or(Some(step), fit),
        )
    } else if s.has_archive {
        // Live or paused with an archive: back always works (the archive); forward only in the buffer.
        (
            Some(step),
            if forward_in_buffer {
                buffer(s.buffer_forward)
            } else {
                None
            },
        )
    } else if forward_in_buffer {
        (buffer(s.buffer_back), buffer(s.buffer_forward))
    } else {
        (buffer(s.buffer_back), None)
    }
}

/// Behind the live edge by less than this is "live": the player always runs a little behind it.
pub(super) const BEHIND_MIN_SECS: i64 = 5;

/// Seconds the live edge is ahead of the picture, from the moment the viewer left it (a pause, a rewind
/// in the buffer): the edge moves on in real time while the picture stands still or goes back.
/// `mark_pos` is the picture position at that moment, `elapsed` the seconds since, `pos` the position now.
pub(super) fn lag_from_mark(mark_pos: f64, elapsed: f64, pos: f64) -> f64 {
    mark_pos + elapsed - pos
}

/// What decides "behind the live edge": a recording, the reserve (forward cache), the left-the-edge mark.
pub(super) struct LagInputs {
    pub(super) archive: bool,
    /// A recording: seconds between the live picture and the one on screen (None = not known yet).
    pub(super) archive_lag: Option<i64>,
    /// Seconds stored ahead of the picture while the reserve is on (0 without it).
    pub(super) reserve_lag: i64,
    /// Seconds from `lag_from_mark` (0 when the viewer has not left the edge).
    pub(super) mark_lag: f64,
}

/// `Some(seconds)` when the viewer is behind the live edge (always for a recording), `None` in live.
pub(super) fn behind_live(i: &LagInputs) -> Option<i64> {
    if i.archive {
        return Some(i.archive_lag.unwrap_or(0).max(0));
    }
    let lag = i.reserve_lag.max(i.mark_lag.round() as i64);
    (lag >= BEHIND_MIN_SECS).then_some(lag)
}

/// The state of the live button in the bar: stays in place, only its look changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LiveButton {
    /// No channel on screen.
    Hidden,
    /// Live: a calm grey "В эфире".
    InLive,
    /// Behind: a bright "К эфиру" that jumps to live.
    Behind,
}

pub(super) fn live_button(has_channel: bool, behind: Option<i64>) -> LiveButton {
    match (has_channel, behind) {
        (false, _) => LiveButton::Hidden,
        (true, None) => LiveButton::InLive,
        (true, Some(_)) => LiveButton::Behind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_difference_uses_short_units() {
        assert_eq!(format_signed_delta(-95), "−1\u{a0}мин 35\u{a0}с");
        assert_eq!(format_signed_delta(42), "+42\u{a0}с");
        assert_eq!(format_signed_delta(3600 + 5 * 60), "+1\u{a0}ч 5\u{a0}мин");
    }

    #[test]
    fn rewind_buttons_follow_the_rules() {
        let base = SeekState {
            archive: false,
            paused: false,
            has_archive: false,
            behind_live: None,
            retention_left: None,
            buffer_back: None,
            buffer_forward: None,
            behind_buffer: None,
        };
        // live without an archive: only what the buffer holds, never forward
        let live = SeekState {
            buffer_back: Some(8.4),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&live, 15), (Some(8), None));
        assert_eq!(
            seek_amounts(
                &SeekState {
                    buffer_back: Some(40.0),
                    ..base_copy(&base)
                },
                15
            ),
            (Some(15), None)
        );
        assert_eq!(
            seek_amounts(
                &SeekState {
                    buffer_back: Some(2.0),
                    ..base_copy(&base)
                },
                15
            ),
            (None, None)
        );
        assert_eq!(seek_amounts(&base_copy(&base), 15), (None, None)); // nothing known: nothing offered
        // live with an archive: back is always 15, no forward
        assert_eq!(
            seek_amounts(
                &SeekState {
                    has_archive: true,
                    ..base_copy(&base)
                },
                15
            ),
            (Some(15), None)
        );
        // pause: forward is limited by what is buffered ahead
        let paused = SeekState {
            paused: true,
            buffer_back: Some(30.0),
            buffer_forward: Some(5.0),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&paused, 15), (Some(15), Some(5)));
        // recording: forward stops where live begins, back where the provider's memory ends
        let rec = SeekState {
            archive: true,
            behind_live: Some(9),
            retention_left: Some(4),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&rec, 15), (Some(4), Some(9)));
        let at_live = SeekState {
            archive: true,
            behind_live: Some(1),
            ..base_copy(&base)
        };
        assert_eq!(seek_amounts(&at_live, 15), (Some(15), None));
        // helper: SeekState is not Copy, copy by fields
        fn base_copy(b: &SeekState) -> SeekState {
            SeekState {
                archive: b.archive,
                paused: b.paused,
                has_archive: b.has_archive,
                behind_live: b.behind_live,
                retention_left: b.retention_left,
                buffer_back: b.buffer_back,
                buffer_forward: b.buffer_forward,
                behind_buffer: b.behind_buffer,
            }
        }
    }

    #[test]
    fn forward_exists_after_a_rewind_inside_the_buffer() {
        let s = |behind: Option<i64>, fwd: f64, archive: bool| SeekState {
            archive: false,
            paused: false,
            has_archive: archive,
            behind_live: None,
            retention_left: None,
            buffer_back: Some(60.0),
            buffer_forward: Some(fwd),
            behind_buffer: behind,
        };
        // at live nothing is offered forward, even with some readahead in the buffer
        assert_eq!(seek_amounts(&s(None, 20.0, false), 15), (Some(15), None));
        // behind the edge: forward up to what the buffer holds
        assert_eq!(seek_amounts(&s(Some(40), 20.0, false), 15), (Some(15), Some(15)));
        assert_eq!(seek_amounts(&s(Some(40), 6.0, true), 15), (Some(15), Some(6)));
        assert_eq!(seek_amounts(&s(Some(40), 1.0, false), 15), (Some(15), None));
    }

    #[test]
    fn lag_grows_while_the_picture_stands_and_shrinks_when_it_catches_up() {
        // left the edge at position 100 s; 30 s later the picture is still at 100: 30 s behind
        assert_eq!(lag_from_mark(100.0, 30.0, 100.0), 30.0);
        // went back 20 s and plays on for 10 s: the edge moved 10 s, the picture moved 10 s: 20 s behind
        assert_eq!(lag_from_mark(100.0, 10.0, 90.0), 20.0);
        // caught up: not behind (negative means the picture is ahead of the old mark: re-sync)
        assert!(lag_from_mark(100.0, 0.0, 101.0) < 0.0);
    }

    #[test]
    fn behind_live_has_one_rule_for_every_cause() {
        let inp = |archive: bool, al: Option<i64>, rl: i64, ml: f64| LagInputs {
            archive,
            archive_lag: al,
            reserve_lag: rl,
            mark_lag: ml,
        };
        assert_eq!(behind_live(&inp(false, None, 0, 0.0)), None);
        assert_eq!(behind_live(&inp(false, None, 0, 4.4)), None); // the player's usual latency is not "behind"
        assert_eq!(behind_live(&inp(false, None, 0, 5.0)), Some(5));
        assert_eq!(behind_live(&inp(false, None, 180, 0.0)), Some(180)); // the reserve
        assert_eq!(behind_live(&inp(false, None, 180, 200.0)), Some(200)); // rewound inside it
        // a recording is always "behind", even when the lag is not known yet
        assert_eq!(behind_live(&inp(true, None, 0, 0.0)), Some(0));
        assert_eq!(behind_live(&inp(true, Some(90), 0, 0.0)), Some(90));
    }

    #[test]
    fn the_live_button_changes_look_not_place() {
        assert_eq!(live_button(false, None), LiveButton::Hidden);
        assert_eq!(live_button(true, None), LiveButton::InLive);
        assert_eq!(live_button(true, Some(40)), LiveButton::Behind);
    }
}
