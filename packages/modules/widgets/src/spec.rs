//! App-side Direct-FFI specification for `WidgetsHost`.
//!
//! Strictly `impl = "host"` so Main Apps link the OS widget control plane (`WidgetCenter`,
//! `AppWidgetManager`, `WidgetManager`, ActivityKit) while stateless OS widget extensions
//! link only the lean `include/nv/widgets/scene.h` provider ABI.

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "widgets")]
pub mod ffi {
    /// Dismissal timing policy when ending a Live Activity.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum LiveActivityDismissalPolicy {
        /// Platform default (remains on Lock Screen for up to ~4 hours).
        Default = 0,
        /// Remove from Lock Screen / Dynamic Island immediately.
        Immediate = 1,
        /// Remove at or after `dismiss_after_epoch_s`.
        AfterDate = 2,
    }

    /// Metadata for one installed OS widget instance reported by the host.
    #[nv_hybrid_struct]
    pub struct ActiveWidgetInfo {
        /// Registered widget kind identifier (e.g. `"todos"`).
        pub kind: String,
        /// Discriminant matching `WidgetFamily`.
        pub family: u8,
        /// Platform-assigned instance identifier (e.g. Android `appWidgetId` or Windows widget id).
        pub instance_id: String,
        /// Optional v1 configuration entity id selected by the user.
        pub config_id: Option<String>,
    }

    /// One colored progress segment for OS surfaces supporting segmented Live Updates (Android 16+).
    #[nv_hybrid_struct]
    pub struct LiveActivitySegment {
        /// Relative segment length/weight.
        pub length: u32,
        /// Packed RGBA color (`0xRRGGBBAA`).
        pub color_rgba: u32,
    }

    /// One milestone point along a Live Update progress track (Android 16+ `Notification.ProgressStyle.Point`).
    #[nv_hybrid_struct]
    pub struct LiveActivityPoint {
        /// Normalized position along the progress track (`0.0..=1.0`).
        pub position: f32,
        /// Optional packed RGBA color (`0xRRGGBBAA`) for the milestone marker.
        pub color_rgba: Option<u32>,
    }

    /// Live chronometer or countdown timer rendered alongside a Live Activity / Live Update.
    #[nv_hybrid_struct]
    pub struct LiveActivityTimer {
        /// Reference timestamp in Unix epoch milliseconds UTC (`Notification.Builder.setWhen`).
        pub target_unix_ms: i64,
        /// `true` for a countdown timer (`setChronometerCountDown(true)`), `false` for elapsed count-up.
        pub count_down: bool,
    }

    /// Interactive action button rendered on a Live Activity / Live Update notification.
    #[nv_hybrid_struct]
    pub struct LiveActivityAction {
        /// Deterministic non-empty action identifier returned in `live_activity_action`.
        pub id: String,
        /// Visible button label.
        pub label: String,
        /// Optional deep-link URI opened when the action is tapped.
        pub url: Option<String>,
        /// Brings the app to the foreground when activated (`false` dispatches in the background).
        pub foreground: bool,
    }

    /// Host capability & runtime status for OS Live Activities / Live Updates.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct LiveActivityCapabilities {
        /// Host OS supports Live Activities / Live Updates (iOS ActivityKit, Android Live Updates).
        #[offset(0)]
        pub supported: bool,
        /// User / OS currently allows posting Live Activities (`areActivitiesEnabled` / notifications enabled).
        #[offset(1)]
        pub enabled: bool,
        /// OS currently allows promoted status-bar / always-on-display Live Updates (Android 16+ `canPostPromotedNotifications()`, `enabled` on iOS).
        #[offset(2)]
        pub promoted_enabled: bool,
        /// Host supports segmented `Notification.ProgressStyle` and milestone points (Android 16+).
        #[offset(3)]
        pub supports_progress_style: bool,
        /// Host supports remote push updates for Live Activities.
        #[offset(4)]
        pub supports_remote_push: bool,
        /// Reserved; always `0`.
        #[offset(5)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(6)]
        pub reserved1: u8,
        /// Reserved; always `0`.
        #[offset(7)]
        pub reserved2: u8,
    }

    /// Summary of one currently active Live Activity / Live Update tracked by the host.
    #[nv_hybrid_struct]
    pub struct ActiveLiveActivityInfo {
        /// Host-assigned activity identifier returned by `start_live_activity`.
        pub activity_id: String,
        /// Logical Live Activity kind.
        pub kind: String,
        /// Latest applied monotonic content revision.
        pub rev: u64,
        /// Whether the OS currently marks this Live Activity as promoted (`hasPromotableCharacteristics()` on Android 16+, `true` on iOS).
        pub is_promoted: bool,
    }

    /// Semantic summary for OS surfaces rendering Live Activities from structured fields
    /// (e.g. Android 16+ Live Updates `Notification.ProgressStyle`).
    #[nv_hybrid_struct]
    pub struct LiveActivitySummary {
        /// Primary headline text.
        pub title: String,
        /// Optional secondary subtitle text.
        pub subtitle: Option<String>,
        /// Optional compact status-bar chip text.
        pub short_critical_text: Option<String>,
        /// Optional normalized progress (`0.0..=1.0`).
        pub progress: Option<f32>,
        /// Optional packed RGBA accent color.
        pub accent_rgba: Option<u32>,
        /// Optional segmented progress track breakdown.
        pub segments: Vec<LiveActivitySegment>,
        /// Optional milestone points along the progress track (Android 16+ `ProgressStyle.Point`).
        pub points: Vec<LiveActivityPoint>,
        /// Optional override for `ProgressStyle.setStyledByProgress` (`None` preserves OS default `true`).
        pub styled_by_progress: Option<bool>,
        /// Optional tracker icon URI (`res://drawable/<name>`, `file://...`, or `android.resource://...`).
        pub tracker_icon_uri: Option<String>,
        /// Optional start icon URI for the progress track.
        pub start_icon_uri: Option<String>,
        /// Optional end icon URI for the progress track.
        pub end_icon_uri: Option<String>,
        /// Optional live chronometer or countdown timer.
        pub timer: Option<LiveActivityTimer>,
        /// Optional deep-link URI opened when tapping the Live Update notification body.
        pub url: Option<String>,
        /// Optional interactive action buttons (capped at `MAX_LIVE_ACTIVITY_ACTIONS`).
        pub actions: Vec<LiveActivityAction>,
    }

    /// Parameters for starting a new Live Activity (`state_bytes.len() <= 2400`).
    #[nv_hybrid_struct]
    pub struct LiveActivityStartRequest {
        /// Logical Live Activity kind (switched inside `NvLiveActivityAttributes`).
        pub kind: String,
        /// Application-chosen stable instance identifier.
        pub instance_id: String,
        /// Monotonic content revision number.
        pub rev: u64,
        /// Compact domain state payload (MUST be `<= 2,400 B`).
        pub state_bytes: Vec<u8>,
        /// Optional UNIX epoch seconds after which the content is marked stale.
        pub stale_date_epoch_s: Option<i64>,
        /// Relative priority hint (`0.0..=100.0`).
        pub relevance_score: f64,
        /// Optional structured summary for native Live Update surfaces (e.g. Android 16+).
        pub summary: Option<LiveActivitySummary>,
    }

    /// Parameters for updating an active Live Activity (`state_bytes.len() <= 2400`).
    #[nv_hybrid_struct]
    pub struct LiveActivityUpdateRequest {
        /// Host-assigned activity identifier returned by `start_live_activity`.
        pub activity_id: String,
        /// Monotonic content revision number.
        pub rev: u64,
        /// Compact domain state payload (MUST be `<= 2,400 B`).
        pub state_bytes: Vec<u8>,
        /// Optional UNIX epoch seconds after which the content is marked stale.
        pub stale_date_epoch_s: Option<i64>,
        /// Relative priority hint (`0.0..=100.0`).
        pub relevance_score: f64,
        /// Optional structured summary for native Live Update surfaces (e.g. Android 16+).
        pub summary: Option<LiveActivitySummary>,
    }

    /// Parameters for ending an active Live Activity (`final_state_bytes.len() <= 2400`).
    #[nv_hybrid_struct]
    pub struct LiveActivityEndRequest {
        /// Host-assigned activity identifier returned by `start_live_activity`.
        pub activity_id: String,
        /// Final monotonic content revision number.
        pub final_rev: u64,
        /// Final compact domain state payload (MUST be `<= 2,400 B`).
        pub final_state_bytes: Vec<u8>,
        /// Dismissal policy controlling Lock Screen retention.
        pub dismissal_policy: LiveActivityDismissalPolicy,
        /// UNIX epoch seconds used when `dismissal_policy == AfterDate`.
        pub dismiss_after_epoch_s: Option<i64>,
        /// Optional structured final summary for native Live Update surfaces (e.g. Android 16+).
        pub summary: Option<LiveActivitySummary>,
    }

    /// App-side OS widget & Live Activity host capability.
    #[nv_hybrid_module(
        name = "WidgetsHost",
        binding = "direct",
        impl = "host",
        interface_id = 0x001D
    )]
    pub trait WidgetsHostSpec {
        /// Requests the OS to reload timelines for one widget `kind`, or all kinds when `None`.
        fn reload_timelines(&self, kind: Option<String>) -> Result<(), NvModStatus>;
        /// Enumerates currently pinned/configured widget instances on this device.
        fn active_widgets(&self) -> Result<Vec<ActiveWidgetInfo>, NvModStatus>;
        /// Returns the absolute path to the OS shared container holding `widget-state.nv` + `outbox/`.
        fn shared_container_dir(&self) -> Result<String, NvModStatus>;
        /// Starts a new Live Activity and returns the host-assigned `activity_id`.
        fn start_live_activity(
            &self,
            req: LiveActivityStartRequest,
        ) -> Result<String, NvModStatus>;
        /// Updates an existing Live Activity's content state.
        fn update_live_activity(&self, req: LiveActivityUpdateRequest) -> Result<(), NvModStatus>;
        /// Ends an existing Live Activity with a final content state and dismissal policy.
        fn end_live_activity(&self, req: LiveActivityEndRequest) -> Result<(), NvModStatus>;
        /// Queries host support and current OS permission/promotion status for Live Activities.
        fn live_activity_capabilities(&self) -> Result<LiveActivityCapabilities, NvModStatus>;
        /// Enumerates currently active Live Activities / Live Updates tracked by the host.
        fn active_live_activities(&self) -> Result<Vec<ActiveLiveActivityInfo>, NvModStatus>;

        /// Fired when the set of pinned/configured widgets changes on the device.
        #[event]
        fn widgets_changed(&self);
        /// Fired when ActivityKit issues or rotates a per-activity APNs push token.
        #[event]
        fn live_activity_push_token(&self, activity_id: String, token_hex: String);
        /// Fired when ActivityKit issues or rotates an iOS 17.2+ push-to-start APNs token.
        #[event]
        fn live_activity_push_to_start_token(&self, token_hex: String);
        /// Fired when the user taps an action button on a Live Activity / Live Update notification.
        #[event]
        fn live_activity_action(
            &self,
            activity_id: String,
            action_id: String,
            url: Option<String>,
        );
    }
}

pub use ffi::*;
