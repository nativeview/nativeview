#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "app_lifecycle")]
pub mod ffi {
    /// Coarse process lifecycle state reported by the host OS or browser.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AppState {
        /// Foreground and focused, receiving user input.
        Active = 1,
        /// Visible or transitioning without active input focus (for example app switcher,
        /// Control Center, or an unfocused desktop window).
        Inactive = 2,
        /// Hidden or backgrounded (`visibilityState == "hidden"`, iOS `didEnterBackground`,
        /// Android `ProcessLifecycleOwner` `ON_STOP`).
        Background = 3,
        /// Frozen or suspended (`pagehide` with `persisted == true`, browser `freeze`, OS sleep).
        Suspended = 4,
        /// Terminating or detached with no live UI scene (`pagehide` with `persisted == false`).
        Detached = 5,
    }

    /// Document or surface visibility state aligned with the Page Visibility API.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum VisibilityState {
        /// Content is at least partially visible to the user.
        Visible = 1,
        /// Content is hidden (background tab, minimized/occluded, or backgrounded app).
        Hidden = 2,
    }

    /// Page or scene show/hide transition kind (`pageshow` / `pagehide` on Web, foreground/background
    /// lifecycle boundaries on native hosts).
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum PageTransitionKind {
        /// Page or app scene became shown (initial show or restored from bfcache/background).
        PageShow = 1,
        /// Page or app scene is being hidden or unloaded (entering bfcache or terminating).
        PageHide = 2,
    }

    /// Class of OS-scheduled background work.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum BackgroundTaskKind {
        /// Short periodic or deferred refresh (`BGAppRefreshTaskRequest` / `WorkManager` refresh).
        AppRefresh = 1,
        /// Longer maintenance or sync job (`BGProcessingTaskRequest` / constrained `WorkManager`).
        Processing = 2,
    }

    /// Completion status reported back to the OS for an active background task execution.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum BackgroundTaskOutcome {
        /// Work succeeded (`setTaskCompleted(success: true)` / `Result.success()`).
        Completed = 1,
        /// Work should be retried later (`Result.retry()`).
        Retry = 2,
        /// OS expired the background execution window before completion.
        Expired = 3,
        /// Work failed permanently (`setTaskCompleted(success: false)` / `Result.failure()`).
        Failed = 4,
    }

    /// Feature matrix supported by the active platform host.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct LifecycleCapabilities {
        /// `true` if foreground/background and visibility transitions are reported.
        #[offset(0)]
        pub supports_visibility: bool,
        /// `true` if `pagehide`/`pageshow` transitions are emitted.
        #[offset(1)]
        pub supports_page_transition: bool,
        /// `true` if unsaved-work unload/quit guards have a live OS or browser effect.
        #[offset(2)]
        pub supports_before_unload: bool,
        /// `true` if OS background task scheduling (`BGTaskScheduler` / `WorkManager`) is active.
        #[offset(3)]
        pub supports_background_tasks: bool,
        /// `true` if the host can freeze and restore pages from back/forward cache (`persisted`).
        #[offset(4)]
        pub supports_bfcache: bool,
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

    /// Current cached lifecycle snapshot.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct LifecycleSnapshot {
        /// Current coarse app state (`Active`, `Inactive`, `Background`, `Suspended`, `Detached`).
        #[offset(0)]
        pub state: AppState,
        /// Current visibility (`Visible` or `Hidden`).
        #[offset(1)]
        pub visibility: VisibilityState,
        /// `true` when the latest `pageshow`/`pagehide` involved bfcache or frozen persistence.
        #[offset(2)]
        pub persisted: bool,
        /// `true` when at least one unsaved-work unload guard is registered.
        #[offset(3)]
        pub has_unload_guard: bool,
        /// Number of currently active unsaved-work unload guards.
        #[offset(4)]
        pub active_guard_count: u32,
    }

    /// Payload for `pagehide` and `pageshow` transitions.
    #[repr(C)]
    #[nv_hybrid_struct(size = 4)]
    pub struct PageTransitionEvent {
        /// Whether the page/app was shown or hidden.
        #[offset(0)]
        pub kind: PageTransitionKind,
        /// `true` if restored from or entering the browser back/forward cache (`event.persisted`).
        #[offset(1)]
        pub persisted: bool,
        /// Reserved; always `0`.
        #[offset(2)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(3)]
        pub reserved1: u8,
    }

    /// Request to schedule an OS background task.
    #[nv_hybrid_struct]
    pub struct BackgroundTaskRequest {
        /// Stable identifier (reverse-DNS recommended, e.g. `"com.example.app.sync"`).
        pub task_id: String,
        /// Task category (`AppRefresh` or `Processing`).
        pub kind: BackgroundTaskKind,
        /// Minimum delay in seconds before the OS should run the task (`0` for earliest eligible).
        pub earliest_begin_delay_secs: u32,
        /// Repeat interval in seconds (`0` for one-shot; otherwise at least `900` seconds).
        pub periodic_interval_secs: u32,
        /// Require network connectivity before running.
        pub requires_network: bool,
        /// Require external power / charging before running.
        pub requires_charging: bool,
    }

    /// Notification emitted when the OS launches or expires a scheduled background task.
    #[nv_hybrid_struct]
    pub struct BackgroundTaskEvent {
        /// Identifier of the scheduled background task.
        pub task_id: String,
        /// Monotonic execution handle passed to `complete_background_task`.
        pub execution_id: u64,
        /// Task category.
        pub kind: BackgroundTaskKind,
        /// `false` when execution starts; `true` when the OS signals imminent expiration.
        pub expiring: bool,
    }

    /// App lifecycle, visibility, bfcache page transition, unload guard, and background task host.
    #[nv_hybrid_module(
        name = "AppLifecycle",
        binding = "direct",
        impl = "host",
        contract = "crate::AppLifecycleRules"
    )]
    pub trait AppLifecycleSpec {
        /// Reports which lifecycle and background-task capabilities this platform supports.
        fn capabilities(&self) -> Result<LifecycleCapabilities, NvModStatus>;
        /// Reads the cached lifecycle snapshot without allocating.
        fn state(&self) -> Result<LifecycleSnapshot, NvModStatus>;
        /// Registers an unsaved-work unload guard (`beforeunload` on Web, quit/shutdown veto hint
        /// on desktop) and returns a unique non-zero guard identifier.
        fn register_unload_guard(&self, reason: String) -> Result<u64, NvModStatus>;
        /// Removes a previously registered unload guard. Returns `true` if removed, `false` if
        /// already unregistered.
        fn unregister_unload_guard(&self, guard_id: u64) -> Result<bool, NvModStatus>;
        /// Schedules an OS background task. Returns `true` when scheduled or `false` as a
        /// capability-reported no-op on platforms where `supports_background_tasks` is false.
        fn schedule_background_task(
            &self,
            request: BackgroundTaskRequest,
        ) -> Result<bool, NvModStatus>;
        /// Cancels a scheduled background task by identifier. Returns `false` when unsupported
        /// or not scheduled.
        fn cancel_background_task(&self, task_id: String) -> Result<bool, NvModStatus>;
        /// Cancels all pending scheduled background tasks.
        fn cancel_all_background_tasks(&self) -> Result<(), NvModStatus>;
        /// Reports completion of an active background task execution back to the OS scheduler.
        fn complete_background_task(
            &self,
            execution_id: u64,
            outcome: BackgroundTaskOutcome,
        ) -> Result<(), NvModStatus>;

        /// Retained foreground/background/visibility/guard state snapshot.
        #[event(retained)]
        fn state_changed(&self, snapshot: LifecycleSnapshot);
        /// Page show/hide transition carrying the bfcache `persisted` flag.
        #[event]
        fn page_transition(&self, transition: PageTransitionEvent);
        /// Background task launch or expiration notification from the OS scheduler.
        #[event]
        fn background_task(&self, event: BackgroundTaskEvent);
    }
}
pub use ffi::*;
