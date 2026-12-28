//! Familiar, cross-platform video-player controls engine:
//! - Press-and-hold for 2× playback speed (restoring prior rate on release/cancel/pause/end)
//! - Arrow keys for volume and seek/skip, plus `Space`/`K`/`J`/`L`/`M`/`P`/`F`/`C`/`0-9`/`Home`/`End`/`Escape`,
//!   strictly guarded against text inputs & IME composition
//! - 1:1 scrub preview with velocity handoff and optional sprite-sheet [`nativeview_media_fit::ViewBox`] thumbnails
//! - Transactional resume-position persistence hook ([`ResumePositionStore`])
//! - Touch tap-to-show-controls + double-tap left/right skip with multi-tap accumulation
//! - Picture-in-Picture, fullscreen, captions, and playback-rate controls
//! - Doherty-threshold (~300 ms) loading-spinner delay so brief buffers never flash a spinner

mod controller;
mod input;
mod resume;
#[cfg(test)]
mod tests;
mod types;

pub use controller::VideoControlsController;
pub use resume::{FnResumeStore, MemoryResumeStore, ResumePositionStore};
pub use types::{
    format_media_time, format_media_time_into, format_rate_label, format_rate_label_into,
    ScrubCommit, ScrubPreviewFrame, ScrubPreviewState, SkipDirection, SkipFeedback,
    VideoCommandSink, VideoControlCommand, VideoControlsConfig, VideoControlsState,
    VideoDurationMs, VideoKey, VideoKeyInput, VideoKeyOutcome, DEFAULT_CONTROLS_AUTO_HIDE_MS, DEFAULT_DOUBLE_TAP_SKIP_MS,
    DEFAULT_DOUBLE_TAP_WINDOW_MS, DEFAULT_HOLD_SPEED_DELAY_MS, DEFAULT_HOLD_SPEED_RATE,
    DEFAULT_PLAYBACK_RATES, DEFAULT_RESUME_END_MARGIN_MS, DEFAULT_RESUME_MIN_POSITION_MS,
    DEFAULT_RESUME_SAVE_INTERVAL_MS, DEFAULT_SEEK_STEP_MS, DEFAULT_SPINNER_DELAY_MS,
    DEFAULT_VOLUME_STEP,
};
