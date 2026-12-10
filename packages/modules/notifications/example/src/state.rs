//! Preset notification payloads and the UI snapshot model for the Notifications showcase.

use nativeview_notifications::{
    ForegroundPresentation, NotificationAction, NotificationChannelSpec, NotificationDataEntry,
    NotificationEventKind, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationTrigger, NotificationUrgency, NotificationsCapabilities, PendingNotificationInfo,
    PushMessageRecord, PushRegistration, PushTransportKind,
};

/// Channel the showcase creates and posts the order preset to.
pub const SHOWCASE_CHANNEL_ID: &str = "showcase-updates";

/// Maximum rows kept in the event log.
pub const EVENT_LOG_CAP: usize = 12;

/// One notification preset posted by a showcase button.
#[derive(Debug, Clone, Copy)]
pub struct NotificationPreset {
    pub test_id: &'static str,
    pub button_label: &'static str,
    pub build: fn() -> NotificationRequest,
}

/// Chat message with Like / Open buttons and an inline reply, a deep link, and metadata.
fn chat_request() -> NotificationRequest {
    NotificationRequest::new("chat-alex", "Alex")
        .body("Are we still on for 6pm?")
        .subtitle("Messages")
        .tag("chat")
        .url("showcase://chat/alex")
        .data_entry("thread", "alex")
        .action(NotificationAction::background_button("like", "Like"))
        .action(NotificationAction::button("open", "Open"))
        .action(NotificationAction::text_input(
            "reply",
            "Reply",
            "Write a reply",
        ))
}

/// Order update on the showcase channel with a deep link, metadata, and an app badge.
fn order_request() -> NotificationRequest {
    NotificationRequest::new("order-1042", "Order shipped")
        .body("Order #1042 is on its way.")
        .channel_id(SHOWCASE_CHANNEL_ID)
        .url("showcase://orders/1042")
        .badge(1)
        .data_entry("order", "1042")
        .data_entry("carrier", "DHL")
        .action(NotificationAction::button("track", "Track"))
}

/// Critical reminder delivered by the OS scheduler after 10 seconds.
fn reminder_request() -> NotificationRequest {
    NotificationRequest::new("reminder-standup", "Standup")
        .body("Daily standup starts now.")
        .urgency(NotificationUrgency::Critical)
        .trigger(NotificationTrigger::delay_secs(10))
        .action(NotificationAction::background_button("snooze", "Snooze"))
        .action(NotificationAction::destructive_button("dismiss", "Dismiss").foreground(false))
}

/// Low-urgency silent notification.
fn silent_request() -> NotificationRequest {
    NotificationRequest::new("sync-done", "Sync finished")
        .body("14 records synced in the background.")
        .urgency(NotificationUrgency::Low)
        .silent(true)
}

/// Presets spanning inline reply, deep link + channel + badge, scheduling, and silent delivery.
pub const NOTIFICATION_PRESETS: [NotificationPreset; 4] = [
    NotificationPreset {
        test_id: "preset-chat",
        button_label: "Chat + reply",
        build: chat_request,
    },
    NotificationPreset {
        test_id: "preset-order",
        button_label: "Order (channel)",
        build: order_request,
    },
    NotificationPreset {
        test_id: "preset-reminder",
        button_label: "Reminder in 10s",
        build: reminder_request,
    },
    NotificationPreset {
        test_id: "preset-silent",
        button_label: "Silent sync",
        build: silent_request,
    },
];

/// The showcase notification channel.
#[must_use]
pub fn showcase_channel() -> NotificationChannelSpec {
    NotificationChannelSpec::new(SHOWCASE_CHANNEL_ID, "Showcase updates")
        .description("Notifications sent from the NativeView showcase")
        .urgency(NotificationUrgency::Critical)
}

#[must_use]
pub const fn permission_label(permission: NotificationPermission) -> &'static str {
    match permission {
        NotificationPermission::NotDetermined => "Not Determined",
        NotificationPermission::Denied => "Denied",
        NotificationPermission::Granted => "Granted",
        NotificationPermission::Provisional => "Provisional",
    }
}

#[must_use]
pub const fn transport_label(transport: PushTransportKind) -> &'static str {
    match transport {
        PushTransportKind::None => "none",
        PushTransportKind::Apns => "APNs",
        PushTransportKind::Fcm => "FCM",
        PushTransportKind::WebPush => "Web Push",
        PushTransportKind::Wns => "WNS",
        PushTransportKind::UnifiedPush => "UnifiedPush",
        PushTransportKind::Custom => "custom",
    }
}

/// Supported feature names of `caps`, e.g. `"scheduling, actions, inline reply"`.
#[must_use]
pub fn capabilities_summary(caps: &NotificationsCapabilities) -> String {
    let flags = [
        (caps.supports_scheduling, "scheduling"),
        (caps.supports_repeating_schedule, "repeating"),
        (caps.supports_action_buttons, "actions"),
        (caps.supports_inline_reply, "inline reply"),
        (caps.supports_channels, "channels"),
        (caps.supports_attachments, "attachments"),
        (caps.supports_app_badge, "badge"),
        (caps.supports_remote_push, "remote push"),
        (caps.supports_foreground_policy, "foreground policy"),
    ];
    let supported: Vec<&str> = flags
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, name)| *name)
        .collect();
    if supported.is_empty() {
        "Capabilities: none".to_owned()
    } else {
        format!(
            "Capabilities: {} · up to {} actions · push {}",
            supported.join(", "),
            caps.max_actions,
            transport_label(caps.push_transport)
        )
    }
}

fn data_summary(data: &[NotificationDataEntry]) -> String {
    let pairs: Vec<String> = data
        .iter()
        .map(|e| format!("{}={}", e.key, e.value))
        .collect();
    format!("data {}", pairs.join(", "))
}

/// One event log row: `Replied chat-alex · action reply (#2) · reply "Sure" · url … · data … ·
/// background` (`background` marks actions handled without opening the app).
#[must_use]
pub fn format_event_record(rec: &NotificationEventRecord) -> String {
    let verb = match rec.kind {
        NotificationEventKind::Clicked => "Clicked",
        NotificationEventKind::Replied => "Replied",
        NotificationEventKind::Dismissed => "Dismissed",
    };
    let mut parts = vec![format!("{verb} {}", rec.id)];
    if let Some(action) = rec.action_id.as_deref() {
        parts.push(match rec.action_index {
            Some(idx) => format!("action {action} (#{idx})"),
            None => format!("action {action}"),
        });
    }
    if let Some(reply) = rec.reply_text.as_deref() {
        parts.push(format!("reply {reply:?}"));
    }
    if let Some(url) = rec.url.as_deref() {
        parts.push(format!("url {url}"));
    }
    if !rec.data.is_empty() {
        parts.push(data_summary(&rec.data));
    }
    if !rec.foreground && rec.kind != NotificationEventKind::Dismissed {
        parts.push("background".to_owned());
    }
    if rec.is_remote {
        parts.push("remote".to_owned());
    }
    parts.join(" · ")
}

/// One event log row for an inbound remote push.
#[must_use]
pub fn format_push_message(msg: &PushMessageRecord) -> String {
    let mut parts = vec![format!("Push {}", msg.id)];
    if let Some(title) = msg.title.as_deref() {
        parts.push(format!("title {title:?}"));
    }
    if msg.silent {
        parts.push("silent".to_owned());
    }
    if let Some(url) = msg.url.as_deref() {
        parts.push(format!("url {url}"));
    }
    if !msg.data.is_empty() {
        parts.push(data_summary(&msg.data));
    }
    parts.join(" · ")
}

/// Live UI readout model.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationsSnapshot {
    pub capabilities: Option<NotificationsCapabilities>,
    pub permission: NotificationPermission,
    pub pending: Vec<PendingNotificationInfo>,
    pub delivered: Vec<String>,
    pub channel_created: bool,
    pub badge: Option<u32>,
    pub presentation: ForegroundPresentation,
    pub registration: Option<PushRegistration>,
    /// Newest first, at most [`EVENT_LOG_CAP`] rows.
    pub event_log: Vec<String>,
    pub last_op: String,
    pub last_error: Option<String>,
}

impl Default for NotificationsSnapshot {
    fn default() -> Self {
        Self {
            capabilities: None,
            permission: NotificationPermission::NotDetermined,
            pending: Vec::new(),
            delivered: Vec::new(),
            channel_created: false,
            badge: None,
            presentation: ForegroundPresentation::all(),
            registration: None,
            event_log: Vec::new(),
            last_op: "Ready".to_owned(),
            last_error: None,
        }
    }
}

impl NotificationsSnapshot {
    /// Prepends `rows` (oldest first) to the event log, keeping the newest [`EVENT_LOG_CAP`].
    pub fn log(&mut self, rows: impl IntoIterator<Item = String>) {
        for row in rows {
            self.event_log.insert(0, row);
        }
        self.event_log.truncate(EVENT_LOG_CAP);
    }

    #[must_use]
    pub fn pending_summary(&self) -> String {
        if self.pending.is_empty() {
            return "Pending: (none)".to_owned();
        }
        let rows: Vec<String> = self
            .pending
            .iter()
            .map(|p| {
                if p.repeats {
                    format!("{} (repeats)", p.id)
                } else {
                    p.id.clone()
                }
            })
            .collect();
        format!("Pending: {}", rows.join(", "))
    }

    #[must_use]
    pub fn delivered_summary(&self) -> String {
        if self.delivered.is_empty() {
            "Delivered: (none)".to_owned()
        } else {
            format!("Delivered: {}", self.delivered.join(", "))
        }
    }

    #[must_use]
    pub fn settings_summary(&self) -> String {
        let p = self.presentation;
        let on = |flag: bool, name: &'static str| if flag { Some(name) } else { None };
        let fg: Vec<&str> = [
            on(p.show_banner, "banner"),
            on(p.play_sound, "sound"),
            on(p.update_badge, "badge"),
            on(p.add_to_list, "list"),
        ]
        .into_iter()
        .flatten()
        .collect();
        format!(
            "Channel {}: {} · Badge: {} · Foreground: {}",
            SHOWCASE_CHANNEL_ID,
            if self.channel_created {
                "created"
            } else {
                "not created"
            },
            self.badge
                .map_or_else(|| "none".to_owned(), |n| n.to_string()),
            if fg.is_empty() {
                "quiet".to_owned()
            } else {
                fg.join(" + ")
            },
        )
    }

    #[must_use]
    pub fn push_summary(&self) -> String {
        match &self.registration {
            Some(reg) => format!("Push: {} {}", transport_label(reg.transport), reg.token),
            None => "Push: not registered".to_owned(),
        }
    }
}
