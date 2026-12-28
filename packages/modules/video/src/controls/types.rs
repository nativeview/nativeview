use core::fmt::Write as _;

use nativeview_abi::TimestampMs;
use nativeview_media_fit::ViewBox;

use crate::spec::{VideoCapabilities, VideoPlaybackSnapshot};

/// Typed 64-bit video duration or media position in milliseconds (`#[repr(transparent)]` over `u64`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct VideoDurationMs(pub u64);

impl VideoDurationMs {
    /// Zero duration (`0` ms).
    pub const ZERO: Self = Self(0);

    /// Returns the underlying millisecond value.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns the underlying millisecond value.
    #[must_use]
    #[inline(always)]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for VideoDurationMs {
    #[inline(always)]
    fn from(ms: u64) -> Self {
        Self(ms)
    }
}

impl core::fmt::Display for VideoDurationMs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Default arrow-key seek increment (`5 s`).
pub const DEFAULT_SEEK_STEP_MS: u64 = 5_000;
/// Default double-tap and `J` / `L` skip increment (`10 s`).
pub const DEFAULT_DOUBLE_TAP_SKIP_MS: u64 = 10_000;
/// Default up/down arrow volume increment (`5%`).
pub const DEFAULT_VOLUME_STEP: f32 = 0.05;
/// Default playback rate while holding on the video stage (`2.0×`).
pub const DEFAULT_HOLD_SPEED_RATE: f32 = 2.0;
/// Default press-and-hold threshold before engaging 2× speed (`350 ms`).
pub const DEFAULT_HOLD_SPEED_DELAY_MS: u64 = 350;
/// Default window for grouping consecutive double-tap skip gestures (`300 ms`).
pub const DEFAULT_DOUBLE_TAP_WINDOW_MS: u64 = 300;
/// Doherty-threshold loading/buffering spinner delay (`300 ms`) so brief buffers never flash.
pub const DEFAULT_SPINNER_DELAY_MS: u64 = 300;
/// Auto-hide delay for transport controls while actively playing (`3 s`).
pub const DEFAULT_CONTROLS_AUTO_HIDE_MS: u64 = 3_000;
/// Minimum playback position (`3 s`) before saving a resume offset.
pub const DEFAULT_RESUME_MIN_POSITION_MS: u64 = 3_000;
/// Margin before the end of media (`5 s`) where saved resume offsets clear for fresh replay.
pub const DEFAULT_RESUME_END_MARGIN_MS: u64 = 5_000;
/// Minimum interval (`2 s`) between periodic resume-position persistence writes.
pub const DEFAULT_RESUME_SAVE_INTERVAL_MS: u64 = 2_000;
/// Familiar playback speed presets cycled by the rate selector control.
pub const DEFAULT_PLAYBACK_RATES: [f32; 5] = [0.5, 1.0, 1.25, 1.5, 2.0];

/// Configuration for [`crate::controls::VideoControlsController`].
#[derive(Debug, Clone, PartialEq)]
pub struct VideoControlsConfig {
    /// Arrow-key seek step in milliseconds (`ArrowLeft` / `ArrowRight`).
    pub seek_step_ms: VideoDurationMs,
    /// Double-tap and `J`/`L` skip step in milliseconds.
    pub double_tap_skip_ms: VideoDurationMs,
    /// Up/Down arrow volume delta (`0.0..=1.0`).
    pub volume_step: f32,
    /// Playback speed applied while holding on the stage (`2.0×` by default).
    pub hold_speed_rate: f32,
    /// Hold duration in milliseconds before engaging `hold_speed_rate`.
    pub hold_speed_delay_ms: VideoDurationMs,
    /// Window in milliseconds to pair touch taps into a double-tap skip (and chain further taps).
    pub double_tap_window_ms: VideoDurationMs,
    /// Doherty-threshold delay in milliseconds before showing the buffering/loading spinner.
    pub spinner_delay_ms: VideoDurationMs,
    /// Milliseconds before controls auto-hide while playing, unhovered, and unfocused.
    pub controls_auto_hide_ms: VideoDurationMs,
    /// Minimum position in milliseconds worth saving/restoring as a resume offset.
    pub resume_min_position_ms: VideoDurationMs,
    /// Margin before media end in milliseconds where resume offsets clear instead of saving.
    pub resume_end_margin_ms: VideoDurationMs,
    /// Minimum interval between throttled resume-position writes.
    pub resume_save_interval_ms: VideoDurationMs,
    /// Whether the host requests reduced motion (disables animated pulses and auto-hide fade).
    pub reduced_motion: bool,
    /// Right-to-left layout direction (flips scrubber horizontal axis).
    pub rtl: bool,
}

impl Default for VideoControlsConfig {
    fn default() -> Self {
        Self {
            seek_step_ms: VideoDurationMs(DEFAULT_SEEK_STEP_MS),
            double_tap_skip_ms: VideoDurationMs(DEFAULT_DOUBLE_TAP_SKIP_MS),
            volume_step: DEFAULT_VOLUME_STEP,
            hold_speed_rate: DEFAULT_HOLD_SPEED_RATE,
            hold_speed_delay_ms: VideoDurationMs(DEFAULT_HOLD_SPEED_DELAY_MS),
            double_tap_window_ms: VideoDurationMs(DEFAULT_DOUBLE_TAP_WINDOW_MS),
            spinner_delay_ms: VideoDurationMs(DEFAULT_SPINNER_DELAY_MS),
            controls_auto_hide_ms: VideoDurationMs(DEFAULT_CONTROLS_AUTO_HIDE_MS),
            resume_min_position_ms: VideoDurationMs(DEFAULT_RESUME_MIN_POSITION_MS),
            resume_end_margin_ms: VideoDurationMs(DEFAULT_RESUME_END_MARGIN_MS),
            resume_save_interval_ms: VideoDurationMs(DEFAULT_RESUME_SAVE_INTERVAL_MS),
            reduced_motion: false,
            rtl: false,
        }
    }
}

/// Outbound playback / host command emitted by [`crate::controls::VideoControlsController`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VideoControlCommand {
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Seek to an absolute timestamp in milliseconds.
    SeekMs(u64),
    /// Set linear audio volume (`0.0..=1.0`).
    SetVolume(f32),
    /// Set audio mute state.
    SetMuted(bool),
    /// Set playback speed multiplier (`0.0625..=16.0`).
    SetPlaybackRate(f32),
    /// Request entering (`true`) or exiting (`false`) Picture-in-Picture.
    SetPictureInPicture(bool),
    /// Request entering (`true`) or exiting (`false`) fullscreen presentation.
    SetFullscreen(bool),
    /// Request enabling (`true`) or disabling (`false`) closed captions / subtitles.
    SetCaptionsEnabled(bool),
}

/// Fixed-capacity stack-allocated command sink (0 heap allocations per interaction).
#[derive(Debug, Clone, Default)]
pub struct VideoCommandSink {
    slots: [Option<VideoControlCommand>; 4],
    len: usize,
}

impl VideoCommandSink {
    /// Creates an empty zero-allocation command sink.
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self {
            slots: [None; 4],
            len: 0,
        }
    }

    /// Appends `cmd` (saturates safely at capacity `4`).
    #[inline]
    pub fn push(&mut self, cmd: VideoControlCommand) {
        if self.len < self.slots.len() {
            self.slots[self.len] = Some(cmd);
            self.len += 1;
        }
    }

    /// Clears all queued commands.
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Number of queued commands.
    #[must_use]
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// `true` when empty.
    #[must_use]
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates emitted commands in order with zero allocations.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = VideoControlCommand> + '_ {
        self.slots[..self.len].iter().flatten().copied()
    }
}

/// Direction of a keyboard or double-tap skip gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkipDirection {
    /// Seek backward (left zone / `ArrowLeft` / `j`).
    Back,
    /// Seek forward (right zone / `ArrowRight` / `l`).
    Forward,
}

/// Active transient feedback indicator for double-tap or arrow-key skip streaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkipFeedback {
    /// Direction of the skip streak.
    pub direction: SkipDirection,
    /// Cumulative milliseconds skipped in the active streak (e.g. `10_000`, `20_000`, `30_000`).
    pub total_delta_ms: VideoDurationMs,
    /// Number of consecutive skips in this streak.
    pub streak: u32,
    /// Monotonic timestamp (ms) after which the HUD badge clears.
    pub expires_at_ms: TimestampMs,
}

/// Optional visual preview frame for a scrub timestamp (single image or sprite-sheet crop).
#[derive(Debug, Clone, PartialEq)]
pub struct ScrubPreviewFrame {
    /// Image URI (single frame or sprite sheet).
    pub uri: String,
    /// Crop region inside `uri` (`ViewBox::FULL` for standalone frames, `ViewBox::grid_cell(...)`
    /// for storyboard sprite sheets).
    pub view_box: ViewBox,
}

/// Result returned by [`crate::controls::VideoControlsController::commit_scrub_at`] when an
/// active scrub drag commits a real seek.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrubCommit {
    /// Clamped target timestamp in milliseconds committed to the player.
    pub position_ms: VideoDurationMs,
    /// Release pointer velocity in normalized timeline units per second for inertia handoff.
    pub release_velocity: f32,
}

/// Live scrub-bar hover and drag preview state, including pointer velocity estimation.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrubPreviewState {
    /// `true` while the user is actively dragging the scrub thumb.
    pub dragging: bool,
    /// `true` while a pointer hovers over the scrub bar without dragging.
    pub hovering: bool,
    /// Clamped `[0.0, 1.0]` normalized timeline ratio under the pointer (RTL-adjusted).
    pub ratio: f32,
    /// Target timestamp in milliseconds corresponding to `ratio`.
    pub preview_ms: VideoDurationMs,
    /// Playback position captured when dragging began (restored on cancel / Escape).
    pub origin_ms: VideoDurationMs,
    /// Monotonic timestamp (ms) of the last scrub sample.
    pub last_sample_ms: TimestampMs,
    /// Estimated scrub velocity in normalized timeline units per second (positive = forward).
    pub velocity_ratio_per_sec: f32,
    /// Optional storyboard preview frame for `preview_ms`.
    pub frame: Option<ScrubPreviewFrame>,
}

impl Default for ScrubPreviewState {
    fn default() -> Self {
        Self {
            dragging: false,
            hovering: false,
            ratio: 0.0,
            preview_ms: VideoDurationMs::ZERO,
            origin_ms: VideoDurationMs::ZERO,
            last_sample_ms: TimestampMs::ZERO,
            velocity_ratio_per_sec: 0.0,
            frame: None,
        }
    }
}

/// Normalized keyboard keys recognized by [`crate::controls::VideoControlsController::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoKey {
    /// `ArrowLeft` — seek back by `seek_step_ms`.
    ArrowLeft,
    /// `ArrowRight` — seek forward by `seek_step_ms`.
    ArrowRight,
    /// `ArrowUp` — raise volume by `volume_step`.
    ArrowUp,
    /// `ArrowDown` — lower volume by `volume_step`.
    ArrowDown,
    /// `Space` — toggle play/pause.
    Space,
    /// `k` — toggle play/pause.
    KeyK,
    /// `j` — seek back by `double_tap_skip_ms` (`10 s`).
    KeyJ,
    /// `l` — seek forward by `double_tap_skip_ms` (`10 s`).
    KeyL,
    /// `m` — toggle mute.
    KeyM,
    /// `p` — toggle Picture-in-Picture (when supported).
    KeyP,
    /// `f` — toggle fullscreen.
    KeyF,
    /// `c` — toggle closed captions.
    KeyC,
    /// `Home` — jump to start (`0 ms`).
    Home,
    /// `End` — jump to end (`duration_ms`).
    End,
    /// `Escape` — cancel active scrub, exit fullscreen, or dismiss controls.
    Escape,
    /// Numeric digit `0..=9` — jump to `n * 10%` of duration.
    Digit(u8),
}

impl VideoKey {
    /// Parses a DOM `KeyboardEvent.key` string (case-insensitive for letters).
    #[must_use]
    pub fn from_dom_key(key: &str) -> Option<Self> {
        match key {
            "ArrowLeft" | "Left" => Some(Self::ArrowLeft),
            "ArrowRight" | "Right" => Some(Self::ArrowRight),
            "ArrowUp" | "Up" => Some(Self::ArrowUp),
            "ArrowDown" | "Down" => Some(Self::ArrowDown),
            " " | "Space" | "Spacebar" => Some(Self::Space),
            "k" | "K" => Some(Self::KeyK),
            "j" | "J" => Some(Self::KeyJ),
            "l" | "L" => Some(Self::KeyL),
            "m" | "M" => Some(Self::KeyM),
            "p" | "P" => Some(Self::KeyP),
            "f" | "F" => Some(Self::KeyF),
            "c" | "C" => Some(Self::KeyC),
            "Home" => Some(Self::Home),
            "End" => Some(Self::End),
            "Escape" | "Esc" => Some(Self::Escape),
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => {
                Some(Self::Digit(s.as_bytes()[0] - b'0'))
            }
            _ => None,
        }
    }

    /// Returns `true` for continuous seek/volume arrow keys that honor held-key auto-repeat.
    #[must_use]
    #[inline]
    pub const fn allows_repeat(self) -> bool {
        matches!(
            self,
            Self::ArrowLeft | Self::ArrowRight | Self::ArrowUp | Self::ArrowDown
        )
    }

    /// Returns `true` for timeline scrubber keys (`ArrowLeft`, `ArrowRight`, `Home`, `End`).
    #[must_use]
    #[inline]
    pub const fn is_scrub_key(self) -> bool {
        matches!(
            self,
            Self::ArrowLeft | Self::ArrowRight | Self::Home | Self::End
        )
    }
}

/// Keyboard event payload evaluated by [`crate::controls::VideoControlsController::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoKeyInput {
    /// Normalized key identifier.
    pub key: VideoKey,
    /// Whether `Shift` is held (doubles arrow seek step to `double_tap_skip_ms`).
    pub shift: bool,
    /// Whether `Ctrl` is held (ignored so browser/OS shortcuts remain intact).
    pub ctrl: bool,
    /// Whether `Alt` / `Option` is held.
    pub alt: bool,
    /// Whether `Meta` / `Command` is held.
    pub meta: bool,
    /// `true` while an IME composition session is active (strictly ignored).
    pub is_composing: bool,
    /// `true` when focus sits inside a text input, textarea, or contenteditable field (strictly ignored).
    pub target_is_text_input: bool,
    /// `true` when this key-down event is a held-key OS auto-repeat (toggle shortcuts ignore repeats).
    pub repeat: bool,
}

impl VideoKeyInput {
    /// Creates an unmodified, non-composing, non-repeat key press outside text inputs.
    #[must_use]
    #[inline]
    pub const fn plain(key: VideoKey) -> Self {
        Self {
            key,
            shift: false,
            ctrl: false,
            alt: false,
            meta: false,
            is_composing: false,
            target_is_text_input: false,
            repeat: false,
        }
    }
}

/// Disposition returned by [`crate::controls::VideoControlsController::handle_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoKeyOutcome {
    /// Key was ignored (IME composing, focused text input, OS modifier chord, or unsupported).
    Ignored,
    /// Key was handled by the player controls (`prevent_default` recommended).
    Handled,
}

/// Read-only view of the live controls UI state exposed by
/// [`crate::controls::VideoControlsController`].
#[derive(Debug, Clone, PartialEq)]
pub struct VideoControlsState {
    /// Latest playback snapshot.
    pub playback: VideoPlaybackSnapshot,
    /// Host capabilities (rate control, Picture-in-Picture).
    pub capabilities: VideoCapabilities,
    /// Whether transport controls overlay should be visible and interactive.
    pub controls_visible: bool,
    /// Whether the loading/buffering spinner should be visible (only after Doherty `spinner_delay_ms`).
    pub spinner_visible: bool,
    /// Whether press-and-hold 2× speed boost is currently active.
    pub hold_speed_active: bool,
    /// Playback speed restored when press-and-hold ends.
    pub pre_hold_rate: f32,
    /// Whether Picture-in-Picture is authoritatively active (confirmed by host).
    pub pip_active: bool,
    /// Whether Picture-in-Picture has been requested by the user (awaiting host confirmation).
    pub pip_requested: bool,
    /// `true` while an enter/exit Picture-in-Picture request is awaiting authoritative confirmation.
    pub pip_in_flight: bool,
    /// Monotonic generation counter incremented on each Picture-in-Picture request for fencing.
    pub pip_request_gen: u32,
    /// Whether fullscreen presentation is active.
    pub fullscreen_active: bool,
    /// Whether closed captions / subtitles are enabled.
    pub captions_enabled: bool,
    /// Active skip feedback HUD (`-10s` / `+20s`), if any.
    pub skip_feedback: Option<SkipFeedback>,
    /// Active scrub-bar hover/drag preview state.
    pub scrub: ScrubPreviewState,
    /// Current logical media key used for resume-position persistence.
    pub media_key: String,
    /// Polite assistive-tech announcement text for state changes (rate, skip, PiP, buffering).
    pub announcement: String,
}

/// Formats media timestamps into `out` with zero extra allocations (`0:00`, `1:23`, `1:05:09`).
pub fn format_media_time_into(ms: u64, out: &mut String) {
    let total_secs = ms / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        let _ = write!(out, "{hours}:{mins:02}:{secs:02}");
    } else {
        let _ = write!(out, "{mins}:{secs:02}");
    }
}

/// Formats media timestamps as `m:ss` (under 1 hour) or `h:mm:ss` (`0:00`, `1:23`, `1:05:09`).
#[must_use]
pub fn format_media_time(ms: u64) -> String {
    let mut out = String::with_capacity(8);
    format_media_time_into(ms, &mut out);
    out
}

/// Formats a playback speed multiplier cleanly (`2.0` -> `"2×"`, `1.5` -> `"1.5×"`, `1.25` ->
/// `"1.25×"`) into `out` with zero extra allocations when `out` has capacity.
pub fn format_rate_label_into(rate: f32, out: &mut String) {
    let safe = if rate.is_finite() && rate > 0.0 { rate } else { 1.0 };
    let hundredths = (f64::from(safe) * 100.0).round() as u64;
    let whole = hundredths / 100;
    let frac = hundredths % 100;
    if frac == 0 {
        let _ = write!(out, "{whole}×");
    } else if frac % 10 == 0 {
        let _ = write!(out, "{whole}.{}×", frac / 10);
    } else {
        let _ = write!(out, "{whole}.{frac:02}×");
    }
}

/// Formats a playback speed multiplier into an owned `String` (e.g. `"2×"`, `"1.25×"`).
#[must_use]
pub fn format_rate_label(rate: f32) -> String {
    let mut out = String::with_capacity(8);
    format_rate_label_into(rate, &mut out);
    out
}
