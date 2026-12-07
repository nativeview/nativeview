//! Cross-platform native OS notifications capability module (`SLOT_NOTIFICATIONS`).
//!
//! Provides a single Direct-FFI specification ([`spec`]), shared validation and control-character
//! sanitization ([`contract`]), deterministic [`MemoryNotifications`] for headless tests, and
//! opt-in native OS backends behind the `native` Cargo feature:
//!
//! - **macOS / iOS**: `UNUserNotificationCenter` (`UserNotifications.framework`) with automatic
//!   detection of unbundled/headless executables so test binaries never abort on Objective-C
//!   exceptions.
//! - **Linux**: Pure-C11 `org.freedesktop.Notifications` D-Bus client over `GIO` (`GDBusConnection`,
//!   zero `libnotify`, zero GTK3).
//! - **Windows**: Pure-C11 Win32 `Shell_NotifyIconW` (`NIF_INFO`) over a hidden message window
//!   (works for unpackaged desktop executables without requiring MSIX package identity).
//! - **Android**: Pure `NotificationManager` / `NotificationChannel` Java host (zero AndroidX).
//! - **Web**: Browser `Notification` Web API leaf (`nativeview-notifications-web`).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

/// Generated Direct-FFI hybrid specification for native notifications.
pub mod spec;
/// Shared notification validation policy, sanitization helpers, and bounded event queue.
pub mod contract;
mod memory;
/// Native OS notification backends (Apple, Linux GIO D-Bus, Windows Win32).
#[cfg(feature = "native")]
pub mod native;

pub use contract::{
    is_in_notifications_contract_scope, sanitize_body, sanitize_notification_request,
    sanitize_notification_request_if_unchecked, sanitize_single_line, validate_notification_id,
    validate_notification_id_if_unchecked, validate_notification_id_utf8,
    validate_notification_request, validate_notification_tag, NotificationsRules,
    PendingNotificationEventQueue, MAX_NOTIFICATION_ACTION_LABELS,
    MAX_NOTIFICATION_ACTION_LABEL_BYTES, MAX_NOTIFICATION_BODY_BYTES, MAX_NOTIFICATION_ID_BYTES,
    MAX_NOTIFICATION_PENDING_EVENTS, MAX_NOTIFICATION_SUBTITLE_BYTES, MAX_NOTIFICATION_TAG_BYTES,
    MAX_NOTIFICATION_TITLE_BYTES, MAX_PENDING_EVENTS, NOTIFICATIONS_POLICY,
};
pub use memory::MemoryNotifications;
#[cfg(feature = "native")]
pub use native::NativeNotifications;
pub use spec::{
    box_notifications_host_ops, decode_notifications_clicked, decode_notifications_dismissed,
    emit_notifications_clicked, emit_notifications_dismissed, DirectNotificationsClient,
    NotificationEventKind, NotificationEventRecord, NotificationPermission, NotificationRequest,
    NotificationUrgency, NotificationsAsyncBackend, NotificationsBackend,
    NotificationsClickedEvent, NotificationsContract, NotificationsDismissedEvent,
    NotificationsProvider, NotificationsService, NvModNotificationsHostOps,
    NV_MOD_NOTIFICATIONS_SCHEMA_HASH, NV_MOD_NOTIFICATIONS_SERVICE_ID,
};

use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_NOTIFICATIONS};

/// Wire method ID for [`NotificationsBackend::check_permission`].
pub const METHOD_CHECK_PERMISSION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CHECK_PERMISSION;
/// Wire method ID for [`NotificationsBackend::request_permission`].
pub const METHOD_REQUEST_PERMISSION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_REQUEST_PERMISSION;
/// Wire method ID for [`NotificationsBackend::schedule_or_show`].
pub const METHOD_SCHEDULE_OR_SHOW: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_SCHEDULE_OR_SHOW;
/// Wire method ID for [`NotificationsBackend::cancel_notification`].
pub const METHOD_CANCEL_NOTIFICATION: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CANCEL_NOTIFICATION;
/// Wire method ID for [`NotificationsBackend::cancel_all`].
pub const METHOD_CANCEL_ALL: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_CANCEL_ALL;
/// Wire method ID for [`NotificationsBackend::poll_events`].
pub const METHOD_POLL_EVENTS: u32 = spec::NV_MOD_NOTIFICATIONS_METHOD_POLL_EVENTS;

/// Push event ID for user click/action activation.
pub const EVENT_CLICKED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_CLICKED;
/// Push event ID for user dismissal.
pub const EVENT_DISMISSED: u32 = spec::NV_MOD_NOTIFICATIONS_EVENT_DISMISSED;

/// Ergonomic Rust representation of a notification interaction event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationEvent {
    /// The user clicked the notification body (`action_index = None`) or an action button (`Some(idx)`).
    Clicked {
        /// Deterministic notification identifier.
        id: String,
        /// Zero-based action button index, or `None` for body clicks.
        action_index: Option<u32>,
    },
    /// The user dismissed or closed the notification.
    Dismissed {
        /// Deterministic notification identifier.
        id: String,
    },
}

impl From<NotificationEventRecord> for NotificationEvent {
    #[inline]
    fn from(record: NotificationEventRecord) -> Self {
        match record.kind {
            NotificationEventKind::Clicked => Self::Clicked {
                id: record.id,
                action_index: record.action_index,
            },
            NotificationEventKind::Dismissed => Self::Dismissed { id: record.id },
        }
    }
}

impl From<NotificationEvent> for NotificationEventRecord {
    #[inline]
    fn from(event: NotificationEvent) -> Self {
        match event {
            NotificationEvent::Clicked { id, action_index } => Self {
                kind: NotificationEventKind::Clicked,
                id,
                action_index,
            },
            NotificationEvent::Dismissed { id } => Self {
                kind: NotificationEventKind::Dismissed,
                id,
                action_index: None,
            },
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
                .map(|ev| Self::Clicked {
                    id: ev.id,
                    action_index: ev.action_index,
                }),
            EVENT_DISMISSED => decode_notifications_dismissed(payload)
                .ok()
                .map(|ev| Self::Dismissed { id: ev.id }),
            _ => None,
        }
    }
}

impl ServiceSlot for NotificationsService {
    const SLOT: ServiceSlotId = SLOT_NOTIFICATIONS;
}
