//! Ergonomic Rust builders and constructors for Notifications v2 spec types.

use crate::spec::{
    ForegroundPresentation, NotificationAction, NotificationActionKind, NotificationAttachment,
    NotificationAttachmentKind, NotificationChannelSpec, NotificationDataEntry,
    NotificationRequest, NotificationTrigger, NotificationTriggerKind, NotificationUrgency,
    PushRegisterConfig,
};

impl ForegroundPresentation {
    /// Shows banner, sound (unless notification is `silent`), badge, and list entry.
    #[inline]
    pub const fn all() -> Self {
        Self {
            show_banner: true,
            play_sound: true,
            update_badge: true,
            add_to_list: true,
        }
    }

    /// Displays the banner and list entry silently while the app is foregrounded.
    #[inline]
    pub const fn silent_banner() -> Self {
        Self {
            show_banner: true,
            play_sound: false,
            update_badge: true,
            add_to_list: true,
        }
    }

    /// Suppresses foreground alert banners and sounds (keeps badge updates off as well).
    #[inline]
    pub const fn suppressed() -> Self {
        Self {
            show_banner: false,
            play_sound: false,
            update_badge: false,
            add_to_list: false,
        }
    }
}

impl NotificationTrigger {
    /// Immediate delivery (equivalent to `trigger: None`).
    #[inline]
    pub const fn immediate() -> Self {
        Self {
            kind: NotificationTriggerKind::Immediate,
            value_i64: 0,
            hour: 0,
            minute: 0,
            weekday: 0,
            repeats: false,
            exact: false,
        }
    }

    /// One-shot delivery after `seconds` seconds.
    #[inline]
    pub const fn delay_secs(seconds: i64) -> Self {
        Self {
            kind: NotificationTriggerKind::DelaySeconds,
            value_i64: seconds,
            hour: 0,
            minute: 0,
            weekday: 0,
            repeats: false,
            exact: false,
        }
    }

    /// Repeating delivery every `seconds` seconds (must be `>= 60` for Apple compatibility).
    #[inline]
    pub const fn repeating_secs(seconds: i64) -> Self {
        Self {
            kind: NotificationTriggerKind::DelaySeconds,
            value_i64: seconds,
            hour: 0,
            minute: 0,
            weekday: 0,
            repeats: true,
            exact: false,
        }
    }

    /// One-shot delivery at the absolute UTC timestamp `unix_ms` (milliseconds since Unix epoch).
    #[inline]
    pub const fn at_unix_ms(unix_ms: i64) -> Self {
        Self {
            kind: NotificationTriggerKind::UnixTimestampMs,
            value_i64: unix_ms,
            hour: 0,
            minute: 0,
            weekday: 0,
            repeats: false,
            exact: false,
        }
    }

    /// Local daily schedule at `(hour, minute)`.
    #[inline]
    pub const fn daily(hour: u8, minute: u8, repeats: bool) -> Self {
        Self {
            kind: NotificationTriggerKind::CalendarDaily,
            value_i64: 0,
            hour,
            minute,
            weekday: 0,
            repeats,
            exact: false,
        }
    }

    /// Local weekly schedule on ISO `weekday` (`1` = Mon .. `7` = Sun) at `(hour, minute)`.
    #[inline]
    pub const fn weekly(weekday: u8, hour: u8, minute: u8, repeats: bool) -> Self {
        Self {
            kind: NotificationTriggerKind::CalendarWeekly,
            value_i64: 0,
            hour,
            minute,
            weekday,
            repeats,
            exact: false,
        }
    }

    /// Marks this trigger as preferring exact OS alarm scheduling when authorized.
    #[inline]
    pub const fn with_exact(mut self, exact: bool) -> Self {
        self.exact = exact;
        self
    }
}

impl NotificationAction {
    /// Creates a standard foreground action button.
    pub fn button(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: NotificationActionKind::Button,
            destructive: false,
            foreground: true,
            input_placeholder: None,
            submit_label: None,
        }
    }

    /// Creates a background (non-activating) action button.
    pub fn background_button(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            foreground: false,
            ..Self::button(id, label)
        }
    }

    /// Creates a destructive action button.
    pub fn destructive_button(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            destructive: true,
            ..Self::button(id, label)
        }
    }

    /// Creates an inline text-reply action (`UNTextInputNotificationAction` / Android `RemoteInput`).
    pub fn text_input(
        id: impl Into<String>,
        label: impl Into<String>,
        placeholder: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: NotificationActionKind::TextInput,
            destructive: false,
            foreground: false,
            input_placeholder: Some(placeholder.into()),
            submit_label: Some("Send".to_owned()),
        }
    }

    /// Sets the submit button label for a `TextInput` action.
    pub fn with_submit_label(mut self, submit_label: impl Into<String>) -> Self {
        self.submit_label = Some(submit_label.into());
        self
    }
}

impl NotificationAttachment {
    /// Creates an image attachment descriptor.
    pub fn image(uri: impl Into<String>) -> Self {
        Self {
            uri: uri.into(),
            kind: NotificationAttachmentKind::Image,
            mime_type: None,
        }
    }

    /// Sets an explicit MIME type hint (e.g. `"image/png"`).
    pub fn with_mime_type(mut self, mime: impl Into<String>) -> Self {
        self.mime_type = Some(mime.into());
        self
    }
}

impl NotificationChannelSpec {
    /// Creates a default normal-urgency notification channel specification.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: None,
            urgency: NotificationUrgency::Normal,
            silent: false,
            vibration: true,
            show_badge: true,
            group_id: None,
        }
    }
}

impl PushRegisterConfig {
    /// Creates a Web Push registration configuration using a base64url VAPID public key.
    pub fn web_push(vapid_public_key: impl Into<String>) -> Self {
        Self {
            vapid_public_key: Some(vapid_public_key.into()),
            service_worker_path: Some("/nv-notifications-sw.js".to_owned()),
            request_provisional: false,
        }
    }
}

impl NotificationRequest {
    /// Starts a new immediate, normal-urgency notification request with `id` and `title`.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            body: String::new(),
            subtitle: None,
            tag: None,
            channel_id: None,
            urgency: NotificationUrgency::Normal,
            silent: false,
            badge: None,
            url: None,
            trigger: None,
            actions: Vec::new(),
            attachments: Vec::new(),
            data: Vec::new(),
        }
    }

    /// Sets the notification body text.
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// Sets an optional secondary heading / subtitle.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Sets an optional grouping / thread tag.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Routes this notification to a custom channel created via `upsert_channel`.
    pub fn channel_id(mut self, channel_id: impl Into<String>) -> Self {
        self.channel_id = Some(channel_id.into());
        self
    }

    /// Sets the relative urgency hint.
    pub fn urgency(mut self, urgency: NotificationUrgency) -> Self {
        self.urgency = urgency;
        self
    }

    /// Suppresses sound when `true`.
    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = silent;
        self
    }

    /// Sets an optional app icon badge number associated with this notification.
    pub fn badge(mut self, count: u32) -> Self {
        self.badge = Some(count);
        self
    }

    /// Attaches a deep-link URL routed into `nativeview-router` on tap.
    pub fn url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Schedules this notification with `trigger`.
    pub fn trigger(mut self, trigger: NotificationTrigger) -> Self {
        self.trigger = Some(trigger);
        self
    }

    /// Appends an interactive action button or inline text-reply action.
    pub fn action(mut self, action: NotificationAction) -> Self {
        self.actions.push(action);
        self
    }

    /// Appends a media attachment.
    pub fn attachment(mut self, attachment: NotificationAttachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    /// Appends an application key-value metadata entry.
    pub fn data_entry(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.data.push(NotificationDataEntry {
            key: key.into(),
            value: value.into(),
        });
        self
    }
}
