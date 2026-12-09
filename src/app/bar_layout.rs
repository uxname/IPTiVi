//! Which parts of the bottom control row fit into the window. The row never draws past the window
//! edge: when the estimate says it is too wide, the least important parts shrink or go, step by step.
//! All sizes are in interface pixels at scale 1 (the real width is divided by `ui_k` first).
//! The live button ("К эфиру" when behind, a calm "В эфире" in live) has ONE fixed width and keeps its
//! place, so the transport (back, pause, forward) never moves when the state changes; the bright one is
//! never dropped, in a very narrow window it shrinks to its dot. The rewind slots keep their size too
//! (an unavailable one is drawn dim, not removed).

use super::seek::LiveButton;

/// Live button with words: wide enough for the longer of "К эфиру" / "В эфире" (dot, gap, 7 letters, padding).
pub(super) const LIVE_W: f32 = 132.0;
/// Rewind button with words / only the arrow.
pub(super) const SEEK_W: f32 = 148.0;
pub(super) const SEEK_ICON_W: f32 = 46.0;
const PAUSE_W: f32 = 54.0;
/// Padding and border of the rounded box around back / pause / forward.
const TRANSPORT_PAD: f32 = 20.0;
/// Volume: round buttons (also the height of the slider's click zone), the "100%" text, slider widths.
pub(super) const VOL_BTN: f32 = 44.0;
pub(super) const VOL_TEXT_W: f32 = 52.0;
/// Width of the exit-from-full-screen chip: icon, gap, 23 letters, padding.
const EXIT_FS_W: f32 = 276.0;

/// How much of the volume control is drawn: the slider only narrows, "−" and "+" go last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VolumeSize {
    Wide,
    Mid,
    /// Speaker, a short slider and the number (no "−" / "+": the keys and the slider remain).
    Compact,
}

impl VolumeSize {
    pub(super) fn slider_w(self) -> f32 {
        match self {
            Self::Wide => 140.0,
            Self::Mid => 90.0,
            Self::Compact => 84.0,
        }
    }
    pub(super) fn plus_minus(self) -> bool {
        self != Self::Compact
    }
    fn width(self) -> f32 {
        // speaker + slider + number, + two buttons; gaps 4 px; box padding and border 10 px
        let (items, buttons) = if self.plus_minus() { (5.0, 3.0) } else { (3.0, 1.0) };
        buttons * VOL_BTN + self.slider_w() + VOL_TEXT_W + (items - 1.0) * 4.0 + 10.0
    }
}

/// What the row would show if there were room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BarWants {
    pub(super) fullscreen_chip: bool,
    pub(super) other_chip: bool,
    pub(super) prev_chip: bool,
    pub(super) live: LiveButton,
    pub(super) fav_button: bool,
}

/// What is really drawn. Always shown: back / play-pause / forward, the volume, the guide button, full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BarLayout {
    pub(super) seek_labels: bool,
    pub(super) volume: VolumeSize,
    pub(super) fav_label: bool,
    pub(super) guide_label: bool,
    pub(super) fullscreen_chip: bool,
    /// Full screen only: opens the channel list over the picture (goes before the exit chip).
    pub(super) channels_chip: bool,
    pub(super) prev_chip: bool,
    pub(super) other_chip: bool,
    pub(super) live: LiveButton,
    /// Only the dot, no words (the last thing that gives way).
    pub(super) live_short: bool,
    pub(super) fav_button: bool,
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
    /// Widths of the drawn parts from left to right, and the index of the transport among them.
    fn parts(&self) -> (Vec<f32>, usize) {
        let seek = if self.seek_labels { SEEK_W } else { SEEK_ICON_W };
        let mut parts = Vec::new();
        if self.fullscreen_chip {
            parts.push(EXIT_FS_W);
        }
        if self.channels_chip {
            parts.push(chip(6.0));
        }
        if self.other_chip {
            parts.push(chip(12.0));
        }
        if self.prev_chip {
            parts.push(chip(13.0));
        }
        if self.live != LiveButton::Hidden {
            // the dot and the words in one fixed width, or just the round dot button
            parts.push(if self.live_short { 46.0 } else { LIVE_W });
        }
        let transport = parts.len();
        // transport: back, play/pause, forward in one rounded box (the slots never disappear)
        parts.push(seek * 2.0 + PAUSE_W + TRANSPORT_PAD);
        parts.push(self.volume.width());
        if self.fav_button {
            parts.push(if self.fav_label { 142.0 } else { 46.0 });
        }
        parts.push(if self.guide_label { 146.0 } else { 46.0 });
        parts.push(46.0); // full screen
        (parts, transport)
    }

    /// Estimated width of the row in interface pixels (before the safety margin).
    fn width(&self) -> f32 {
        let (parts, _) = self.parts();
        parts.iter().sum::<f32>() + GAP * (parts.len() as f32 - 1.0)
    }

    /// Where the middle of the transport lies, in interface pixels from the left edge of a window
    /// `base_w` wide (the row is centred). The pause button sits in the middle of the transport.
    #[cfg(test)]
    fn transport_center(&self, base_w: f32) -> f32 {
        let (parts, t) = self.parts();
        let total = self.width();
        let before: f32 = parts[..t].iter().map(|w| w + GAP).sum();
        (base_w - total) / 2.0 + before + parts[t] / 2.0
    }

    /// Everything wanted, then fewer details until it fits `base_w`.
    pub(super) fn for_width(base_w: f32, w: &BarWants) -> Self {
        let mut l = Self {
            seek_labels: true,
            volume: VolumeSize::Wide,
            fav_label: true,
            guide_label: true,
            fullscreen_chip: w.fullscreen_chip,
            channels_chip: w.fullscreen_chip,
            prev_chip: w.prev_chip,
            other_chip: w.other_chip,
            live: w.live,
            live_short: false,
            fav_button: w.fav_button,
        };
        // Least important first: words on the seek buttons, the length of the volume slider (then its
        // "−" / "+"), words on the star and the guide, then whole buttons (the window toggle, the calm
        // "в эфире", previous channel, star, other channel); last the words on the bright live button.
        // The bright live button itself stays.
        let steps: [fn(&mut Self); 12] = [
            |l| l.seek_labels = false,
            |l| l.volume = VolumeSize::Mid,
            |l| l.volume = VolumeSize::Compact,
            |l| l.fav_label = false,
            |l| l.guide_label = false,
            |l| l.fullscreen_chip = false, // the round full-screen button on the right also exits
            |l| l.channels_chip = false,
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
    };
    const CALM: BarWants = BarWants {
        live: LiveButton::InLive,
        ..ALL
    };
    /// The scale the app can really reach: the user's 1.0-2.0 times the window's 1.0-3.0 (see `scale.rs`).
    const SCALES: [f32; 8] = [1.0, 1.25, 1.5, 1.7, 2.0, 3.0, 4.5, 6.0];

    /// Every (window width, scale) the app can be in: the interface width is never below 640.
    fn every_case(mut f: impl FnMut(i32, f32, f32)) {
        for w in (640..=3840).step_by(10) {
            for k in SCALES {
                let base = w as f32 / k;
                if base >= 640.0 {
                    f(w, k, base);
                }
            }
        }
    }

    #[test]
    fn the_row_fits_at_every_width_with_every_button_wanted() {
        every_case(|w, k, base| {
            let l = BarLayout::for_width(base, &ALL);
            let need = l.width() * SAFETY;
            assert!(
                need <= base - MARGIN,
                "overflows at {w} (k={k}): {need} > {}",
                base - MARGIN
            );
        });
    }

    #[test]
    fn the_calm_state_fits_too_and_the_bright_live_button_always_stays() {
        every_case(|w, k, base| {
            for wants in [&ALL, &CALM] {
                let l = BarLayout::for_width(base, wants);
                assert!(l.width() * SAFETY <= base - MARGIN, "overflows at {w} (k={k})");
            }
            assert_eq!(
                BarLayout::for_width(base, &ALL).live,
                LiveButton::Behind,
                "dropped at {w} (k={k})"
            );
        });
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
    fn the_volume_slider_narrows_and_keeps_a_click_zone() {
        assert_eq!(
            BarLayout::for_width(
                1920.0,
                &BarWants {
                    fullscreen_chip: false,
                    ..ALL
                }
            )
            .volume,
            VolumeSize::Wide
        );
        assert_eq!(BarLayout::for_width(640.0, &ALL).volume, VolumeSize::Compact);
        for v in [VolumeSize::Wide, VolumeSize::Mid, VolumeSize::Compact] {
            assert!(v.slider_w() >= 80.0);
        }
        assert!(VolumeSize::Wide.width() > VolumeSize::Mid.width());
        assert!(VolumeSize::Mid.width() > VolumeSize::Compact.width());
    }

    #[test]
    fn the_pause_button_stays_put_between_live_and_behind() {
        every_case(|w, k, base| {
            let calm = BarLayout::for_width(base, &CALM);
            let behind = BarLayout::for_width(base, &ALL);
            // Same parts in both states (the calm button may have been dropped in a narrow window).
            if calm.live != LiveButton::Hidden
                && calm
                    == (BarLayout {
                        live: LiveButton::InLive,
                        ..behind
                    })
            {
                let d = calm.transport_center(base) - behind.transport_center(base);
                assert!(d.abs() < 0.01, "moves by {d} at {w} (k={k})");
            }
        });
        // and the bright live button is as wide as the calm one at the same layout
        let (a, _) = BarLayout::for_width(1920.0, &ALL).parts();
        let (b, _) = BarLayout::for_width(1920.0, &CALM).parts();
        assert_eq!(a, b);
    }

    #[test]
    fn the_live_button_is_wide_enough_for_its_words() {
        // dot 18 + gap 8 + padding 32 + border 2 + seven letters at about 9.5 px
        const { assert!(LIVE_W >= 18.0 + 8.0 + 32.0 + 2.0 + 7.0 * 9.5) };
    }

    #[test]
    fn wide_windows_keep_everything_and_narrow_ones_lose_details_first() {
        let wide = BarLayout::for_width(2400.0, &ALL);
        assert!(wide.seek_labels && wide.fav_label && wide.guide_label && wide.prev_chip);
        assert_eq!(wide.volume, VolumeSize::Wide);
        let mid = BarLayout::for_width(1100.0, &ALL);
        assert!(!mid.seek_labels);
        let narrow = BarLayout::for_width(800.0, &ALL);
        assert!(!narrow.guide_label && !narrow.fav_label && !narrow.fullscreen_chip);
    }
}
