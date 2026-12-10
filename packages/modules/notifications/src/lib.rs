//! Local and remote OS notifications for Native View Engine: scheduling, action buttons, inline
//! replies, attachments, channels, badges, deep links, and push on Apple, Android, Web, Windows, and
//! Linux.
//!
//! The module docs (`packages/modules/notifications/docs/`) cover per-platform setup, scheduling,
//! interactive notifications, routing taps through `nativeview-router`, remote push (including the
//! iOS Notification Service Extension), and testing. This page summarizes the crate and the
//! platform-specific behavior.
//!
//! ## Platform backends
//!
//! | Platform | Implementation |
//! | :--- | :--- |
//! | macOS 13+ / iOS 16+ | `UNUserNotificationCenter`: scheduling, actions and inline replies, attachments, badge, foreground policy, APNs push, and the `NativeViewNotificationsExtensionApple` Notification Service Extension library |
//! | Android | `NotificationManager` / `NotificationChannel` host with `RemoteInput` replies, `AlarmManager` schedules, and a pluggable push transport (no AndroidX or Firebase dependency; FCM in the optional `android-fcm` library) |
//! | Web | `nativeview-notifications-web`: Service Worker `showNotification` (actions, images) or `new Notification(...)`, Web Push (VAPID), the Badging API, and schedules that run while the page is open |
//! | Windows 10/11 | WinRT toasts after `configure_windows_toasts` (actions, inline reply, hero image, one-shot schedules, Action Center history; badges and WNS for packaged apps); `Shell_NotifyIconW` balloons before that |
//! | Linux | C11 GIO D-Bus core (no `libnotify`, no GTK): `org.freedesktop.Notifications`, or the XDG notification portal inside Flatpak/Snap; in-process schedules, launcher badges, and UnifiedPush |
//! | Flutter | `nativeview_notifications_flutter` plugin over the Apple and Android hosts (iOS, macOS, Android) |
//! | Tests | [`MemoryNotifications`] |
//!
//! ## Quick start
//!
//! This runs against the in-memory backend used in tests. In an app, call the same methods on the
//! [`DirectNotificationsClient`] you get from the host.
//!
//! ```rust
//! use nativeview_notifications::{
//!     MemoryNotifications, NotificationAction, NotificationEvent, NotificationPermission,
//!     NotificationRequest, NotificationUrgency, NotificationsBackend,
//! };
//!
//! let host = MemoryNotifications::with_permission(NotificationPermission::Granted);
//!
//! host.schedule_or_show(
//!     NotificationRequest::new("sync-1", "Sync complete")
//!         .body("12 files updated")
//!         .subtitle("Workspace")
//!         .tag("sync")
//!         .urgency(NotificationUrgency::Normal)
//!         .url("myapp://sync/1")
//!         .action(NotificationAction::button("open", "Open"))
//!         .action(NotificationAction::button("dismiss", "Dismiss")),
//! )
//! .expect("schedule notification");
//!
//! host.simulate_click("sync-1", Some(0)).expect("click");
//! let events: Vec<NotificationEvent> = host
//!     .poll_events()
//!     .expect("poll")
//!     .into_iter()
//!     .map(NotificationEvent::from)
//!     .collect();
//! assert_eq!(
//!     events,
//!     vec![NotificationEvent::Clicked {
//!         id: "sync-1".to_owned(),
//!         action_id: Some("open".to_owned()),
//!         action_index: Some(0),
//!         url: Some("myapp://sync/1".to_owned()),
//!         data: Vec::new(),
//!         is_remote: false,
//!         foreground: true,
//!     }]
//! );
//! ```
//!
//! ## Feature flags
//!
//! - `spec` (default): request types, [`NotificationsBackend`] / [`NotificationsAsyncBackend`],
//!   [`DirectNotificationsClient`], [`NotificationsRules`], [`MemoryNotifications`], and
//!   [`NotificationEvent`]. Links no OS framework.
//! - `native`: compiles and links the OS notification core (`NativeNotifications`) on macOS/iOS,
//!   Linux, and Windows. Enable it only in host binaries, not in dynamically loaded app libraries.
//!
//! ## Platform notes
//!
//! ### Apple
//!
//! - `DelaySeconds` and `UnixTimestampMs` map to `UNTimeIntervalNotificationTrigger` (a timestamp
//!   keeps millisecond precision; one already in the past is delivered immediately); `CalendarDaily`
//!   and `CalendarWeekly` map to `UNCalendarNotificationTrigger`.
//! - Attachments are local `file://` images (10 MB), audio (5 MB), and video (50 MB); the file is
//!   copied, never moved. Remote media belongs in the Notification Service Extension.
//! - Channels do not exist (`Unsupported`). Without an app bundle (`cargo test`, `swift test`), OS
//!   calls return `Unsupported`.
//! - Remote push needs the app delegate's APNs callbacks forwarded to `NvApplePushDelegateBridge`
//!   (Swift) or `apple_push` (Rust); call `install()` from `didFinishLaunching` so the tap that
//!   launched the app is kept.
//!
//! ### Android
//!
//! Create `AndroidNotificationsHost` (artifact `nativeview-notifications-android`) in the launch
//! Activity and forward its intents and the permission result (`POST_NOTIFICATIONS` on Android 13+):
//!
//! ```kotlin
//! override fun onCreate(savedInstanceState: Bundle?) {
//!     super.onCreate(savedInstanceState)
//!     host = AndroidNotificationsHost(applicationContext, activity = this)
//!     host.handleLaunchIntent(intent)
//! }
//!
//! override fun onNewIntent(intent: Intent) {
//!     super.onNewIntent(intent)
//!     host.handleLaunchIntent(intent)
//! }
//!
//! override fun onRequestPermissionsResult(
//!     requestCode: Int,
//!     permissions: Array<out String>,
//!     grantResults: IntArray,
//! ) {
//!     super.onRequestPermissionsResult(requestCode, permissions, grantResults)
//!     host.onRequestPermissionsResult(requestCode, permissions, grantResults)
//! }
//! ```
//!
//! - Body taps and `foreground = true` actions open the launch Activity; background actions,
//!   `RemoteInput` replies, and dismissals are handled by a broadcast receiver.
//! - Channels (API 26+) map to `NotificationChannel`; posting to an unknown `channel_id` fails with
//!   `NotFound`. Schedules use `AlarmManager`, are stored in the app's files directory, and survive
//!   reboots; `exact = true` needs `SCHEDULE_EXACT_ALARM` or `USE_EXACT_ALARM`.
//! - The first `file://` (inside app storage) or `asset://` image is shown as a large picture.
//!   Badges are `Notification.number` on notifications posted afterwards.
//! - Remote push goes through a `PushTokenProvider`; `FcmPushTokenProvider.install()` from
//!   `nativeview-notifications-android-fcm` adds Firebase Cloud Messaging.
//!
//! ### Web
//!
//! See `nativeview-notifications-web`: action buttons, images, and Web Push need its Service Worker;
//! schedules run only while the page is open; channels and inline replies are `Unsupported`.
//!
//! ### Windows
//!
//! `NativeNotifications` starts with tray balloons (one at a time, no actions, no schedules). Call
//! `configure_windows_toasts` once at startup to switch to toasts:
//!
//! ```rust,ignore
//! use nativeview_notifications::{NativeNotifications, NotificationsBackend, WindowsToastConfig};
//!
//! let notifications = NativeNotifications::new();
//! notifications.configure_windows_toasts(&WindowsToastConfig {
//!     aumid: "Acme.Mail".into(),
//!     display_name: "Acme Mail".into(),
//!     icon_path: String::new(),
//!     // A GUID your app owns; Windows activates it for clicks, buttons, and replies.
//!     activator_clsid: "{5B0D3C8E-3F0A-4D7B-9E21-6C4A1B7F2D90}".into(),
//! })?;
//! assert!(notifications.capabilities()?.supports_action_buttons);
//! ```
//!
//! - Unpackaged apps get `HKCU` `AppUserModelId` and `CLSID\...\LocalServer32` registrations, so a
//!   toast clicked after the app exited relaunches it with `-Embedding`;
//!   `unregister_windows_toasts` removes them. Packaged apps use their package identity.
//! - Schedules are one-shot (`repeats: true` returns `Unsupported`). The first local-drive
//!   `file:///C:/...` image becomes the hero image. `url` and `data` travel in the activation
//!   arguments, limited to 5 KiB.
//! - Badges and WNS need a packaged (MSIX) app: `register_push` returns the channel URI, and raw
//!   WNS notifications arrive as `push_received` while the app runs. Channels and foreground
//!   policies do not exist.
//!
//! ### Linux
//!
//! - Uses `org.freedesktop.Notifications`, or the XDG portal inside Flatpak or Snap, each falling
//!   back to the other; `NV_NOTIFICATIONS_BACKEND=portal` or `=freedesktop` forces one.
//! - `Dismissed` is reported only by `org.freedesktop.Notifications` servers when the user closes a
//!   notification. `TextInput` actions are inline reply fields on XDG portals (version 2) that list
//!   the `im.reply-with-text` button purpose (`supports_inline_reply`), and plain buttons elsewhere.
//! - Schedules (all trigger kinds) live in the running process and are lost on exit: schedule again
//!   at startup.
//! - Launcher badges (`com.canonical.Unity.LauncherEntry`) need a `.desktop` file matching the
//!   application id. With a UnifiedPush distributor on the session bus, `register_push` returns its
//!   endpoint and messages arrive as `push_received` while the app runs.
//!
//! ### Flutter
//!
//! - `nativeview_notifications_flutter` runs the Apple and Android hosts on iOS, macOS, and
//!   Android. iOS forwards APNs callbacks automatically; a macOS `FlutterAppDelegate` forwards them
//!   to the `NvNotificationsFlutterPlugin` class methods (`didRegisterForRemoteNotifications`,
//!   `didFailToRegisterForRemoteNotifications`, `didReceiveRemoteNotification`).
//! - `DartNotificationsHost.attachEventSink` forwards live `clicked`, `dismissed`,
//!   `pushTokenChanged`, and `pushReceived` events into the runtime's Direct-FFI event sink.

#![cfg_attr(docsrs, feature(doc_cfg))]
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
        /// `true` when the interaction brought the app to the foreground (see
        /// [`NotificationEventRecord::foreground`]).
        foreground: bool,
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
        /// `true` when the interaction brought the app to the foreground (see
        /// [`NotificationEventRecord::foreground`]).
        foreground: bool,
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
                foreground: record.foreground,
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
                foreground: record.foreground,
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
                foreground,
            } => Ok(Self {
                kind: NotificationEventKind::Clicked,
                id,
                action_id,
                action_index,
                reply_text: None,
                url,
                data,
                is_remote,
                foreground,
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
                foreground: false,
            }),
            NotificationEvent::Replied {
                id,
                action_id,
                action_index,
                reply_text,
                url,
                data,
                is_remote,
                foreground,
            } => Ok(Self {
                kind: NotificationEventKind::Replied,
                id,
                action_id,
                action_index,
                reply_text: Some(reply_text),
                url,
                data,
                is_remote,
                foreground,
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
