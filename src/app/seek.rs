pub(super) fn format_signed_delta(delta_secs: i64) -> String {
    let sign = if delta_secs < 0 { "−" } else { "+" };
    let abs = delta_secs.abs();
    let h = abs / 3600;
    let m = (abs % 3600) / 60;
    let s = abs % 60;
    if h > 0 {
        format!("{sign}{h}ч {m:02}м")
    } else if m > 0 {
        format!("{sign}{m}м {s:02}с")
    } else {
        format!("{sign}{s}с")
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
}

/// Seconds the buttons move, at most `step` and never a useless 1-2 s; `None` = the button is hidden.
/// The labels show these numbers, so they tell the truth ("Назад 8 с" when only 8 s are left).
pub(super) fn seek_amounts(s: &SeekState, step: i64) -> (Option<i64>, Option<i64>) {
    let fit = |x: i64| (x >= 3).then_some(x.min(step));
    let buffer = |x: Option<f64>| x.and_then(|v| fit(v as i64));
    if s.archive {
        (
            s.retention_left.map_or(Some(step), fit),
            s.behind_live.map_or(Some(step), fit),
        )
    } else if s.has_archive {
        // Live or paused with an archive: back always works (the archive); forward only in the buffer.
        (Some(step), if s.paused { buffer(s.buffer_forward) } else { None })
    } else if s.paused {
        (buffer(s.buffer_back), buffer(s.buffer_forward))
    } else {
        (buffer(s.buffer_back), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            }
        }
    }
}
