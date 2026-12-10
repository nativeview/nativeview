//! Preset notification payloads and UI snapshot models for the Notifications showcase.

use nativeview_notifications::{
    NotificationAction, NotificationEventKind, NotificationEventRecord, NotificationPermission,
    NotificationRequest, NotificationUrgency,
};

/// One selectable notification preset posted by the showcase UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationPreset {
    pub test_id: &'static str,
    pub button_label: &'static str,
    pub id: &'static str,
    pub title: &'static str,
    pub body: &'static str,
    pub subtitle: Option<&'static str>,
    pub tag: Option<&'static str>,
    pub urgency: NotificationUrgency,
    pub silent: bool,
    /// `(id, label)` pairs rendered as action buttons.
    pub actions: &'static [(&'static str, &'static str)],
}

impl NotificationPreset {
    /// Materializes this preset as a [`NotificationRequest`].
    #[must_use]
    pub fn to_request(self) -> NotificationRequest {
        let mut req = NotificationRequest::new(self.id, self.title)
            .body(self.body)
            .urgency(self.urgency)
            .silent(self.silent);
        if let Some(sub) = self.subtitle {
            req = req.subtitle(sub);
        }
        if let Some(tag) = self.tag {
            req = req.tag(tag);
        }
        for &(id, label) in self.actions {
            req = req.action(NotificationAction::button(id, label));
        }
        req
    }
}

/// Four presets spanning normal, critical, silent, and multi-action notifications.
pub const NOTIFICATION_PRESETS: [NotificationPreset; 4] = [
    NotificationPreset {
        test_id: "preset-normal",
        button_label: "Post Normal",
        id: "notif-normal",
        title: "Build Finished",
        body: "Workspace compilation succeeded with 0 warnings.",
        subtitle: Some("CI Runner"),
        tag: Some("builds"),
        urgency: NotificationUrgency::Normal,
        silent: false,
        actions: &[],
    },
    NotificationPreset {
        test_id: "preset-critical",
        button_label: "Post Critical",
        id: "notif-critical",
        title: "Deployment Alert",
        body: "Canary error rate crossed threshold on cluster eu-west.",
        subtitle: Some("Production"),
        tag: Some("alerts"),
        urgency: NotificationUrgency::Critical,
        silent: false,
        actions: &[],
    },
    NotificationPreset {
        test_id: "preset-silent",
        button_label: "Post Silent",
        id: "notif-silent",
        title: "Background Sync",
        body: "Synced 14 offline records silently.",
        subtitle: Some("Sync"),
        tag: Some("sync"),
        urgency: NotificationUrgency::Low,
        silent: true,
        actions: &[],
    },
    NotificationPreset {
        test_id: "preset-actions",
        button_label: "Post With Actions",
        id: "notif-actions",
        title: "New Review Comment",
        body: "Alex commented on PR #412: Looks good to merge.",
        subtitle: Some("Code Review"),
        tag: Some("reviews"),
        urgency: NotificationUrgency::Normal,
        silent: false,
        actions: &[("reply", "Reply"), ("mark-read", "Mark Read")],
    },
];

/// Display label for [`NotificationPermission`].
#[must_use]
pub const fn permission_label(permission: NotificationPermission) -> &'static str {
    match permission {
        NotificationPermission::NotDetermined => "Not Determined",
        NotificationPermission::Denied => "Denied",
        NotificationPermission::Granted => "Granted",
        NotificationPermission::Provisional => "Provisional",
    }
}

/// Formats a [`NotificationEventRecord`] as a compact human-readable summary.
#[must_use]
pub fn format_event_record(rec: &NotificationEventRecord) -> String {
    match rec.kind {
        NotificationEventKind::Clicked => match rec.action_index {
            Some(idx) => format!("Clicked({}, action #{idx})", rec.id),
            None => format!("Clicked({})", rec.id),
        },
        NotificationEventKind::Dismissed => format!("Dismissed({})", rec.id),
        NotificationEventKind::Replied => format!(
            "Replied({}, {:?})",
            rec.id,
            rec.reply_text.as_deref().unwrap_or("")
        ),
    }
}

/// Live UI readout model shared across sync and async notification operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationsSnapshot {
    pub permission: NotificationPermission,
    pub active_ids: Vec<String>,
    pub delivered_count: u32,
    pub last_delivered_id: Option<String>,
    pub polled_events: Vec<NotificationEventRecord>,
    pub last_op: String,
    pub last_error: Option<String>,
}

impl Default for NotificationsSnapshot {
    fn default() -> Self {
        Self {
            permission: NotificationPermission::NotDetermined,
            active_ids: Vec::new(),
            delivered_count: 0,
            last_delivered_id: None,
            polled_events: Vec::new(),
            last_op: "Ready".to_owned(),
            last_error: None,
        }
    }
}

impl NotificationsSnapshot {
    /// Formats currently tracked active notification IDs for the inspector card.
    #[must_use]
    pub fn active_summary(&self) -> String {
        if self.active_ids.is_empty() {
            "Active IDs: (none)".to_owned()
        } else {
            format!("Active IDs: {}", self.active_ids.join(", "))
        }
    }

    /// Formats the most recently drained click/dismiss events for the inspector card.
    #[must_use]
    pub fn events_summary(&self) -> String {
        if self.polled_events.is_empty() {
            "Polled Events: (none)".to_owned()
        } else {
            let formatted: Vec<String> = self
                .polled_events
                .iter()
                .map(format_event_record)
                .collect();
            format!("Polled Events: {}", formatted.join(" · "))
        }
    }
}
