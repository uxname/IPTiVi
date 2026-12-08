//! Which parts of the bottom control row fit into the window. The row never draws past the window
//! edge: when the estimate says it is too wide, the least important parts shrink or go, step by step.
//! All sizes are in interface pixels at scale 1 (the real width is divided by `ui_k` first).
//! The live button ("К эфиру" when behind, a calm "В эфире" in live) keeps its place; the bright one is
//! never dropped, in a very narrow window it shrinks to its dot.

use super::seek::LiveButton;

/// What the row would show if there were room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BarWants {
    pub(super) fullscreen_chip: bool,
    pub(super) other_chip: bool,
    pub(super) prev_chip: bool,
    pub(super) live: LiveButton,
    pub(super) fav_button: bool,
    pub(super) can_back: bool,
    pub(super) can_forward: bool,
}

/// What is really drawn. Always shown: play/pause, the volume, the guide button, full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BarLayout {
    pub(super) seek_labels: bool,
    pub(super) volume_steps: bool,
    pub(super) fav_label: bool,
    pub(super) guide_label: bool,
    pub(super) fullscreen_chip: bool,
    pub(super) prev_chip: bool,
    pub(super) other_chip: bool,
    pub(super) live: LiveButton,
    /// Only the dot, no words (the last thing that gives way).
    pub(super) live_short: bool,
    pub(super) fav_button: bool,
    pub(super) can_back: bool,
    pub(super) can_forward: bool,
}

/// Room kept free at the sides: the row padding plus a little (a text estimate can be off).
const MARGIN: f32 = 48.0;
/// Estimates run 8 % wide so that a real font a bit wider than expected still fits.
const SAFETY: f32 = 1.08;
const GAP: f32 = 8.0;

fn chip(chars: f32) -> f32 {
    32.0 + chars * 9.5
}

impl BarLayout {
    /// Estimated width of the row in interface pixels (before the safety margin).
    fn width(&self) -> f32 {
        let seek = |on: bool| {
            if self.seek_labels {
                143.0
            } else if on {
                46.0
            } else {
                0.0
            }
        };
        let mut parts = vec![
            // transport: back, play/pause, forward in one rounded box
            seek(self.can_back) + 54.0 + seek(self.can_forward) + 20.0,
            if self.volume_steps { 331.0 } else { 190.0 },
            if self.guide_label { 146.0 } else { 46.0 },
            46.0, // full screen
        ];
        if self.fullscreen_chip {
            parts.push(chip(13.0));
        }
        if self.other_chip {
            parts.push(chip(12.0));
        }
        if self.prev_chip {
            parts.push(chip(13.0));
        }
        if self.live != LiveButton::Hidden {
            // dot + "К эфиру" / "В эфире" (7 letters), or just the round dot button
            parts.push(if self.live_short { 46.0 } else { chip(7.0) + 20.0 });
        }
        if self.fav_button {
            parts.push(if self.fav_label { 142.0 } else { 46.0 });
        }
        parts.iter().sum::<f32>() + GAP * (parts.len() as f32 - 1.0)
    }

    /// Everything wanted, then fewer details until it fits `base_w`.
    pub(super) fn for_width(base_w: f32, w: &BarWants) -> Self {
        let mut l = Self {
            seek_labels: true,
            volume_steps: base_w >= 1200.0,
            fav_label: true,
            guide_label: true,
            fullscreen_chip: w.fullscreen_chip,
            prev_chip: w.prev_chip,
            other_chip: w.other_chip,
            live: w.live,
            live_short: false,
            fav_button: w.fav_button,
            can_back: w.can_back,
            can_forward: w.can_forward,
        };
        // Least important first: words on the seek buttons, volume steps, words on the star and the
        // guide, then whole buttons (the window toggle, the calm "в эфире", previous channel, star, other
        // channel); last the words on the bright live button. The bright live button itself stays.
        let steps: [fn(&mut Self); 10] = [
            |l| l.seek_labels = false,
            |l| l.volume_steps = false,
            |l| l.fav_label = false,
            |l| l.guide_label = false,
            |l| l.fullscreen_chip = false,
            |l| {
                if l.live == LiveButton::InLive {
                    l.live = LiveButton::Hidden;
                }
            },
            |l| l.prev_chip = false,
            |l| l.fav_button = false,
            |l| l.other_chip = false,
            |l| l.live_short = true,
        ];
        let room = base_w - MARGIN;
        for step in steps {
            if l.width() * SAFETY <= room {
                break;
            }
            step(&mut l);
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: BarWants = BarWants {
        fullscreen_chip: true,
        other_chip: true,
        prev_chip: true,
        live: LiveButton::Behind,
        fav_button: true,
        can_back: true,
        can_forward: true,
    };
    const CALM: BarWants = BarWants {
        live: LiveButton::InLive,
        ..ALL
    };

    #[test]
    fn the_row_fits_at_every_width_with_every_button_wanted() {
        for w in (640..=3840).step_by(10) {
            for k in [1.0, 1.25, 1.5] {
                let base = w as f32 / k;
                if base < 640.0 {
                    continue;
                }
                let l = BarLayout::for_width(base, &ALL);
                let need = l.width() * SAFETY;
                assert!(
                    need <= base - MARGIN,
                    "overflows at {w} (k={k}): {need} > {}",
                    base - MARGIN
                );
            }
        }
    }

    #[test]
    fn the_calm_state_fits_too_and_the_bright_live_button_always_stays() {
        for w in (640..=3840).step_by(10) {
            for k in [1.0, 1.25, 1.5] {
                let base = w as f32 / k;
                if base < 640.0 {
                    continue;
                }
                for wants in [&ALL, &CALM] {
                    let l = BarLayout::for_width(base, wants);
                    assert!(l.width() * SAFETY <= base - MARGIN, "overflows at {w} (k={k})");
                }
                assert_eq!(
                    BarLayout::for_width(base, &ALL).live,
                    LiveButton::Behind,
                    "dropped at {w} (k={k})"
                );
            }
        }
        // wide: words on the live button; the narrowest: only the dot
        assert!(!BarLayout::for_width(1920.0, &ALL).live_short);
        assert!(BarLayout::for_width(640.0, &ALL).live_short);
        // the calm "в эфире" gives way only after the window toggle is gone
        for base in (640..1400).step_by(20) {
            let l = BarLayout::for_width(base as f32, &CALM);
            if l.live == LiveButton::Hidden {
                assert!(!l.fullscreen_chip, "at {base}");
            }
        }
    }

    #[test]
    fn the_essentials_are_never_dropped() {
        for base in [640.0, 800.0, 900.0] {
            let l = BarLayout::for_width(base, &ALL);
            assert!(l.can_back && l.can_forward);
        }
    }

    #[test]
    fn wide_windows_keep_everything_and_narrow_ones_lose_details_first() {
        let wide = BarLayout::for_width(1920.0, &ALL);
        assert!(wide.seek_labels && wide.volume_steps && wide.fav_label && wide.guide_label && wide.prev_chip);
        let mid = BarLayout::for_width(1100.0, &ALL);
        assert!(!mid.volume_steps && !mid.seek_labels);
        let narrow = BarLayout::for_width(800.0, &ALL);
        assert!(!narrow.guide_label && !narrow.fav_label && !narrow.fullscreen_chip);
    }
}
