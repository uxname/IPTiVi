//! Colour tokens (hex 0xRRGGBB). One place for every colour role; screens use the names, not raw hex.
//! Roles follow docs/ux/redesign-plan.md, section 5.6. The numbers are checked in the tests below
//! (WCAG contrast), so a changed value that breaks a rule fails `cargo test theme`.
//!
//! Old hex -> token (what each owner should use when moving a file):
//! 0x0b0e14 -> BG | 0x111620, 0x0d1119, 0x0f141d, 0x161d29 -> SURFACE | 0x1b2434, 0x1f2735, 0x273244, 0x232e42 -> RAISED
//! 0x2a3446, 0x334155 -> RAISED_HOVER (or LINE_SOFT for borders) | 0x475569, 0x64748b (borders of inputs) -> LINE_CONTROL
//! 0xf8fafc, 0xf1f5f9, 0xf0f6fc -> TEXT | 0xe2e8f0, 0xcbd5e1, 0xc0c8d2, 0xb4becb -> TEXT_MUTED | 0x94a3b8, 0xa8b5c7, 0xa8b3c2 -> TEXT_DIM
//! 0x38bdf8, 0x7dd3fc, 0xbae6fd -> LIVE | 0x2563eb, 0x3b82f6 -> ACTION | 0x1d4ed8 -> ACTION_HOVER
//! 0xfbbf24 -> FAV | 0xf59e0b, 0xb45309, 0x92580b, 0x422006 -> PAUSE (warning) | 0x34d399, 0x6ee7b7, 0x86efac -> OK_TEXT
//! 0x059669, 0x047857, 0x10b981, 0x064e3b -> OK_FILL | 0xdc2626, 0xb91c1c, 0xbe123c -> ERROR_FILL | 0xfca5a5 -> ERROR_TEXT
//! 0xffffff (focus) -> FOCUS_RING | 0xf472b6 (pink "New") -> removed, use LIVE or FAV
//! 0x475569 (slider) -> TRACK | 0x7f3b46, 0x4c1d1d (past without archive) -> TRACK_BLOCKED

#![allow(dead_code)]

// Surfaces: each next layer is at least 1.25:1 lighter than the previous one (no shadows, depth by fill).
pub const BG: u32 = 0x0B0E14;
pub const SURFACE: u32 = 0x1D2636;
pub const RAISED: u32 = 0x2B374E;
pub const RAISED_HOVER: u32 = 0x374765;

// Lines: quiet for cards, 3:1 for input fields and outlined buttons.
pub const LINE_SOFT: u32 = 0x34425C;
pub const LINE_CONTROL: u32 = 0x7C8AA0;

// Text.
pub const TEXT: u32 = 0xF8FAFC;
pub const TEXT_MUTED: u32 = 0xD0D8E4;
pub const TEXT_DIM: u32 = 0xA9B6C8;

// Roles.
/// Now: live, selected.
pub const LIVE: u32 = 0x42C3F9;
/// Filled button (white text on it).
pub const ACTION: u32 = 0x2563EB;
/// Hover of ACTION: darker, not lighter.
pub const ACTION_HOVER: u32 = 0x1D4ED8;
/// Favourite (amber).
pub const FAV: u32 = 0xFBBF24;
/// Pause, waiting, attention (orange, a different tone from FAV).
pub const PAUSE: u32 = 0xFF9F68;
pub const WARN: u32 = PAUSE;
/// Archive, "on" (text on dark surfaces / fill with white text).
pub const OK_TEXT: u32 = 0x34D399;
pub const OK_FILL: u32 = 0x047857;
/// Error, no connection.
pub const ERROR_FILL: u32 = 0xB91C1C;
pub const ERROR_TEXT: u32 = 0xFCA5A5;

// Focus: light ring with a dark outer edge, so it shows on both light and dark.
pub const FOCUS_RING: u32 = 0xFFFFFF;
pub const FOCUS_RING_INNER: u32 = 0x0B0E14;

// Seek bar.
pub const TRACK: u32 = 0x66758E;
pub const TRACK_PLAYED: u32 = LIVE;
/// Past without archive (reddish).
pub const TRACK_BLOCKED: u32 = 0xD0707F;
/// Disabled controls and their text.
pub const DISABLED: u32 = 0x7F8DA3;

#[cfg(test)]
mod tests {
    use super::*;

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
    /// WCAG contrast ratio, always >= 1.
    fn contrast(a: u32, b: u32) -> f64 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
    fn hue(h: u32) -> f64 {
        let (r, g, b) = ((h >> 16 & 255) as f64, (h >> 8 & 255) as f64, (h & 255) as f64);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let d = mx - mn;
        let h = if mx == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h * 60.0
    }
    fn at_least(name: &str, a: u32, b: u32, min: f64) {
        let c = contrast(a, b);
        assert!(c >= min, "{name}: {a:06X} on {b:06X} is {c:.2}:1, need {min}:1");
    }

    #[test]
    fn background_stays_near_the_old_one() {
        assert_eq!(BG, 0x0B0E14);
    }

    #[test]
    fn neighbouring_layers_differ_by_a_quarter() {
        at_least("surface/bg", SURFACE, BG, 1.25);
        at_least("raised/surface", RAISED, SURFACE, 1.25);
        at_least("hover/raised", RAISED_HOVER, RAISED, 1.25);
    }

    #[test]
    fn lines_and_controls_are_visible() {
        for s in [SURFACE, RAISED] {
            at_least("line control", LINE_CONTROL, s, 3.0);
            at_least("disabled", DISABLED, s, 3.0);
        }
        at_least("track", TRACK, SURFACE, 3.0);
        at_least("track played", TRACK_PLAYED, TRACK, 1.5);
        at_least("track blocked", TRACK_BLOCKED, SURFACE, 3.0);
        assert!(contrast(LINE_SOFT, RAISED) < 1.5, "card border must stay quiet");
    }

    #[test]
    fn text_reads_on_every_layer() {
        for s in [BG, SURFACE, RAISED] {
            at_least("text", TEXT, s, 7.0);
            at_least("muted", TEXT_MUTED, s, 7.0);
            at_least("dim", TEXT_DIM, s, 4.5);
        }
        at_least("text on hover", TEXT, RAISED_HOVER, 7.0);
        at_least("muted on hover", TEXT_MUTED, RAISED_HOVER, 4.5);
        at_least("dim on hover", TEXT_DIM, RAISED_HOVER, 4.5);
    }

    #[test]
    fn role_colours_pass() {
        let white = 0xFFFFFF;
        at_least("action", white, ACTION, 4.5);
        at_least("action hover", white, ACTION_HOVER, 4.5);
        assert!(lum(ACTION_HOVER) < lum(ACTION), "hover is darker");
        at_least("ok fill", white, OK_FILL, 4.5);
        at_least("error fill", white, ERROR_FILL, 4.5);
        for s in [SURFACE, RAISED] {
            at_least("live", LIVE, s, 4.5);
            at_least("fav", FAV, s, 4.5);
            at_least("pause", PAUSE, s, 4.5);
            at_least("ok text", OK_TEXT, s, 4.5);
            at_least("error text", ERROR_TEXT, s, 4.5);
        }
        at_least("focus ring", FOCUS_RING, BG, 7.0);
        at_least("live on hover", LIVE, RAISED_HOVER, 4.5);
        at_least("pause on hover", PAUSE, RAISED_HOVER, 4.5);
        at_least("focus ring on raised hover", FOCUS_RING, RAISED_HOVER, 3.0);
    }

    #[test]
    fn orange_is_not_amber() {
        let d = (hue(FAV) - hue(PAUSE)).abs();
        assert!(d >= 12.0, "hue of FAV and PAUSE differs by {d:.1} degrees only");
    }
}
