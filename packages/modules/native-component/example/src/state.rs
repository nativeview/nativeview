//! Pure reactive state and presets for the `nativeview-native-component` RN import showcase.

use nativeview_abi::ColorRgba;

use crate::rating_card::RatingCardVariant;

/// Built-in title presets cycled by the showcase controls.
pub const TITLE_PRESETS: [&str; 3] = [
    "Release Readiness",
    "Audio Engine Latency",
    "Offline Sync Reliability",
];

/// Named accent color preset passed as `accentColor` (`ColorValue`) to `RatingCard`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentPreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub color: ColorRgba,
}

/// Accent colors cycled via the showcase controls.
pub const ACCENT_PRESETS: [AccentPreset; 3] = [
    AccentPreset {
        test_id: "accent-amber",
        label: "Amber",
        color: ColorRgba::rgb(245, 158, 11),
    },
    AccentPreset {
        test_id: "accent-emerald",
        label: "Emerald",
        color: ColorRgba::rgb(16, 185, 129),
    },
    AccentPreset {
        test_id: "accent-sky",
        label: "Sky",
        color: ColorRgba::rgb(56, 189, 248),
    },
];

/// Reactive state backing `NativeComponentShowcaseApp`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShowcaseState {
    pub title_index: usize,
    pub rating: i32,
    pub max_rating: i32,
    pub interactive: bool,
    pub variant: RatingCardVariant,
    pub accent_index: usize,
    pub highlight_opacity: f64,
    pub rate_event_count: u32,
    pub reset_event_count: u32,
    pub last_event: String,
    pub last_op: String,
}

impl Default for ShowcaseState {
    fn default() -> Self {
        Self {
            title_index: 0,
            rating: 3,
            max_rating: 5,
            interactive: true,
            variant: RatingCardVariant::Detailed,
            accent_index: 0,
            highlight_opacity: 1.0,
            rate_event_count: 0,
            reset_event_count: 0,
            last_event: "(none)".to_owned(),
            last_op: "Initialized".to_owned(),
        }
    }
}

impl ShowcaseState {
    /// Returns the active title preset string.
    #[must_use]
    pub fn title(&self) -> &'static str {
        TITLE_PRESETS[self.title_index % TITLE_PRESETS.len()]
    }

    /// Returns the active accent color preset.
    #[must_use]
    pub fn accent(&self) -> AccentPreset {
        ACCENT_PRESETS[self.accent_index % ACCENT_PRESETS.len()]
    }
}

/// Formats the active `RatingCard` props summary for the inspector readout.
#[must_use]
pub fn format_props_summary(st: &ShowcaseState) -> String {
    format!(
        "Props: title=\"{}\" | rating={}/{} | interactive={} | variant={} | accent={}",
        st.title(),
        st.rating,
        st.max_rating,
        st.interactive,
        st.variant.as_str(),
        st.accent().label,
    )
}

/// Formats received custom event counters and last host event summary.
#[must_use]
pub fn format_events_summary(st: &ShowcaseState) -> String {
    format!(
        "Host Events: onRate={} | onReset={} | Last: {}",
        st.rate_event_count, st.reset_event_count, st.last_event
    )
}
