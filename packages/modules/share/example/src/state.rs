//! State model and presets for the standalone `nativeview-share` showcase.

use nativeview_share::SharePayload;

/// One interactive share preset selectable in the showcase UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharePreset {
    pub test_id: &'static str,
    pub button_label: &'static str,
    pub title: Option<&'static str>,
    pub subject: Option<&'static str>,
    pub text: Option<&'static str>,
    pub url: Option<&'static str>,
}

impl SharePreset {
    /// Materializes a [`SharePayload`] from this preset.
    #[must_use]
    pub fn to_payload(self) -> SharePayload {
        SharePayload {
            title: self.title.map(str::to_owned),
            text: self.text.map(str::to_owned),
            url: self.url.map(str::to_owned),
            attachment: None,
            file_paths: Vec::new(),
            subject: self.subject.map(str::to_owned),
        }
    }
}

/// Interactive presets demonstrating valid combined payloads, email links, text-only sharing,
/// and contract rejection of blocked URL schemes.
pub const SHARE_PRESETS: [SharePreset; 4] = [
    SharePreset {
        test_id: "preset-text-link",
        button_label: "Release + Link",
        title: Some("NativeView Release"),
        subject: Some("NativeView 1.0"),
        text: Some("Cross-platform Rust UI engine with native OS hosts."),
        url: Some("https://nativeview.org/releases"),
    },
    SharePreset {
        test_id: "preset-mailto",
        button_label: "Feedback Email",
        title: Some("Send Feedback"),
        subject: Some("NativeView Feedback"),
        text: Some("Share diagnostics or feature notes with the team."),
        url: Some("mailto:team@nativeview.org"),
    },
    SharePreset {
        test_id: "preset-text-only",
        button_label: "Text Only",
        title: Some("Quick Note"),
        subject: None,
        text: Some("Shared directly from NativeView without a URL."),
        url: None,
    },
    SharePreset {
        test_id: "preset-invalid-url",
        button_label: "Blocked Scheme",
        title: Some("Unsafe Link Test"),
        subject: None,
        text: None,
        url: Some("javascript:alert(1)"),
    },
];

/// High-level outcome label displayed in the live inspector badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeKind {
    Idle,
    Pending,
    Completed,
    Dismissed,
    Unsupported,
    PermissionDenied,
    ValidationError,
    Error,
}

impl OutcomeKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Pending => "Sharing...",
            Self::Completed => "Completed",
            Self::Dismissed => "Dismissed",
            Self::Unsupported => "Unsupported",
            Self::PermissionDenied => "PermissionDenied",
            Self::ValidationError => "ValidationError",
            Self::Error => "Error",
        }
    }
}

/// Reactive state snapshot driven by the showcase buttons and Direct-FFI callbacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareSnapshot {
    pub dark_mode: bool,
    pub can_share: Option<bool>,
    pub selected_preset: usize,
    pub outcome: OutcomeKind,
    pub activity_type: Option<String>,
    pub attempts: u32,
    pub completed: u32,
    pub dismissed: u32,
    pub status_detail: String,
}

impl Default for ShareSnapshot {
    fn default() -> Self {
        Self {
            dark_mode: true,
            can_share: None,
            selected_preset: 0,
            outcome: OutcomeKind::Idle,
            activity_type: None,
            attempts: 0,
            completed: 0,
            dismissed: 0,
            status_detail: "Ready to probe or invoke the OS share sheet.".to_owned(),
        }
    }
}

impl ShareSnapshot {
    #[must_use]
    pub fn active_preset(&self) -> SharePreset {
        SHARE_PRESETS
            .get(self.selected_preset)
            .copied()
            .unwrap_or(SHARE_PRESETS[0])
    }

    #[must_use]
    pub fn capability_badge_label(&self) -> &'static str {
        match self.can_share {
            Some(true) => "Can Share: Yes",
            Some(false) => "Can Share: No",
            None => "Can Share: Unchecked",
        }
    }

    #[must_use]
    pub fn outcome_summary(&self) -> String {
        match (&self.outcome, self.activity_type.as_deref()) {
            (OutcomeKind::Completed, Some(act)) => format!("Outcome: Completed (activity: {act})"),
            (kind, _) => format!("Outcome: {}", kind.label()),
        }
    }

    #[must_use]
    pub fn counters_summary(&self) -> String {
        format!(
            "Attempts: {} | Completed: {} | Dismissed: {}",
            self.attempts, self.completed, self.dismissed
        )
    }
}
