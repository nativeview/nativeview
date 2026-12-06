#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "app_scene")]
pub mod ffi {
    /// Process presence in OS app switchers, Dock, taskbar, and 0-window lifetime.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AppPresence {
        /// Normal foreground app (Dock/taskbar/app-switcher entry; standard primary scene).
        Standard = 1,
        /// Resident background/status-bar app (no Dock/taskbar icon; stays alive at 0 visible scenes).
        Accessory = 2,
        /// Starts as Accessory; promotes to Standard while any Primary/Secondary scene is open,
        /// and returns to Accessory once only Headless/AnchoredFlyout scenes remain.
        Adaptive = 3,
    }

    /// Semantic role of a host-managed scene/surface across desktop, mobile, tablet, spatial, and web.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceRole {
        /// Main app window / root mobile scene.
        Primary = 1,
        /// Independent secondary window / iPadOS Stage Manager scene / Android adjacent activity / Web popup.
        Secondary = 2,
        /// Floating HUD / Spotlight-like utility panel / visionOS floating panel.
        FloatingPanel = 3,
        /// Always-on-top Picture-in-Picture scene (Web Document PiP, iOS/Android PiP, desktop floating PiP).
        PictureInPicture = 4,
        /// Anchored popover/flyout (desktop tray popover, iPadOS popover, visionOS ornament, Web extension popup).
        AnchoredFlyout = 5,
        /// Parent-owned modal sheet (macOS sheet, iOS UISheetPresentationController, Android bottom sheet).
        Sheet = 6,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutAnchorKind {
        None = 0,
        /// Opaque `tray_id` / extension action item resolved host-side against `DesktopMenu` or browser action.
        StatusItem = 1,
        /// Logical rect inside an existing parent `surface_id` (desktop, iPadOS popover, Web).
        SurfaceRect = 2,
        /// Top-left logical screen rect (best-effort on Wayland).
        ScreenRect = 3,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutEdge {
        Auto = 0,
        Top = 1,
        Bottom = 2,
        Left = 3,
        Right = 4,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutChrome {
        /// Borderless floating panel (macOS `NSPanel` / Win32 DWM-rounded `WS_POPUP` / GTK/Qt frameless).
        FloatingPanel = 1,
        /// Native OS popover with chevron/arrow where available (`NSPopover`, iPadOS `UIPopoverPresentationController`).
        AttachedPopover = 2,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutSizing {
        /// Fixed logical bounds from `initial_bounds`.
        Fixed = 1,
        /// Auto-sized via `NV_IFACE_LAYOUT` (`measure_surface`) clamped to `[min_size, max_size]` and display work area.
        Intrinsic = 2,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DismissPolicy {
        /// Manual close only (pinned panel / regular window / non-dismissible sheet).
        Manual = 0,
        /// Dismiss on outside click/tap, focus loss, or unconsumed `Escape`/Back (`[INV:close-request-single-path]`).
        Transient = 1,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceMaterial {
        Opaque = 0,
        Transparent = 1,
        /// OS popover/flyout translucency (`NSVisualEffectMaterialPopover` / UIKit blur / Win11 Acrylic / compositor blur).
        PopoverVibrancy = 2,
        /// OS window/panel backdrop (`NSVisualEffectMaterialSidebar` / Win11 Mica / visionOS glass).
        WindowBackdrop = 3,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SceneState {
        Normal = 0,
        Minimized = 1,
        Maximized = 2,
        Fullscreen = 3,
        /// Hibernated (hidden, FrameClock paused, GPU swapchain evicted).
        Hibernated = 4,
    }

    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceLifecycleKind {
        Opened = 1,
        Shown = 2,
        Hibernated = 3,
        CloseRequested = 4,
        Closed = 5,
        Focused = 6,
        Blurred = 7,
        DismissedOutside = 8,
        DismissedEscape = 9,
    }

    /// 12-byte C-ABI POD capability advertisement (zero heap allocation).
    #[repr(C)]
    #[nv_hybrid_struct(size = 12)]
    pub struct AppSceneCapabilities {
        #[offset(0)]
        pub supports_multi_surface: bool,
        #[offset(1)]
        pub supports_accessory_mode: bool,
        #[offset(2)]
        pub supports_anchored_flyout: bool,
        #[offset(3)]
        pub supports_status_item_anchor: bool,
        #[offset(4)]
        pub supports_global_positioning: bool,
        #[offset(5)]
        pub supports_sheet: bool,
        #[offset(6)]
        pub supports_pip: bool,
        #[offset(7)]
        pub supports_backdrop_material: bool,
        #[offset(8)]
        pub supports_app_badge: bool,
        #[offset(9)]
        pub reserved0: u8,
        #[offset(10)]
        pub reserved1: u8,
        #[offset(11)]
        pub reserved2: u8,
    }

    /// 16-byte POD logical rectangle.
    #[repr(C)]
    #[nv_hybrid_struct(size = 16)]
    pub struct ScreenRect {
        #[offset(0)]
        pub x: f32,
        #[offset(4)]
        pub y: f32,
        #[offset(8)]
        pub width: f32,
        #[offset(12)]
        pub height: f32,
    }

    /// 8-byte POD 2D logical size.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct Size2f {
        #[offset(0)]
        pub width: f32,
        #[offset(4)]
        pub height: f32,
    }

    /// 44-byte POD monitor / display work-area snapshot.
    #[repr(C)]
    #[nv_hybrid_struct(size = 44)]
    pub struct DisplayInfo {
        #[offset(0)]
        pub display_id: u32,
        #[offset(4)]
        pub bounds_x: f32,
        #[offset(8)]
        pub bounds_y: f32,
        #[offset(12)]
        pub bounds_width: f32,
        #[offset(16)]
        pub bounds_height: f32,
        #[offset(20)]
        pub work_x: f32,
        #[offset(24)]
        pub work_y: f32,
        #[offset(28)]
        pub work_width: f32,
        #[offset(32)]
        pub work_height: f32,
        #[offset(36)]
        pub scale_factor: f32,
        #[offset(40)]
        pub is_primary: bool,
        #[offset(41)]
        pub reserved0: u8,
        #[offset(42)]
        pub reserved1: u8,
        #[offset(43)]
        pub reserved2: u8,
    }

    /// 24-byte POD geometry update payload.
    #[repr(C)]
    #[nv_hybrid_struct(size = 24)]
    pub struct SurfaceBoundsUpdate {
        #[offset(0)]
        pub surface_id: u32,
        #[offset(4)]
        pub x: f32,
        #[offset(8)]
        pub y: f32,
        #[offset(12)]
        pub width: f32,
        #[offset(16)]
        pub height: f32,
        #[offset(20)]
        pub scale_factor: f32,
    }

    /// Declarative scene/surface open or toggle request.
    #[nv_hybrid_struct]
    pub struct SurfaceOpenSpec {
        /// Stable logical key (e.g. `"popover"`, `"settings"`, `"player_pip"`). With `singleton == true`,
        /// `open_surface` focuses/shows the existing surface instead of spawning a duplicate.
        pub surface_key: String,
        pub singleton: bool,
        pub role: SurfaceRole,
        pub title: String,
        /// Optional binary initial props forwarded to the new surface via `NvComponentApi::set_props`.
        pub initial_props: Vec<u8>,
        pub initial_bounds: ScreenRect,
        pub min_size: Option<Size2f>,
        pub max_size: Option<Size2f>,
        /// Bitflags matching `nativeview_interop::window::WindowFlags` (`RESIZABLE`, `DECORATED`, `ALWAYS_ON_TOP`, `MODAL`, ...).
        pub flags: u32,
        /// Parent `surface_id` for `Secondary` / `Sheet` / `SurfaceRect` anchor (`0` = none).
        pub parent_surface_id: u32,
        pub anchor_kind: FlyoutAnchorKind,
        /// `tray_id` when `anchor_kind == StatusItem`, else `0`.
        pub anchor_id: u32,
        pub anchor_rect: Option<ScreenRect>,
        pub preferred_edge: FlyoutEdge,
        pub chrome: FlyoutChrome,
        pub sizing: FlyoutSizing,
        pub dismiss: DismissPolicy,
        pub material: SurfaceMaterial,
        /// When `true`, dismissing/closing hides & hibernates GPU/FrameClock instead of destroying VDOM state.
        pub hibernate_on_dismiss: bool,
        /// Join all Spaces / show over full-screen apps where supported (macOS `FullScreenAuxiliary`).
        pub follow_active_space: bool,
    }

    /// Re-anchor a visible flyout without closing it (e.g. status item moved or DPI changed).
    #[nv_hybrid_struct]
    pub struct FlyoutReanchorSpec {
        pub surface_id: u32,
        pub anchor_kind: FlyoutAnchorKind,
        pub anchor_id: u32,
        pub anchor_rect: Option<ScreenRect>,
        pub preferred_edge: FlyoutEdge,
    }

    #[nv_hybrid_module(
        name = "AppScene",
        binding = "direct",
        impl = "host",
        interface_id = 0x001A,
        contract = "crate::AppSceneRules"
    )]
    pub trait AppSceneSpec {
        fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus>;
        fn set_app_presence(&self, presence: AppPresence) -> Result<(), NvModStatus>;
        /// Updates the platform app badge (macOS Dock, Win taskbar, Linux launcher, iOS/iPadOS Home Screen, Web extension icon).
        fn set_app_badge(&self, label: Option<String>) -> Result<(), NvModStatus>;
        fn request_app_quit(&self) -> Result<(), NvModStatus>;

        /// Validates, allocates/reuses `surface_id` synchronously via `WindowManager`, and queues OS realization.
        fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NvModStatus>;
        /// Atomically toggles a singleton flyout/panel/window (respecting `ToggleDebounce` on status-item clicks).
        /// Returns `Some(surface_id)` if opened/shown, `None` (`OkNone`) if closed/hibernated or debounced.
        fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus>;
        /// Closes or hibernates `surface_id` (`force == true` skips close veto).
        fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), NvModStatus>;
        fn focus_surface(&self, surface_id: u32) -> Result<(), NvModStatus>;
        fn set_surface_title(&self, surface_id: u32, title: String) -> Result<(), NvModStatus>;
        fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NvModStatus>;
        fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NvModStatus>;
        fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), NvModStatus>;
        fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), NvModStatus>;

        fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus>;

        #[event]
        fn surface_lifecycle(&self, surface_id: u32, kind: SurfaceLifecycleKind);
        #[event]
        fn surface_bounds_changed(&self, update: SurfaceBoundsUpdate);
        #[event]
        fn surface_state_changed(&self, surface_id: u32, state: SceneState);
        #[event(retained)]
        fn displays_changed(&self, displays: Vec<DisplayInfo>);
        #[event(retained)]
        fn presence_changed(&self, presence: AppPresence);
    }
}
pub use ffi::*;
