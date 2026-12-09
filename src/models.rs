use serde::{Deserialize, Serialize};

/// Supported catch-up / archive URL templating strategies used by IPTV providers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatchupType {
    None,
    Default,
    Flussonic,
    Shift,
    Append,
    Xtream,
}

impl Channel {
    /// An address for the archive can be built (a type or a template is given).
    pub fn has_archive(&self) -> bool {
        self.catchup != CatchupType::None || !self.catchup_source.is_empty()
    }
}

impl CatchupType {
    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "default" => Self::Default,
            "flussonic" | "flussonic-hls" | "flussonic-ts" | "fs" => Self::Flussonic,
            "shift" => Self::Shift,
            "append" => Self::Append,
            "xc" | "xtream" => Self::Xtream,
            _ => Self::None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "",
            Self::Default => "default",
            Self::Flussonic => "flussonic",
            Self::Shift => "shift",
            Self::Append => "append",
            Self::Xtream => "xtream",
        }
    }
}

/// A single IPTV channel parsed from M3U/M3U8.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: i64,
    pub source_id: i64,
    pub name: String,
    pub group_title: String,
    pub url: String,
    pub tvg_id: String,
    pub tvg_name: String,
    pub tvg_logo: String,
    /// Shift in hours (from `tvg-shift`), applied to EPG/catch-up timestamps.
    pub tvg_shift_hours: i32,
    pub catchup: CatchupType,
    pub catchup_source: String,
    pub catchup_days: u32,
    pub is_favorite: bool,
    pub sort_order: i64,
}

/// A single EPG programme entry (timestamps in UTC Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpgProgram {
    pub id: i64,
    pub channel_tvg_id: String,
    pub title: String,
    pub description: String,
    pub category: String,
    pub start_ts: i64,
    pub end_ts: i64,
}

/// A playlist / EPG source configured by the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistSource {
    pub id: i64,
    pub name: String,
    pub m3u_location: String,
    pub xmltv_location: String,
    pub updated_at: i64,
    pub kind: CatalogKind,
}

/// What a catalog is. `Iptv` is a plain playlist. `Zala` is reserved for a provider account:
/// it is not offered anywhere because Zala streams are DRM-protected (see project notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CatalogKind {
    Iptv,
    Zala,
}

impl CatalogKind {
    pub fn from_db(s: &str) -> Self {
        match s {
            "zala" => Self::Zala,
            _ => Self::Iptv,
        }
    }

    /// Short word shown next to the catalog name, so it is always clear what is being watched.
    pub fn label(self) -> &'static str {
        match self {
            Self::Iptv => "Список каналов",
            Self::Zala => "Zala",
        }
    }
}

/// Persistent user preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub last_channel_id: Option<i64>,
    pub volume: i32,
    pub muted: bool,
    pub timeshift_max_mb: u32,
    pub hwdec: String,
    /// Auto-refresh interval in hours (0 = manual only).
    pub auto_refresh_hours: u32,
    /// Reserve viewing: minutes kept behind the live edge (0 = off), see `reserve.rs`.
    pub reserve_minutes: u32,
    /// Show the panel and captions for a few seconds after a channel change.
    pub show_osd_on_switch: bool,
    /// Viewer's interface size multiplier, 1.0..2.0 (see `app/scale.rs`).
    pub ui_scale: f32,
    /// "Don't hide the panel".
    pub keep_panel: bool,
    /// "Less motion".
    pub reduce_motion: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            last_channel_id: None,
            volume: 100,
            muted: false,
            timeshift_max_mb: 256,
            hwdec: "auto-copy".to_string(),
            auto_refresh_hours: 24,
            reserve_minutes: 0,
            show_osd_on_switch: true,
            ui_scale: 1.0,
            keep_panel: false,
            reduce_motion: false,
        }
    }
}

/// Where the viewer stopped in an archive programme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeEntry {
    pub channel_url: String,
    pub prog_start: i64,
    pub prog_end: i64,
    pub title: String,
    pub pos_secs: i64,
    pub updated_ts: i64,
}
