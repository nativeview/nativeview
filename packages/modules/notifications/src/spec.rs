#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "notifications")]
pub mod ffi {
    /// OS authorization state for delivering user-visible notifications.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationPermission {
        /// The user has not yet been prompted or the runtime cannot query authorization state.
        NotDetermined = 0,
        /// The user or OS policy denied notification delivery.
        Denied = 1,
        /// The app is authorized to display notifications.
        Granted = 2,
        /// Quiet/provisional authorization granted (e.g. Apple provisional delivery).
        Provisional = 3,
    }

    /// Relative urgency hint mapped onto platform notification priority/interruption APIs.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationUrgency {
        /// Low-priority background notification (passive/minimal interruption).
        Low = 0,
        /// Standard user notification (default OS behavior).
        Normal = 1,
        /// Time-sensitive / high-priority notification.
        Critical = 2,
    }

    /// Discriminant for polled [`NotificationEventRecord`] entries.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationEventKind {
        /// The user clicked the notification body or one of its action buttons.
        Clicked = 1,
        /// The user dismissed or closed the notification.
        Dismissed = 2,
        /// The user submitted an inline text reply from a notification action.
        Replied = 3,
    }

    /// Delivery schedule trigger type for [`NotificationTrigger`].
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationTriggerKind {
        /// Deliver immediately.
        Immediate = 0,
        /// Deliver after `value_i64` seconds (repeats when `repeats = true`).
        DelaySeconds = 1,
        /// Deliver at the absolute Unix epoch timestamp `value_i64` (milliseconds UTC).
        UnixTimestampMs = 2,
        /// Deliver daily at local `(hour, minute)`.
        CalendarDaily = 3,
        /// Deliver weekly on ISO `weekday` (`1` = Monday .. `7` = Sunday) at local `(hour, minute)`.
        CalendarWeekly = 4,
    }

    /// Interaction mode for a [`NotificationAction`] button.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationActionKind {
        /// Standard tap button.
        Button = 0,
        /// Inline text-reply action (`UNTextInputNotificationAction` / Android `RemoteInput` / Windows Toast input).
        TextInput = 1,
    }

    /// Media type of a [`NotificationAttachment`].
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum NotificationAttachmentKind {
        /// Raster image attachment (PNG, JPEG, GIF, WebP).
        Image = 0,
        /// Audio attachment.
        Audio = 1,
        /// Video attachment.
        Video = 2,
    }

    /// Native remote push notification transport backed by this host.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PushTransportKind {
        /// Remote push is not supported or not configured on this host.
        None = 0,
        /// Apple Push Notification service (iOS / macOS / visionOS).
        Apns = 1,
        /// Firebase Cloud Messaging (Android opt-in `android-fcm` adapter).
        Fcm = 2,
        /// W3C Web Push (VAPID + Service Worker `PushManager`).
        WebPush = 3,
        /// Windows Push Notification Services (packaged MSIX apps).
        Wns = 4,
        /// Linux / Android UnifiedPush distributor.
        UnifiedPush = 5,
        /// Application-provided custom [`PushTransportKind`] implementation.
        Custom = 6,
    }

    /// Native OS surface backing live-updating notifications (`NotificationRequest::live`).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum LiveSurfaceKind {
        /// Live notifications are not supported on this host.
        None = 0,
        /// iOS ActivityKit (Lock Screen + Dynamic Island).
        ActivityKit = 1,
        /// Android 16+ promoted `Notification.ProgressStyle` Live Updates (API 24–35 ongoing progress fallback).
        AndroidLiveUpdate = 2,
        /// Windows 10/11 WinRT Toast with native `<progress>` data-binding updates.
        WinRtLiveToast = 3,
        /// macOS `UNUserNotificationCenter` silent in-place replaceable notification.
        UserNotification = 4,
        /// Linux `org.freedesktop.Notifications` D-Bus `replaces_id` + `value` progress hint.
        FreedesktopNotification = 5,
        /// Web Service Worker `showNotification` / `Notification` API silent `tag` replacement.
        WebNotification = 6,
    }

    /// Lifecycle phase of a live notification posted via [`NotificationRequest::live`].
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum LivePhase {
        /// Active ongoing live session (starts if new, updates silently in place if `id` is already active).
        Active = 0,
        /// Ended live session — marks non-ongoing and retains until dismissed or `dismiss_after_epoch_s`.
        Ended = 1,
    }

    /// What the current host supports; check before using a feature.
    #[repr(C)]
    #[nv_hybrid_struct(size = 20)]
    pub struct NotificationsCapabilities {
        /// Supports future scheduled notifications (delay / timestamp / calendar).
        #[offset(0)]
        pub supports_scheduling: bool,
        /// Supports repeating local schedules.
        #[offset(1)]
        pub supports_repeating_schedule: bool,
        /// Supports interactive action buttons on notifications.
        #[offset(2)]
        pub supports_action_buttons: bool,
        /// Supports inline text-reply actions.
        #[offset(3)]
        pub supports_inline_reply: bool,
        /// Supports custom user-configurable channels/categories (e.g. Android `NotificationChannel`).
        #[offset(4)]
        pub supports_channels: bool,
        /// Supports media/image attachments.
        #[offset(5)]
        pub supports_attachments: bool,
        /// Supports OS application icon badge counts.
        #[offset(6)]
        pub supports_app_badge: bool,
        /// Supports remote push device-token registration.
        #[offset(7)]
        pub supports_remote_push: bool,
        /// Supports silent / background data-only remote push wake-ups.
        #[offset(8)]
        pub supports_silent_push: bool,
        /// Supports configurable foreground presentation policy.
        #[offset(9)]
        pub supports_foreground_policy: bool,
        /// Uses a sandboxed desktop portal (e.g. Linux `org.freedesktop.portal.Notification`).
        #[offset(10)]
        pub supports_sandboxed_portal: bool,
        /// Maximum interactive actions rendered per notification by this host.
        #[offset(11)]
        pub max_actions: u8,
        /// Maximum media attachments rendered per notification by this host.
        #[offset(12)]
        pub max_attachments: u8,
        /// Active remote push transport on this host.
        #[offset(13)]
        pub push_transport: PushTransportKind,
        /// Native OS surface backing live-updating notifications on this host.
        #[offset(14)]
        pub live_surface: LiveSurfaceKind,
        /// OS currently allows promoted live surfaces (Android 16+ `canPostPromotedNotifications()`, iOS `areActivitiesEnabled`).
        #[offset(15)]
        pub supports_live_promoted: bool,
        /// Host renders a native progress track for live notifications.
        #[offset(16)]
        pub supports_live_progress: bool,
        /// Host renders a native live chronometer/countdown timer.
        #[offset(17)]
        pub supports_live_timer: bool,
        /// Reserved; always `0`.
        #[offset(18)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(19)]
        pub reserved1: u8,
    }

    /// How a notification is shown while the app is in the foreground.
    #[repr(C)]
    #[nv_hybrid_struct(size = 4)]
    pub struct ForegroundPresentation {
        /// Display banner / heads-up alert while the app is in the foreground.
        #[offset(0)]
        pub show_banner: bool,
        /// Play notification sound while the app is in the foreground (unless notification is `silent`).
        #[offset(1)]
        pub play_sound: bool,
        /// Update app icon badge while the app is in the foreground.
        #[offset(2)]
        pub update_badge: bool,
        /// Keep notification in the OS notification center / list while the app is in the foreground.
        #[offset(3)]
        pub add_to_list: bool,
    }

    /// Delivery trigger for a scheduled local notification.
    #[nv_hybrid_struct]
    pub struct NotificationTrigger {
        /// Trigger schedule kind.
        pub kind: NotificationTriggerKind,
        /// Delay in seconds (`DelaySeconds`) or Unix epoch milliseconds UTC (`UnixTimestampMs`).
        pub value_i64: i64,
        /// Local hour (`0..=23`) for `CalendarDaily` and `CalendarWeekly`.
        pub hour: u8,
        /// Local minute (`0..=59`) for `CalendarDaily` and `CalendarWeekly`.
        pub minute: u8,
        /// ISO weekday (`1` = Monday .. `7` = Sunday; `0` = unspecified) for `CalendarWeekly`.
        pub weekday: u8,
        /// Whether the schedule repeats after firing.
        pub repeats: bool,
        /// Prefer exact delivery timing when the OS distinguishes exact vs. inexact alarms (Android).
        pub exact: bool,
    }

    /// Interactive action button or inline text-reply field on a notification.
    #[nv_hybrid_struct]
    pub struct NotificationAction {
        /// Deterministic non-empty identifier returned in [`NotificationEventRecord::action_id`].
        pub id: String,
        /// Visible button label.
        pub label: String,
        /// Tap button vs. inline text reply.
        pub kind: NotificationActionKind,
        /// Marks the action as destructive (e.g. Apple red destructive style).
        pub destructive: bool,
        /// Brings the host application to the foreground when activated (`false` handles in background).
        pub foreground: bool,
        /// Optional placeholder text for `TextInput` actions.
        pub input_placeholder: Option<String>,
        /// Optional submit button label for `TextInput` actions.
        pub submit_label: Option<String>,
    }

    /// Local or remote media attachment displayed with a notification.
    #[nv_hybrid_struct]
    pub struct NotificationAttachment {
        /// Attachment URI (`file://`, `asset://`, or `https://`).
        pub uri: String,
        /// Media kind (`Image`, `Audio`, `Video`).
        pub kind: NotificationAttachmentKind,
        /// Optional MIME type hint (e.g. `"image/png"`).
        pub mime_type: Option<String>,
    }

    /// Bounded UTF-8 key-value metadata entry attached to a notification or remote push payload.
    #[nv_hybrid_struct]
    pub struct NotificationDataEntry {
        /// Non-empty metadata key.
        pub key: String,
        /// Metadata value.
        pub value: String,
    }

    /// One colored segment along a live progress track.
    #[nv_hybrid_struct]
    pub struct LiveProgressSegment {
        /// Relative segment length/weight.
        pub length: u32,
        /// Packed RGBA color (`0xRRGGBBAA`).
        pub color_rgba: u32,
    }

    /// One milestone marker along a live progress track.
    #[nv_hybrid_struct]
    pub struct LiveProgressMilestone {
        /// Normalized position along the track (`0.0..=1.0`).
        pub position: f32,
        /// Optional packed RGBA color (`0xRRGGBBAA`).
        pub color_rgba: Option<u32>,
    }

    /// Optional progress-track icons (platform-neutral URIs: `res://drawable/<name>`, app-confined `file://`).
    #[nv_hybrid_struct]
    pub struct LiveProgressIcons {
        /// Optional moving tracker icon URI.
        pub tracker: Option<String>,
        /// Optional track start icon URI.
        pub start: Option<String>,
        /// Optional track end icon URI.
        pub end: Option<String>,
    }

    /// Orthogonal progress state for a live notification.
    #[nv_hybrid_struct]
    pub struct LiveProgress {
        /// Normalized progress (`0.0..=1.0`); `None` renders an indeterminate progress bar.
        pub value: Option<f32>,
        /// Optional packed RGBA accent color (`0xRRGGBBAA`).
        pub accent_rgba: Option<u32>,
        /// Optional segmented progress track breakdown.
        pub segments: Vec<LiveProgressSegment>,
        /// Optional milestone markers along the progress track.
        pub milestones: Vec<LiveProgressMilestone>,
        /// Optional override for `ProgressStyle.setStyledByProgress` (`None` preserves OS default).
        pub fill_by_progress: Option<bool>,
        /// Optional tracker/start/end progress-track icons.
        pub icons: Option<LiveProgressIcons>,
    }

    /// Live chronometer or countdown timer attached to a live notification.
    #[nv_hybrid_struct]
    pub struct LiveTimer {
        /// Reference timestamp in Unix epoch milliseconds UTC.
        pub target_unix_ms: i64,
        /// `true` for countdown, `false` for elapsed count-up.
        pub count_down: bool,
    }

    /// Orthogonal live-session descriptor attached to [`NotificationRequest::live`].
    ///
    /// Re-posting with the same [`NotificationRequest::id`] and a non-decreasing `rev` updates
    /// the active live surface silently in place across iOS, macOS, Android, Windows, Linux, and Web.
    #[nv_hybrid_struct]
    pub struct LiveNotification {
        /// Lifecycle phase (`Active` vs `Ended`).
        pub phase: LivePhase,
        /// Monotonic revision number; stale updates (`rev < last_rev`) are ignored.
        pub rev: u64,
        /// Optional compact status-bar / Dynamic Island chip / Windows progress override label.
        pub compact_label: Option<String>,
        /// Optional progress bar, segmented track, milestones, and icons.
        pub progress: Option<LiveProgress>,
        /// Optional live countdown or elapsed timer.
        pub timer: Option<LiveTimer>,
        /// Optional UNIX epoch seconds after which the content is considered stale.
        pub stale_after_epoch_s: Option<i64>,
        /// Optional UNIX epoch seconds to auto-dismiss an `Ended` live notification.
        pub dismiss_after_epoch_s: Option<i64>,
        /// Optional logical activity kind for custom iOS ActivityKit scenes.
        pub kind: Option<String>,
        /// Optional compact custom state payload (`<= 2,400 B`) for custom iOS ActivityKit scenes.
        pub state_bytes: Vec<u8>,
    }

    /// Request to schedule or display a local OS notification.
    ///
    /// Supplying the same `id` replaces an active or pending notification with that identifier
    /// across all supported platforms.
    #[nv_hybrid_struct]
    pub struct NotificationRequest {
        /// Deterministic, non-empty identifier used for replacement and cancellation.
        pub id: String,
        /// Primary notification heading (non-empty).
        pub title: String,
        /// Main notification message text.
        pub body: String,
        /// Optional secondary heading (Apple subtitle / desktop prefix / Android subText).
        pub subtitle: Option<String>,
        /// Optional grouping / thread / replacement tag.
        pub tag: Option<String>,
        /// Optional custom channel identifier created via [`NotificationsSpec::upsert_channel`].
        pub channel_id: Option<String>,
        /// Relative urgency hint (`Low`, `Normal`, `Critical`).
        pub urgency: NotificationUrgency,
        /// Suppresses notification sound when `true`.
        pub silent: bool,
        /// Optional application icon badge number to display alongside this notification.
        pub badge: Option<u32>,
        /// Optional deep-link URI routed into `nativeview-router` when the notification is tapped.
        pub url: Option<String>,
        /// Optional delivery schedule trigger (`None` delivers immediately).
        pub trigger: Option<NotificationTrigger>,
        /// Optional bounded list of interactive actions (up to `MAX_NOTIFICATION_ACTIONS`).
        pub actions: Vec<NotificationAction>,
        /// Optional bounded list of media attachments (up to `MAX_NOTIFICATION_ATTACHMENTS`).
        pub attachments: Vec<NotificationAttachment>,
        /// Optional bounded key-value application metadata returned on click/reply.
        pub data: Vec<NotificationDataEntry>,
        /// Optional live-session descriptor enabling silent in-place live updates across all platforms.
        pub live: Option<LiveNotification>,
    }

    /// Custom user-configurable notification channel descriptor (Android `NotificationChannel` / desktop category).
    #[nv_hybrid_struct]
    pub struct NotificationChannelSpec {
        /// Deterministic channel identifier referenced by [`NotificationRequest::channel_id`].
        pub id: String,
        /// User-visible channel name shown in OS notification settings.
        pub name: String,
        /// Optional user-visible description shown in OS notification settings.
        pub description: Option<String>,
        /// Default urgency / importance level for notifications posted to this channel.
        pub urgency: NotificationUrgency,
        /// Disables channel sound when `true`.
        pub silent: bool,
        /// Enables device vibration for this channel where supported.
        pub vibration: bool,
        /// Allows notifications in this channel to contribute to app icon badges.
        pub show_badge: bool,
        /// Optional logical channel group identifier.
        pub group_id: Option<String>,
    }

    /// Summary of one pending scheduled notification returned by [`NotificationsSpec::list_pending`].
    #[nv_hybrid_struct]
    pub struct PendingNotificationInfo {
        /// Deterministic notification identifier.
        pub id: String,
        /// Notification title.
        pub title: String,
        /// Optional custom channel identifier.
        pub channel_id: Option<String>,
        /// Next scheduled delivery timestamp in Unix epoch milliseconds UTC, when known.
        pub next_fire_unix_ms: Option<i64>,
        /// Whether this scheduled notification repeats.
        pub repeats: bool,
    }

    /// One interaction event returned by [`NotificationsSpec::poll_events`] or pushed via `clicked`.
    #[nv_hybrid_struct]
    pub struct NotificationEventRecord {
        /// Whether the notification was clicked, dismissed, or replied to.
        pub kind: NotificationEventKind,
        /// Deterministic identifier of the notification that produced the event.
        pub id: String,
        /// Deterministic action identifier when an action button or inline reply was activated.
        pub action_id: Option<String>,
        /// Zero-based index into `actions` when an action was activated (`None` for body clicks or dismissals).
        pub action_index: Option<u32>,
        /// User-entered reply text when `kind == NotificationEventKind::Replied`.
        pub reply_text: Option<String>,
        /// Deep-link URI attached to the notification, if any.
        pub url: Option<String>,
        /// Application key-value metadata carried by the notification.
        pub data: Vec<NotificationDataEntry>,
        /// `true` when the notification originated from a remote push payload.
        pub is_remote: bool,
        /// `true` when the interaction brought the app to the foreground: body clicks and actions
        /// with [`NotificationAction::foreground`]. `false` for dismissals and background actions or
        /// inline replies handled without opening the app (`nativeview-router` skips navigation).
        pub foreground: bool,
    }

    /// Configuration passed to [`NotificationsSpec::register_push`].
    #[nv_hybrid_struct]
    pub struct PushRegisterConfig {
        /// Base64url-encoded VAPID application server public key (Web Push).
        pub vapid_public_key: Option<String>,
        /// Service Worker script URL path (Web Push, e.g. `"/nv-notifications-sw.js"`).
        pub service_worker_path: Option<String>,
        /// Requests quiet provisional authorization on Apple platforms when `true`.
        pub request_provisional: bool,
    }

    /// Active remote push device registration returned by [`NotificationsSpec::register_push`].
    #[nv_hybrid_struct]
    pub struct PushRegistration {
        /// Active push transport.
        pub transport: PushTransportKind,
        /// Device token (APNs hex / FCM token) or push endpoint URL (Web Push / WNS / UnifiedPush).
        pub token: String,
        /// Base64url `p256dh` client public key (Web Push only).
        pub web_push_p256dh: Option<String>,
        /// Base64url `auth` shared secret (Web Push only).
        pub web_push_auth: Option<String>,
        /// `true` when registered against an APNs sandbox environment.
        pub sandbox: bool,
    }

    /// One inbound remote push payload received while foregrounded or woken in the background.
    #[nv_hybrid_struct]
    pub struct PushMessageRecord {
        /// Push message identifier (or generated fallback id).
        pub id: String,
        /// Optional alert title from the remote payload.
        pub title: Option<String>,
        /// Optional alert body from the remote payload.
        pub body: Option<String>,
        /// Optional deep-link URI extracted from the remote payload.
        pub url: Option<String>,
        /// `true` for silent / background data-only pushes (`content-available: 1` / FCM data-only).
        pub silent: bool,
        /// Key-value payload entries extracted from the push message.
        pub data: Vec<NotificationDataEntry>,
        /// Reception timestamp in Unix epoch milliseconds UTC.
        pub received_unix_ms: i64,
    }

    /// Native OS notifications host capability.
    #[nv_hybrid_module(
        name = "Notifications",
        binding = "direct",
        impl = "host",
        interface_id = 0x0015,
        contract = "crate::NotificationsRules"
    )]
    pub trait NotificationsSpec {
        /// Returns which notification features this host supports.
        fn capabilities(&self) -> Result<NotificationsCapabilities, NvModStatus>;
        /// Queries the current OS notification permission state without prompting the user.
        fn check_permission(&self) -> Result<NotificationPermission, NvModStatus>;
        /// Prompts the user for notification permission when supported, returning the resulting state.
        async fn request_permission(&self) -> Result<NotificationPermission, NvModStatus>;
        /// Schedules or immediately displays a notification (replacing any existing notification with the same `id`).
        fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus>;
        /// Cancels/dismisses the pending or delivered notification identified by `id`.
        fn cancel_notification(&self, id: String) -> Result<(), NvModStatus>;
        /// Cancels/dismisses all pending, delivered, and live notifications owned by this
        /// notifications module, leaving sibling modules (such as `nativeview-widgets` Live
        /// Activities / Android Live Updates) and unrelated package notifications intact.
        fn cancel_all(&self) -> Result<(), NvModStatus>;
        /// Explicitly cancels/dismisses all notifications across the entire application
        /// package/bundle.
        ///
        /// On Android this calls `NotificationManager.cancelAll()` (removing notifications from
        /// sibling modules such as `nativeview-widgets` Live Updates and any other package
        /// notifications) and clears pending schedules and live notification tracking. On Apple
        /// this clears `UNUserNotificationCenter` pending/delivered items and
        /// `nativeview-notifications` Live Activities (`nativeview-widgets` ActivityKit Live
        /// Activities use a distinct `ActivityAttributes` type and are ended via `WidgetsHost`).
        /// On desktop and web this behaves identically to `cancel_all`.
        fn cancel_all_package(&self) -> Result<(), NvModStatus>;
        /// Lists currently scheduled pending local notifications.
        fn list_pending(&self) -> Result<Vec<PendingNotificationInfo>, NvModStatus>;
        /// Lists identifiers of currently delivered notifications visible in the OS notification tray.
        fn list_delivered(&self) -> Result<Vec<String>, NvModStatus>;
        /// Creates or updates a user-configurable notification channel/category.
        fn upsert_channel(&self, channel: NotificationChannelSpec) -> Result<(), NvModStatus>;
        /// Deletes a previously created custom notification channel by `channel_id`.
        fn delete_channel(&self, channel_id: String) -> Result<(), NvModStatus>;
        /// Sets or clears (`None` / `Some(0)`) the OS application icon badge count.
        fn set_badge_count(&self, count: Option<u32>) -> Result<(), NvModStatus>;
        /// Configures how notifications are presented while this application is in the foreground.
        fn set_foreground_presentation(
            &self,
            policy: ForegroundPresentation,
        ) -> Result<(), NvModStatus>;
        /// Registers this device for remote push notifications and returns the active registration.
        async fn register_push(
            &self,
            config: PushRegisterConfig,
        ) -> Result<PushRegistration, NvModStatus>;
        /// Unregisters this device from remote push notifications.
        async fn unregister_push(&self) -> Result<(), NvModStatus>;
        /// Returns the cached active remote push registration, if registered.
        fn current_push_registration(&self) -> Result<Option<PushRegistration>, NvModStatus>;
        /// Atomically drains queued click, reply, and dismiss events in FIFO order.
        fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus>;
        /// Atomically drains queued inbound remote push messages in FIFO order.
        fn poll_push_messages(&self) -> Result<Vec<PushMessageRecord>, NvModStatus>;

        /// Push event fired when the user clicks a notification, taps an action, or submits an inline reply.
        #[event]
        fn clicked(&self, event: NotificationEventRecord);
        /// Push event fired when the user dismisses a notification.
        #[event]
        fn dismissed(&self, id: String);
        /// Retained push event fired when the device's remote push token is registered or rotated.
        #[event(retained)]
        fn push_token_changed(&self, registration: PushRegistration);
        /// Push event fired when a foreground or silent background remote push payload arrives.
        #[event]
        fn push_received(&self, message: PushMessageRecord);
        /// Push event fired when iOS ActivityKit issues or rotates a per-session APNs push token.
        #[event]
        fn live_push_token(&self, id: String, token_hex: String);
        /// Retained push event fired when iOS 17.2+ ActivityKit issues or rotates a push-to-start token.
        #[event(retained)]
        fn live_push_to_start_token(&self, token_hex: String);
    }
}
pub use ffi::*;
