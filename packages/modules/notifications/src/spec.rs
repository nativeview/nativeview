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
    }

    /// Request to schedule or display a local OS notification.
    ///
    /// Supplying the same `id` replaces an active notification with that identifier across all
    /// supported platforms.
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
        /// Relative urgency hint (`Low`, `Normal`, `Critical`).
        pub urgency: NotificationUrgency,
        /// Suppresses notification sound when `true`.
        pub silent: bool,
        /// Optional bounded list of action button labels (up to 4).
        pub action_labels: Vec<String>,
    }

    /// One interaction event returned by [`NotificationsSpec::poll_events`].
    #[nv_hybrid_struct]
    pub struct NotificationEventRecord {
        /// Whether the notification was clicked or dismissed.
        pub kind: NotificationEventKind,
        /// Deterministic identifier of the notification that produced the event.
        pub id: String,
        /// Zero-based index into `action_labels` when an action button was activated (`None` for body clicks or dismissals).
        pub action_index: Option<u32>,
    }

    /// Native OS notifications host capability (`interface_id = 0x0015`).
    #[nv_hybrid_module(
        name = "Notifications",
        binding = "direct",
        impl = "host",
        interface_id = 0x0015,
        contract = "crate::NotificationsRules"
    )]
    pub trait NotificationsSpec {
        /// Queries the current OS notification permission state without prompting the user.
        fn check_permission(&self) -> Result<NotificationPermission, NvModStatus>;
        /// Prompts the user for notification permission when supported, returning the resulting state.
        async fn request_permission(&self) -> Result<NotificationPermission, NvModStatus>;
        /// Schedules or immediately displays a notification (replacing any existing notification with the same `id`).
        fn schedule_or_show(&self, request: NotificationRequest) -> Result<(), NvModStatus>;
        /// Cancels/dismisses the pending or delivered notification identified by `id`.
        fn cancel_notification(&self, id: String) -> Result<(), NvModStatus>;
        /// Cancels/dismisses all pending and delivered notifications belonging to this app.
        fn cancel_all(&self) -> Result<(), NvModStatus>;
        /// Atomically drains queued click and dismiss events in FIFO order.
        fn poll_events(&self) -> Result<Vec<NotificationEventRecord>, NvModStatus>;

        /// Push event fired when the user clicks a notification or one of its action buttons.
        #[event]
        fn clicked(&self, id: String, action_index: Option<u32>);
        /// Push event fired when the user dismisses a notification.
        #[event]
        fn dismissed(&self, id: String);
    }
}
pub use ffi::*;
