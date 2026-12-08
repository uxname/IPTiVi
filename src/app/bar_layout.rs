//! Which parts of the bottom control row fit into the window. The row never draws past the window
//! edge: when the estimate says it is too wide, the least important parts shrink or go, step by step.
//! All sizes are in interface pixels at scale 1 (the real width is divided by `ui_k` first).

/// What the row would show if there were room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct BarWants {
    pub(super) fullscreen_chip: bool,
    pub(super) other_chip: bool,
    pub(super) prev_chip: bool,
    pub(super) live_chip: bool,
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
    pub(super) live_chip: bool,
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
        if self.live_chip {
            parts.push(chip(13.0));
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
            live_chip: w.live_chip,
            fav_button: w.fav_button,
            can_back: w.can_back,
            can_forward: w.can_forward,
        };
        // Least important first: words on the seek buttons, volume steps, words on the star and the
        // guide, then whole buttons (the window toggle, previous channel, star, other channel, live).
        let steps: [fn(&mut Self); 9] = [
            |l| l.seek_labels = false,
            |l| l.volume_steps = false,
            |l| l.fav_label = false,
            |l| l.guide_label = false,
            |l| l.fullscreen_chip = false,
            |l| l.prev_chip = false,
            |l| l.fav_button = false,
            |l| l.other_chip = false,
            |l| l.live_chip = false,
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
        live_chip: true,
        fav_button: true,
        can_back: true,
        can_forward: true,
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
