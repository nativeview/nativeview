//! Pure state model, media URI presets, fit options, and formatting helpers for `VideoShowcaseApp`.

use nativeview_video::{
    is_safe_media_uri, MediaUriSchemePolicy, VideoCapabilities, VideoPlaybackSnapshot,
    VideoResizeMode,
};

/// Selectable media URI preset exercising single-source `VIDEO_POLICY` validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoSourcePreset {
    pub test_id: &'static str,
    pub label: &'static str,
    pub uri: &'static str,
    pub summary: &'static str,
}

/// Built-in media URI scenarios spanning safe HTTPS streams and blocked schemes.
pub const VIDEO_SOURCE_PRESETS: [VideoSourcePreset; 4] = [
    VideoSourcePreset {
        test_id: "preset-mp4",
        label: "Clip (https mp4)",
        uri: "https://cdn.nativeview.org/demo/intro.mp4",
        summary: "Safe HTTPS MP4 source accepted across Native and Web hosts.",
    },
    VideoSourcePreset {
        test_id: "preset-hls",
        label: "Stream (https hls)",
        uri: "https://cdn.nativeview.org/demo/live.m3u8",
        summary: "Safe HTTPS HLS playlist URL allowed by single-source media URI policy.",
    },
    VideoSourcePreset {
        test_id: "preset-js",
        label: "Blocked (javascript:)",
        uri: "javascript:alert(1)",
        summary: "Rejected with InvalidArg by set_source and stripped from <video src>.",
    },
    VideoSourcePreset {
        test_id: "preset-data",
        label: "Blocked (data:)",
        uri: "data:video/mp4;base64,AAAA",
        summary: "Inline data: URI rejected with InvalidArg by single-source media policy.",
    },
];

/// Selectable [`VideoResizeMode`] presentation fit option for `nv.video_player`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoFitOption {
    pub test_id: &'static str,
    pub label: &'static str,
    pub mode: VideoResizeMode,
}

/// Built-in [`VideoResizeMode`] presentation choices.
pub const VIDEO_FIT_OPTIONS: [VideoFitOption; 3] = [
    VideoFitOption {
        test_id: "fit-contain",
        label: "Contain",
        mode: VideoResizeMode::Contain,
    },
    VideoFitOption {
        test_id: "fit-cover",
        label: "Cover",
        mode: VideoResizeMode::Cover,
    },
    VideoFitOption {
        test_id: "fit-fill",
        label: "Fill",
        mode: VideoResizeMode::Fill,
    },
];

/// Default seek target in milliseconds exercised by the scrub button.
pub const DEMO_SEEK_TARGET_MS: u64 = 15_000;

/// Reactive state snapshot rendered by `VideoShowcaseApp`.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoShowcaseState {
    pub capabilities: Option<VideoCapabilities>,
    pub session_id: u32,
    pub selected_preset: usize,
    pub fit: VideoResizeMode,
    pub controls: bool,
    pub snapshot: Option<VideoPlaybackSnapshot>,
    pub active_source: String,
    pub event_count: u32,
    pub last_event: String,
    pub last_op: String,
    pub last_error: Option<String>,
}

impl Default for VideoShowcaseState {
    fn default() -> Self {
        Self {
            capabilities: None,
            session_id: 0,
            selected_preset: 0,
            fit: VideoResizeMode::Contain,
            controls: true,
            snapshot: None,
            active_source: String::new(),
            event_count: 0,
            last_event: "(none)".to_owned(),
            last_op: "Idle".to_owned(),
            last_error: None,
        }
    }
}

impl VideoShowcaseState {
    /// Records an error message (unbound host or exact `NvModStatus`) alongside the triggering op.
    pub fn record_failure(&mut self, op: &str, message: impl Into<String>) {
        self.last_op = op.to_owned();
        self.last_error = Some(message.into());
    }

    /// Resets session-bound video UI state when the Direct-FFI host binds, rebinds, or unbinds.
    pub fn reset_video_host_state(&mut self, clear_capabilities: bool) {
        if clear_capabilities {
            self.capabilities = None;
            self.last_op = "Unbound".to_owned();
        }
        self.session_id = 0;
        self.snapshot = None;
        self.active_source.clear();
        self.event_count = 0;
        self.last_event = "(none)".to_owned();
        self.last_error = None;
    }
}

/// Classifies `uri` against the single-source `nativeview_video::is_safe_media_uri` policy,
/// using `MediaUriSchemePolicy::Web` on `wasm32` and `Native` elsewhere.
#[must_use]
pub fn video_uri_policy_label(uri: &str) -> &'static str {
    #[cfg(target_arch = "wasm32")]
    let policy = MediaUriSchemePolicy::Web;
    #[cfg(not(target_arch = "wasm32"))]
    let policy = MediaUriSchemePolicy::Native;
    if is_safe_media_uri(uri, policy) {
        "Allowed Media URI"
    } else {
        "Blocked Media URI"
    }
}

/// Formats [`VideoCapabilities`] for the live inspector card.
#[must_use]
pub fn format_video_capabilities(caps: Option<VideoCapabilities>) -> String {
    match caps {
        Some(c) => format!(
            "Capabilities: supported={} | hwDecode={} | extTex={} | rateCtrl={} | pip={}",
            c.supported,
            c.supports_hardware_decode,
            c.supports_external_texture,
            c.supports_rate_control,
            c.supports_pip
        ),
        None => "Capabilities: (not queried)".to_owned(),
    }
}

/// Formats the 48-byte POD [`VideoPlaybackSnapshot`] for the inspector card.
#[must_use]
pub fn format_video_snapshot(snap: Option<VideoPlaybackSnapshot>) -> String {
    match snap {
        Some(s) => format!(
            "State: {:?} | pos={}ms / dur={}ms | vol={:.2} | rate={:.2}x | muted={} | loop={}",
            s.state,
            s.position_ms,
            s.duration_ms,
            s.volume,
            s.playback_rate,
            s.muted,
            s.looping
        ),
        None => "State: (no active session)".to_owned(),
    }
}
