//! Interface scale: `ui_k = auto(height) x user`, capped by the window width and height. Also the small settings
//! that go with it (size, keep the panel, less motion).

use super::*;

/// Smallest width, in interface pixels at scale 1, the screens are laid out for.
pub(crate) const MIN_LAYOUT_W: f32 = 640.0;
/// Smallest height, in interface pixels at scale 1, that fits the left rail (4 buttons) above the player bar
/// (350 + 140). A taller interface would cut the rail and leave no room for the picture.
pub(crate) const MIN_LAYOUT_H: f32 = 490.0;
/// What the viewer may choose: normal, large, very large (any value in between is accepted too).
pub(crate) const USER_SCALE_RANGE: (f32, f32) = (1.0, 2.0);

/// Scale for a window: height/720 (1.0..3.0) times the viewer's choice (1.0..2.0), then lowered so
/// that `width / k` stays at least 640 and `height / k` at least 490 (but never below 1.0).
pub(crate) fn ui_k_for(win_w: f32, win_h: f32, user: f32) -> f32 {
    let auto = (win_h / 720.0).clamp(1.0, 3.0);
    let user = user.clamp(USER_SCALE_RANGE.0, USER_SCALE_RANGE.1);
    (auto * user)
        .min(win_w / MIN_LAYOUT_W)
        .min(win_h / MIN_LAYOUT_H)
        .max(1.0)
}

impl IptiviApp {
    /// The viewer's multiplier now in force (the `--ui-scale` argument wins over the saved one).
    pub(super) fn user_scale(&self) -> f32 {
        self.ui_scale_override.unwrap_or(self.ui_scale)
    }

    /// True when the window is too narrow for the scale the viewer asked for (a hint can say so).
    pub(super) fn scale_was_reduced(&self) -> bool {
        let asked = (self.last_win_h / 720.0).clamp(1.0, 3.0) * self.user_scale();
        self.ui_k + 0.001 < asked
    }

    fn save_flag(&self, key: &str, value: &str) {
        if let Ok(guard) = self.db.lock() {
            let _ = guard.save_setting(key, value);
        }
    }

    /// Settings: the interface size multiplier (1.0 normal, 1.35 large, 1.7 very large).
    pub(super) fn set_ui_scale(&mut self, scale: f32, cx: &mut Context<Self>) {
        self.ui_scale = scale.clamp(USER_SCALE_RANGE.0, USER_SCALE_RANGE.1);
        self.save_flag("ui_scale", &self.ui_scale.to_string());
        cx.notify();
    }

    /// Settings: "Don't hide the panel".
    pub(super) fn set_keep_panel(&mut self, on: bool, cx: &mut Context<Self>) {
        self.keep_panel = on;
        self.save_flag("keep_panel", &on.to_string());
        cx.notify();
    }

    /// Settings: "Less motion".
    pub(super) fn set_reduce_motion(&mut self, on: bool, cx: &mut Context<Self>) {
        self.reduce_motion = on;
        self.save_flag("reduce_motion", &on.to_string());
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    #[test]
    fn auto_scale_follows_the_height_up_to_three() {
        assert!(near(ui_k_for(1280.0, 720.0, 1.0), 1.0));
        assert!(near(ui_k_for(1920.0, 1080.0, 1.0), 1.5));
        assert!(near(ui_k_for(2560.0, 1440.0, 1.0), 2.0));
        assert!(near(ui_k_for(3840.0, 2160.0, 1.0), 3.0));
        assert!(near(ui_k_for(7680.0, 4320.0, 1.0), 3.0)); // 8K: the ceiling
        assert!(near(ui_k_for(900.0, 500.0, 1.0), 1.0)); // small windows never shrink the interface
    }

    #[test]
    fn viewer_choice_multiplies() {
        assert!(near(ui_k_for(1920.0, 1080.0, 1.35), 2.025));
        assert!(near(ui_k_for(3840.0, 2160.0, 1.35), 3.0 * 1.35));
        assert!(near(ui_k_for(3840.0, 2160.0, 2.0), 2160.0 / 490.0)); // the height limit comes first
        // Out-of-range values are cut to 1.0..2.0.
        assert!(near(ui_k_for(3840.0, 4320.0, 5.0), 6.0));
        assert!(near(ui_k_for(1280.0, 720.0, 0.2), 1.0));
    }

    #[test]
    fn narrow_window_lowers_the_scale_but_not_below_one() {
        // 1100x700, user 2.0: the height (700 / 490) is the tighter limit, the width gives 1.71875
        assert!(near(ui_k_for(1100.0, 700.0, 2.0), 700.0 / 490.0));
        assert!(near(ui_k_for(1600.0, 2000.0, 2.0), 1600.0 / 640.0));
        assert!(near(ui_k_for(500.0, 700.0, 2.0), 1.0));
        for (w, h) in [(1100.0, 700.0), (1280.0, 760.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
            for u in [1.0, 1.35, 1.7, 2.0] {
                let k = ui_k_for(w, h, u);
                assert!(
                    k >= 1.0 && ((w / k >= 640.0 - 0.01 && h / k >= 490.0 - 0.01) || k == 1.0),
                    "{w}x{h} user {u}: k {k}"
                );
            }
        }
    }
}
