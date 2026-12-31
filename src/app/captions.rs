//! Captions over the picture (like Apple TV titles): channel, what is on, and one calm line of
//! news ("you are behind the live broadcast", "the pause can last 40 more minutes").
//! Drawn by libmpv inside the video window, so they are visible in full screen too.

use super::*;
use crate::housekeeping::{PauseLeft, duration_words};
use crate::player::CaptionLine;

/// Sizes at scale 1 (the first line is the channel; it is not smaller than the programme line).
const NAME_PX: f32 = 28.0;
const PROGRAMME_PX: f32 = 26.0;
const NOTE_PX: f32 = 22.0;
/// Colours in the ASS order (blue, green, red): white, `theme::TEXT_MUTED`, `theme::PAUSE`.
const ASS_WHITE: &str = "FFFFFF";
const ASS_MUTED: &str = "E4D8D0";
const ASS_WARN: &str = "689FFF";

/// Captions sit on the picture only while the controls are up (a movement, a key, a new channel,
/// a rewind) and then fade away; they stay on screen in the two states where the words matter:
/// the pause (how long it can last) and a stuck or lost stream. Same rule in a window and in full screen.
fn captions_wanted(player_screen: bool, osd_visible: bool, paused: bool, trouble: bool) -> bool {
    player_screen && (osd_visible || paused || trouble)
}

impl IptiviApp {
    /// The second line: the first thing out of the list that applies.
    fn caption_note(&self, ch: &Channel, next_p: Option<&EpgProgram>, now: i64) -> (String, bool) {
        if let Some(h) = self.active_hint(now) {
            return (h.to_string(), true);
        }
        if self.slow_wait() {
            return (
                "Долго нет данных. Проверьте интернет или выберите другой канал".to_string(),
                true,
            );
        }
        if let Some(note) = &self.care_note {
            return (note.clone(), true);
        }
        if let Some((text, warn)) = self.reserve_caption() {
            return (text, warn);
        }
        if self.paused
            && !self.is_playing_archive
            && !ch.has_archive()
            && let Some(left) = self.mpv.as_ref().and_then(|m| m.pause_left())
        {
            let text = match left {
                PauseLeft::Unknown => "Пауза: эфир сохраняется, можно продолжить".to_string(),
                PauseLeft::Secs(s) => format!("Пауза: можно стоять ещё около {}", duration_words(s)),
                PauseLeft::Full => {
                    "Место для паузы заполнено: после «Продолжить» сохранённое досмотрится до конца, потом включится прямой эфир"
                        .to_string()
                }
            };
            return (text, matches!(left, PauseLeft::Full));
        }
        let lag = if self.is_playing_archive {
            self.archive_wall_pos()
                .map(|w| (self.live_picture_wall(now) - w).max(0))
        } else if self.paused {
            self.pause_started_ts.map(|t| (now - t).max(0))
        } else {
            None
        };
        if let Some(s) = lag {
            return (crate::home::lag_sentence(s), true);
        }
        let shift = i64::from(ch.tvg_shift_hours) * 3600;
        let next = next_p
            .map(|p| format!("Далее в {}: {}", Self::format_hhmm(p.start_ts + shift), p.title))
            .unwrap_or_default();
        (next, false)
    }

    fn caption_lines(&self) -> Vec<CaptionLine> {
        let Some(ch) = self.selected_channel_ref() else {
            return Vec::new();
        };
        let (now_p, next_p, _) = self.current_and_next(ch);
        let k = self.ui_k;
        let size = |v: f32| (v * k).round() as u32;
        let title = match (&self.archive_ctx, &now_p) {
            (Some((_, p)), _) if self.is_playing_archive => format!("Архив: {}", p.title),
            (_, Some(p)) => format!("Сейчас: {}", p.title),
            _ => subtitle_fallback(&self.status_msg, &ch.group_title, &ch.name),
        };
        let (note, warn) = self.caption_note(ch, next_p, Self::now_ts());
        // The channel name is never smaller than the line about the programme (it was 20 against 30).
        let mut lines = vec![
            CaptionLine {
                text: ch.name.clone(),
                size: size(NAME_PX),
                color: ASS_WHITE,
                bold: true,
            },
            CaptionLine {
                text: title,
                size: size(PROGRAMME_PX),
                color: ASS_MUTED,
                bold: true,
            },
        ];
        if !note.is_empty() {
            lines.push(CaptionLine {
                text: note,
                size: size(NOTE_PX),
                color: if warn { ASS_WARN } else { ASS_MUTED },
                bold: false,
            });
        }
        lines
    }

    /// Called on every draw: sends the captions to the player only when something changed.
    pub(super) fn sync_captions(&mut self, window: &Window) {
        let show = captions_wanted(
            self.active_view == ActiveView::Player,
            self.osd_visible,
            self.paused,
            self.last_reconnecting || self.slow_wait() || self.reserve_caption().is_some_and(|(_, low)| low),
        ) && !self.reserve_filling; // the fill picture in the middle says it all
        let lines = if show { self.caption_lines() } else { Vec::new() };
        let (w, h) = (
            f32::from(window.viewport_size().width),
            f32::from(window.viewport_size().height),
        );
        let vw = (w - self.sidebar_px(w)).max(1.0).round() as u32;
        let bar = self.bar_h();
        // Full screen: the control bar covers the lower edge of the picture, the text stays above it.
        let (vh, bottom) = if self.fullscreen {
            (h.round() as u32, bar.round() as u32)
        } else {
            ((h - bar).max(1.0).round() as u32, 0)
        };
        // Asking mpv on every frame is needless: its picture changes rarely.
        if self.caption_margins.1.elapsed() >= Duration::from_millis(500)
            && let Some(m) = &self.mpv
        {
            self.caption_margins = (m.osd_geometry(), std::time::Instant::now());
        }
        let geo = self.caption_margins.0;
        let key = format!("{vw}x{vh}/{bottom}/{geo:?}/{:.2}/{lines:?}", self.ui_k);
        if key == self.caption_key {
            return;
        }
        let Some(m) = &self.mpv else { return };
        if lines.is_empty() {
            m.hide_captions();
        } else {
            // Interface pixels -> real pixels (differs from 1 on a scaled screen).
            let scale = geo.map_or(1.0, |g| g[1] as f32 / vh as f32).clamp(0.5, 3.0);
            m.show_captions(geo, vw, vh, bottom, scale, self.ui_k, &lines);
        }
        self.caption_key = key;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A theme colour 0xRRGGBB written the way ASS wants it ("BBGGRR").
    fn ass_bgr(hex: u32) -> String {
        format!("{:02X}{:02X}{:02X}", hex & 255, hex >> 8 & 255, hex >> 16 & 255)
    }

    #[test]
    fn caption_colours_follow_the_theme_and_the_name_is_not_the_smaller_line() {
        assert_eq!(ASS_MUTED, ass_bgr(crate::theme::TEXT_MUTED));
        assert_eq!(ASS_WARN, ass_bgr(crate::theme::PAUSE));
        assert_eq!(ASS_WHITE, "FFFFFF");
        const { assert!(NAME_PX >= PROGRAMME_PX && NAME_PX >= NOTE_PX) };
    }

    #[test]
    fn captions_follow_the_controls_and_stay_for_pause_and_trouble() {
        assert!(!captions_wanted(true, false, false, false)); // quiet picture: nothing on it
        assert!(captions_wanted(true, true, false, false)); // the controls are up
        assert!(captions_wanted(true, false, true, false)); // paused
        assert!(captions_wanted(true, false, false, true)); // no connection / long wait
        assert!(!captions_wanted(false, true, true, true)); // other screens never
    }
}
