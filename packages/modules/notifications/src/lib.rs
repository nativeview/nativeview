//! Cross-platform native OS notifications capability module (`SLOT_NOTIFICATIONS`).
//!
//! Provides a single Direct-FFI specification ([`spec`]), shared validation and control-character
//! sanitization ([`contract`]), fluent request builders ([`builder`]), deterministic
//! [`MemoryNotifications`] for headless tests, and opt-in native OS backends behind the `native`
//! Cargo feature:
//!
//! - **macOS / iOS**: `UNUserNotificationCenter` (`UserNotifications.framework`) + standalone
//!   `NativeViewNotificationsExtensionApple` iOS Notification Service Extension (NSE).
//! - **Linux**: Pure-C11 `org.freedesktop.Notifications` + `org.freedesktop.portal.Notification`
//!   v2 D-Bus client over `GIO` (zero `libnotify`, zero GTK3).
//! - **Windows**: WinRT `ToastNotificationManager` + `Shell_NotifyIconW` fallback.
//! - **Android**: Pure `NotificationManager` / `NotificationChannel` / `AlarmManager` / `RemoteInput`
//!   Java host (zero AndroidX, zero Firebase) with opt-in `android-fcm` adapter.
//! - **Web**: Browser `ServiceWorkerRegistration.showNotification()` + Web Push (`PushManager`) +
//!   `Notification` Web API leaf (`nativeview-notifications-web`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

/// Ergonomic builders and constructors for notification requests, triggers, actions, and channels.
pub mod builder;
/// Single-source `#[derive(NvAbi)]` C-ABI records shared with the C/C++ OS cores.
pub mod c_abi;
/// Shared notification validation policy (`NOTIFICATIONS_POLICY`) and Direct-FFI contract.
pub mod contract;
mod memory;
/// Native OS notification backends (Apple, Linux GIO D-Bus, Windows).
#[cfg(feature = "native")]
pub mod native;
/// Bounded FIFO queues for notification interaction events and remote push messages.
pub mod queues;
/// Generated Direct-FFI hybrid specification for native notifications.
pub mod spec;
/// Zero-allocation validation and control-character sanitization helpers.
pub mod validate;

pub use contract::{
    MAX_NOTIFICATION_ACTION_ID_BYTES, MAX_NOTIFICATION_ACTION_LABEL_BYTES,
    MAX_NOTIFICATION_ACTIONS, MAX_NOTIFICATION_ATTACHMENT_URI_BYTES, MAX_NOTIFICATION_ATTACHMENTS,
    MAX_NOTIFICATION_BODY_BYTES, MAX_NOTIFICATION_CHANNEL_DESC_BYTES,
    MAX_NOTIFICATION_CHANNEL_ID_BYTES, MAX_NOTIFICATION_CHANNEL_NAME_BYTES,
    MAX_NOTIFICATION_DATA_ENTRIES, MAX_NOTIFICATION_DATA_KEY_BYTES,
    MAX_NOTIFICATION_DATA_VALUE_BYTES, MAX_NOTIFICATION_ID_BYTES, MAX_NOTIFICATION_MIME_TYPE_BYTES,
    MAX_NOTIFICATION_PENDING_EVENTS, MAX_NOTIFICATION_PENDING_LIST,
    MAX_NOTIFICATION_PUSH_TOKEN_BYTES, MAX_NOTIFICATION_REPLY_BYTES,
    MAX_NOTIFICATION_SUBTITLE_BYTES, MAX_NOTIFICATION_TAG_BYTES, MAX_NOTIFICATION_TITLE_BYTES,
    MAX_NOTIFICATION_URL_BYTES, MAX_PENDING_EVENTS, NOTIFICATIONS_POLICY, NotificationsRules,
    PendingNotificationEventQueue, PendingPushMessageQueue, data_entry, sanitize_body,
    sanitize_notification_channel, sanitize_notification_channel_if_unchecked,
    sanitize_notification_request, sanitize_notification_request_if_unchecked,
    sanitize_single_line, validate_notification_action, validate_notification_action_id,
    validate_notification_attachment, validate_notification_channel,
    validate_notification_channel_id, validate_notification_channel_id_if_unchecked,
    validate_notification_data, validate_notification_id, validate_notification_id_if_unchecked,
    validate_notification_id_utf8, validate_notification_reply, validate_notification_request,
    validate_notification_tag, validate_notification_trigger, validate_notification_url,
    validate_push_message, validate_push_register_config,
    validate_push_register_config_if_unchecked,
};
pub use memory::MemoryNotifications;
#[cfg(feature = "native")]
pub use native::NativeNotifications;
#[cfg(all(feature = "native", target_os = "windows"))]
pub use native::WindowsToastConfig;
#[cfg(all(feature = "native", any(target_os = "macos", target_os = "ios")))]
pub use native::apple_push;
pub use spec::{
    DirectNotificationsClient, ForegroundPresentation, NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
    NV_MOD_NOTIFICATIONS_SERVICE_ID, NotificationAction, NotificationActionKind,
    NotificationAttachment, NotificationAttachmentKind, NotificationChannelSpec,
    NotificationDataEntry, NotificationEventKind, NotificationEventRecord, NotificationPermission,
    NotificationRequest, NotificationTrigger, NotificationTriggerKind, NotificationUrgency,
    NotificationsAsyncBackend, NotificationsBackend, NotificationsCapabilities,
    NotificationsClickedEvent, NotificationsContract, NotificationsDismissedEvent,
    NotificationsProvider, NotificationsPushReceivedEvent, NotificationsPushTokenChangedEvent,
    NotificationsService, NvModNotificationsHostOps, PendingNotificationInfo, PushMessageRecord,
    PushRegisterConfig, PushRegistration, PushTransportKind, box_notifications_host_ops,
    decode_notifications_clicked, decode_notifications_dismissed,
    decode_notifications_push_received, decode_notifications_push_token_changed,
    emit_notifications_clicked, emit_notifications_dismissed, emit_notifications_push_received,
    emit_notifications_push_token_changed,
};

use nativeview_host_services::{SLOT_NOTIFICATIONS, ServiceSlot, ServiceSlotId};

/// Wire method ID for [`NotificationsBackend::capabilities`].
pub const METHOD_CAPABILITIES: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CAPABILITIES;
/// Wire method ID for [`NotificationsBackend::check_permission`].
pub const METHOD_CHECK_PERMISSION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CHECK_PERMISSION;
/// Wire method ID for [`NotificationsAsyncBackend::request_permission`].
pub const METHOD_REQUEST_PERMISSION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_REQUEST_PERMISSION;
/// Wire method ID for [`NotificationsBackend::schedule_or_show`].
pub const METHOD_SCHEDULE_OR_SHOW: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_SCHEDULE_OR_SHOW;
/// Wire method ID for [`NotificationsBackend::cancel_notification`].
pub const METHOD_CANCEL_NOTIFICATION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CANCEL_NOTIFICATION;
/// Wire method ID for [`NotificationsBackend::cancel_all`].
pub const METHOD_CANCEL_ALL: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CANCEL_ALL;
/// Wire method ID for [`NotificationsBackend::list_pending`].
pub const METHOD_LIST_PENDING: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_LIST_PENDING;
/// Wire method ID for [`NotificationsBackend::list_delivered`].
pub const METHOD_LIST_DELIVERED: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_LIST_DELIVERED;
/// Wire method ID for [`NotificationsBackend::upsert_channel`].
pub const METHOD_UPSERT_CHANNEL: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_UPSERT_CHANNEL;
/// Wire method ID for [`NotificationsBackend::delete_channel`].
pub const METHOD_DELETE_CHANNEL: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_DELETE_CHANNEL;
/// Wire method ID for [`NotificationsBackend::set_badge_count`].
pub const METHOD_SET_BADGE_COUNT: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_SET_BADGE_COUNT;
/// Wire method ID for [`NotificationsBackend::set_foreground_presentation`].
pub const METHOD_SET_FOREGROUND_PRESENTATION: u32 =
    spec::NV_MOD_NOTIFICATIONS_METHOD_SET_FOREGROUND_PRESENTATION;
/// Wire method ID for [`NotificationsAsyncBackend::register_push`].
pub const METHOD_REGISTER_PUSH: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_REGISTER_PUSH;
/// Wire method ID for [`NotificationsAsyncBackend::unregister_push`].
pub const METHOD_UNREGISTER_PUSH: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_UNREGISTER_PUSH;
/// Wire method ID for [`NotificationsBackend::current_push_registration`].
pub const METHOD_CURRENT_PUSH_REGISTRATION: u32 =
    spec::NV_MOD_NOTIFICATIONS_METHOD_CURRENT_PUSH_REGISTRATION;
/// Wire method ID for [`NotificationsBackend::poll_events`].
pub const METHOD_POLL_EVENTS: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_POLL_EVENTS;
/// Wire method ID for [`NotificationsBackend::poll_push_messages`].
pub const METHOD_POLL_PUSH_MESSAGES: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_POLL_PUSH_MESSAGES;

/// Push event ID for user click/action/reply activation.
pub const EVENT_CLICKED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_CLICKED;
/// Push event ID for user dismissal.
pub const EVENT_DISMISSED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_DISMISSED;
/// Retained push event ID for remote push device-token registration or rotation.
pub const EVENT_PUSH_TOKEN_CHANGED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_PUSH_TOKEN_CHANGED;
/// Push event ID for inbound foreground or silent background remote push payloads.
pub const EVENT_PUSH_RECEIVED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_PUSH_RECEIVED;

/// Ergonomic Rust representation of a notification interaction or remote push event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationEvent {
    /// The user clicked the notification body (`action_id = None`) or an action button.
    Clicked {
        /// Deterministic notification identifier.
        id: String,
        /// Action identifier when an action button was activated.
        action_id: Option<String>,
        /// Zero-based action button index, or `None` for body clicks.
        action_index: Option<u32>,
        /// Deep-link URI attached to the notification, if any.
        url: Option<String>,
        /// Application key-value metadata attached to the notification.
        data: Vec<NotificationDataEntry>,
        /// `true` when the notification originated from a remote push payload.
        is_remote: bool,
    },
    /// The user dismissed or closed the notification.
    Dismissed {
        /// Deterministic notification identifier.
        id: String,
    },
    /// The user submitted an inline text reply from a notification action.
    Replied {
        /// Deterministic notification identifier.
        id: String,
        /// Action identifier of the text-input action.
        action_id: Option<String>,
        /// Zero-based index into `actions`.
        action_index: Option<u32>,
        /// Sanitized reply text submitted by the user.
        reply_text: String,
        /// Deep-link URI attached to the notification, if any.
        url: Option<String>,
        /// Application key-value metadata attached to the notification.
        data: Vec<NotificationDataEntry>,
        /// `true` when the notification originated from a remote push payload.
        is_remote: bool,
    },
    /// The device's remote push token was registered or rotated.
    PushTokenChanged(PushRegistration),
    /// A foreground or silent background remote push payload was received.
    PushReceived(PushMessageRecord),
}

impl From<NotificationEventRecord> for NotificationEvent {
    #[inline]
    fn from(record: NotificationEventRecord) -> Self {
        match record.kind {
            NotificationEventKind::Clicked => Self::Clicked {
                id: record.id,
                action_id: record.action_id,
                action_index: record.action_index,
                url: record.url,
                data: record.data,
                is_remote: record.is_remote,
            },
            NotificationEventKind::Dismissed => Self::Dismissed { id: record.id },
            NotificationEventKind::Replied => Self::Replied {
                id: record.id,
                action_id: record.action_id,
                action_index: record.action_index,
                reply_text: record.reply_text.unwrap_or_default(),
                url: record.url,
                data: record.data,
                is_remote: record.is_remote,
            },
        }
    }
}

/// Converts an interaction event back into its wire record; remote push variants
/// (`PushTokenChanged`, `PushReceived`) have no [`NotificationEventRecord`] form and are returned
/// unchanged as the error.
impl TryFrom<NotificationEvent> for NotificationEventRecord {
    type Error = NotificationEvent;

    #[inline]
    fn try_from(event: NotificationEvent) -> Result<Self, Self::Error> {
        match event {
            NotificationEvent::Clicked {
                id,
                action_id,
                action_index,
                url,
                data,
                is_remote,
            } => Ok(Self {
                kind: NotificationEventKind::Clicked,
                id,
                action_id,
                action_index,
                reply_text: None,
                url,
                data,
                is_remote,
            }),
            NotificationEvent::Dismissed { id } => Ok(Self {
                kind: NotificationEventKind::Dismissed,
                id,
                action_id: None,
                action_index: None,
                reply_text: None,
                url: None,
                data: Vec::new(),
                is_remote: false,
            }),
            NotificationEvent::Replied {
                id,
                action_id,
                action_index,
                reply_text,
                url,
                data,
                is_remote,
            } => Ok(Self {
                kind: NotificationEventKind::Replied,
                id,
                action_id,
                action_index,
                reply_text: Some(reply_text),
                url,
                data,
                is_remote,
            }),
            push
            @ (NotificationEvent::PushTokenChanged(_) | NotificationEvent::PushReceived(_)) => {
                Err(push)
            }
        }
    }
}

impl NotificationEvent {
    /// Parses a Direct-FFI push event belonging to [`NV_MOD_NOTIFICATIONS_SERVICE_ID`].
    #[inline]
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match event_id {
            EVENT_CLICKED => decode_notifications_clicked(payload)
                .ok()
                .map(|ev| Self::from(ev.event)),
            EVENT_DISMISSED => decode_notifications_dismissed(payload)
                .ok()
                .map(|ev| Self::Dismissed { id: ev.id }),
            EVENT_PUSH_TOKEN_CHANGED => decode_notifications_push_token_changed(payload)
                .ok()
                .map(|ev| Self::PushTokenChanged(ev.registration)),
            EVENT_PUSH_RECEIVED => decode_notifications_push_received(payload)
                .ok()
                .map(|ev| Self::PushReceived(ev.message)),
            _ => None,
        }
    }
}

impl ServiceSlot for NotificationsService {
    const SLOT: ServiceSlotId = SLOT_NOTIFICATIONS;
}
