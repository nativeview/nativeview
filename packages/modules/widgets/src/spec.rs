//! App-side Direct-FFI specification for `WidgetsHost` (`interface_id = 0x001D`).
//!
//! Strictly `impl = "host"` so Main Apps link the OS widget control plane (`WidgetCenter`,
//! `AppWidgetManager`, `WidgetManager`, ActivityKit) while stateless OS widget extensions
//! link only the lean `include/nve_widgets_scene.h` provider ABI.

#[nve_hybrid_macros::nve_hybrid_spec(namespace = "widgets")]
pub mod ffi {
    /// Dismissal timing policy when ending a Live Activity.
    #[repr(u8)]
    #[nve_hybrid_enum]
    pub enum LiveActivityDismissalPolicy {
        /// Platform default (remains on Lock Screen for up to ~4 hours).
        Default = 0,
        /// Remove from Lock Screen / Dynamic Island immediately.
        Immediate = 1,
        /// Remove at or after `dismiss_after_epoch_s`.
        AfterDate = 2,
    }

    /// Metadata for one installed OS widget instance reported by the host.
    #[nve_hybrid_struct]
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

    /// Parameters for starting a new Live Activity (`state_bytes.len() <= 2400`).
    #[nve_hybrid_struct]
    pub struct LiveActivityStartRequest {
        /// Logical Live Activity kind (switched inside `NveLiveActivityAttributes`).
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
    }

    /// Parameters for updating an active Live Activity (`state_bytes.len() <= 2400`).
    #[nve_hybrid_struct]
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
    }

    /// Parameters for ending an active Live Activity (`final_state_bytes.len() <= 2400`).
    #[nve_hybrid_struct]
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
    }

    /// App-side OS widget & Live Activity host capability (`interface_id = 0x001D`).
    #[nve_hybrid_module(
        name = "WidgetsHost",
        binding = "direct",
        impl = "host",
        interface_id = 0x001D
    )]
    pub trait WidgetsHostSpec {
        /// Requests the OS to reload timelines for one widget `kind`, or all kinds when `None`.
        fn reload_timelines(&self, kind: Option<String>) -> Result<(), NveModStatus>;
        /// Enumerates currently pinned/configured widget instances on this device.
        fn active_widgets(&self) -> Result<Vec<ActiveWidgetInfo>, NveModStatus>;
        /// Returns the absolute path to the OS shared container holding `widget-state.nve` + `outbox/`.
        fn shared_container_dir(&self) -> Result<String, NveModStatus>;
        /// Starts a new Live Activity and returns the host-assigned `activity_id`.
        fn start_live_activity(
            &self,
            req: LiveActivityStartRequest,
        ) -> Result<String, NveModStatus>;
        /// Updates an existing Live Activity's content state.
        fn update_live_activity(&self, req: LiveActivityUpdateRequest) -> Result<(), NveModStatus>;
        /// Ends an existing Live Activity with a final content state and dismissal policy.
        fn end_live_activity(&self, req: LiveActivityEndRequest) -> Result<(), NveModStatus>;

        /// Fired when the set of pinned/configured widgets changes on the device.
        #[event]
        fn widgets_changed(&self);
        /// Fired when ActivityKit issues or rotates a per-activity APNs push token.
        #[event]
        fn live_activity_push_token(&self, activity_id: String, token_hex: String);
        /// Fired when ActivityKit issues or rotates an iOS 17.2+ push-to-start APNs token.
        #[event]
        fn live_activity_push_to_start_token(&self, token_hex: String);
    }
}

pub use ffi::*;
