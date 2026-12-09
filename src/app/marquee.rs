//! Running line for long names in the channel list (like the title of a track in Apple Music):
//! only the line under the pointer or the chosen one moves, slowly, with a rest at both ends.
//! Every other line ends with "…". Nothing moves when the text fits or when "less motion" is on.

use super::*;
use gpui::AnimationExt;

/// Pixels per second (before the interface scale) and the rest at each end, in milliseconds.
const SPEED: f32 = 38.0;
const REST_MS: f32 = 1400.0;

/// Where the text is at animation phase `t` (0..1): rest, glide, rest. 0..=1 of the way.
fn glide(t: f32, rest: f32) -> f32 {
    let x = ((t - rest) / (1.0 - 2.0 * rest)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// (animation length in ms, share of it spent resting at one end) for a text hidden by `over` pixels.
fn timing(over: f32, k: f32) -> (u64, f32) {
    let travel = over / (SPEED * k) * 1000.0;
    let total = travel + 2.0 * REST_MS;
    (total as u64, REST_MS / total)
}

impl IptiviApp {
    /// `avail` is the width the line has (estimated from the layout); `size`/`bold` must match the
    /// text style around it. The result is one line, `line_h` high.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn running_line(
        &self,
        window: &Window,
        id: String,
        text: String,
        avail: f32,
        size: f32,
        bold: bool,
        line_h: f32,
        run: bool,
    ) -> gpui::AnyElement {
        let still = |text: String| {
            div()
                .h(px(line_h))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(text)
                .into_any_element()
        };
        // "Less motion": the line stays still and ends with "…".
        if !run || self.reduce_motion || text.is_empty() {
            return still(text);
        }
        let mut font = window.text_style().font();
        if bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        let run_style = gpui::TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        };
        let width = f32::from(window.text_system().layout_line(&text, px(size), &[run_style]).width);
        let over = width - avail;
        if over < 4.0 {
            return still(text);
        }
        // A little extra, so the last letter is never left under the edge.
        let over = over + 10.0 * self.ui_k;
        let (ms, rest) = timing(over, self.ui_k);
        div()
            .relative()
            .h(px(line_h))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .whitespace_nowrap()
                    .child(text)
                    .with_animation(
                        gpui::ElementId::Name(id.into()),
                        gpui::Animation::new(Duration::from_millis(ms))
                            .repeat()
                            .with_max_fps(30.0),
                        move |d, t| d.left(px(-over * glide(t, rest))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_rests_at_both_ends_and_glides_between() {
        let (ms, rest) = timing(200.0, 1.0);
        assert!(ms > 2800 && rest > 0.0 && rest < 0.5);
        assert_eq!(glide(0.0, rest), 0.0);
        assert_eq!(glide(rest * 0.9, rest), 0.0);
        assert_eq!(glide(1.0 - rest * 0.9, rest), 1.0);
        assert!((glide(0.5, rest) - 0.5).abs() < 1e-3);
    }
}
