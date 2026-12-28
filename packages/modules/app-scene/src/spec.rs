#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "app_scene")]
pub mod ffi {
    /// Progress of one app-wide operation. Percentages above 100 display as 100.
    #[nv_hybrid_tagged_enum]
    pub enum AppProgress {
        /// Remove the indicator, including any error or paused state.
        Clear,
        /// Running, with a known percentage.
        Normal(u8),
        /// The operation failed at this percentage.
        Error(u8),
        /// Running, with an unknown total.
        Indeterminate,
        /// Paused at this percentage.
        Warning(u8),
    }

    /// How the app appears in the Dock, taskbar and app switcher, and whether it keeps running
    /// with no visible scene.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum AppPresence {
        /// Regular app with a Dock, taskbar or app-switcher entry.
        Standard = 1,
        /// Background or status-bar app: no Dock or taskbar icon, and it keeps running when no
        /// scene is visible.
        Accessory = 2,
        /// Starts as `Accessory`. Becomes `Standard` while a `Primary` or `Secondary` scene is
        /// open, and goes back to `Accessory` once only flyouts remain.
        Adaptive = 3,
    }

    /// What kind of scene (window, panel, popover, sheet) a surface is. Set in
    /// `SurfaceOpenSpec::role`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceRole {
        /// Main app window / root mobile scene.
        Primary = 1,
        /// Additional independent window: a second desktop window, an iPadOS Stage Manager scene,
        /// an Android adjacent activity or a Web popup.
        Secondary = 2,
        /// Floating utility panel such as a HUD or a Spotlight-style launcher.
        FloatingPanel = 3,
        /// Always-on-top Picture-in-Picture scene (Web, iOS, Android or a desktop floating window).
        PictureInPicture = 4,
        /// Popover attached to an anchor, such as a tray popover, an iPadOS popover or a Web
        /// extension popup. Requires an `anchor_kind` other than `FlyoutAnchorKind::None`.
        AnchoredFlyout = 5,
        /// Modal sheet owned by a parent surface (macOS sheet, iOS sheet, Android bottom sheet).
        /// Requires a non-zero `parent_surface_id`.
        Sheet = 6,
    }

    /// What a flyout is attached to. Set in `SurfaceOpenSpec::anchor_kind`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutAnchorKind {
        /// No anchor. Not allowed for an `AnchoredFlyout` surface.
        None = 0,
        /// A tray or status-bar item (or browser extension action). Put its id in `anchor_id`.
        StatusItem = 1,
        /// A rectangle inside the surface `parent_surface_id`. Needs `anchor_rect`.
        SurfaceRect = 2,
        /// A rectangle in screen coordinates. Needs `anchor_rect`. Placement is best-effort on
        /// Wayland.
        ScreenRect = 3,
    }

    /// Which side of the anchor a flyout prefers to open on. Set in
    /// `SurfaceOpenSpec::preferred_edge`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutEdge {
        /// Let the host choose the side.
        Auto = 0,
        /// Open above the anchor.
        Top = 1,
        /// Open below the anchor.
        Bottom = 2,
        /// Open to the left of the anchor.
        Left = 3,
        /// Open to the right of the anchor.
        Right = 4,
    }

    /// Window style of a flyout. Set in `SurfaceOpenSpec::chrome`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutChrome {
        /// Borderless floating panel with no arrow.
        FloatingPanel = 1,
        /// Native OS popover with an arrow pointing at the anchor where the OS has one.
        AttachedPopover = 2,
    }

    /// How a flyout gets its size. Set in `SurfaceOpenSpec::sizing`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum FlyoutSizing {
        /// Uses the size in `initial_bounds`.
        Fixed = 1,
        /// Sized to fit its content, limited by `min_size`, `max_size` and the display work area.
        /// `initial_bounds` still needs a width and height of at least `f32::EPSILON`.
        Intrinsic = 2,
    }

    /// When a surface closes without the app asking. Set in `SurfaceOpenSpec::dismiss`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum DismissPolicy {
        /// Closes only when the app closes it (pinned panel, regular window, fixed sheet).
        Manual = 0,
        /// Closes on a click or tap outside it, on focus loss, or on `Escape`/Back that nothing
        /// else handled.
        Transient = 1,
    }

    /// Background of a surface. Set in `SurfaceOpenSpec::material`. Check
    /// `AppSceneCapabilities::supports_backdrop_material` before relying on the blurred variants.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceMaterial {
        /// Solid background.
        Opaque = 0,
        /// Transparent background; the desktop shows through where the app draws nothing.
        Transparent = 1,
        /// Translucent, blurred popover background provided by the OS.
        PopoverVibrancy = 2,
        /// Translucent window background provided by the OS (for example Mica on Windows 11).
        WindowBackdrop = 3,
    }

    /// Display state of a surface. Used by `set_surface_state` and `surface_state_changed`.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SceneState {
        /// Regular visible state.
        Normal = 0,
        /// Minimized to the Dock or taskbar.
        Minimized = 1,
        /// Maximized to fill the display work area.
        Maximized = 2,
        /// Fullscreen.
        Fullscreen = 3,
        /// Hidden, with rendering paused and GPU resources released. The surface's UI state is
        /// kept.
        Hibernated = 4,
    }

    /// What happened to a surface. Delivered by the `surface_lifecycle` event.
    #[repr(u8)]
    #[nv_hybrid_enum]
    pub enum SurfaceLifecycleKind {
        /// The surface was created.
        Opened = 1,
        /// The surface became visible.
        Shown = 2,
        /// The surface was hidden and put into the `Hibernated` state.
        Hibernated = 3,
        /// The user or OS asked to close the surface. Answer with `respond_close_request`.
        CloseRequested = 4,
        /// The surface was closed.
        Closed = 5,
        /// The surface gained keyboard focus.
        Focused = 6,
        /// The surface lost keyboard focus.
        Blurred = 7,
        /// A `Transient` flyout was dismissed by a click or tap outside it.
        DismissedOutside = 8,
        /// A `Transient` flyout was dismissed by `Escape` or Back.
        DismissedEscape = 9,
    }

    /// Which scene features the current platform supports. Returned by `capabilities`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 12)]
    pub struct AppSceneCapabilities {
        /// `true` if the app can open more than one surface at a time.
        #[offset(0)]
        pub supports_multi_surface: bool,
        /// `true` if `AppPresence::Accessory` works on this platform.
        #[offset(1)]
        pub supports_accessory_mode: bool,
        /// `true` if `AnchoredFlyout` surfaces are available.
        #[offset(2)]
        pub supports_anchored_flyout: bool,
        /// `true` if a flyout can be anchored to a tray or status item
        /// (`FlyoutAnchorKind::StatusItem`).
        #[offset(3)]
        pub supports_status_item_anchor: bool,
        /// `true` if surfaces can be placed at screen coordinates
        /// (`FlyoutAnchorKind::ScreenRect`). `false` e.g. on Wayland.
        #[offset(4)]
        pub supports_global_positioning: bool,
        /// `true` if `Sheet` surfaces are available.
        #[offset(5)]
        pub supports_sheet: bool,
        /// `true` if `PictureInPicture` surfaces are available.
        #[offset(6)]
        pub supports_pip: bool,
        /// `true` if blurred `SurfaceMaterial` values are available.
        #[offset(7)]
        pub supports_backdrop_material: bool,
        /// `true` if `set_app_badge` has a visible effect.
        #[offset(8)]
        pub supports_app_badge: bool,
        /// Reserved; always `0`.
        #[offset(9)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(10)]
        pub reserved1: u8,
        /// Reserved; always `0`.
        #[offset(11)]
        pub reserved2: u8,
    }

    /// Rectangle in logical (density-independent) units, not physical pixels.
    #[repr(C)]
    #[nv_hybrid_struct(size = 16)]
    pub struct ScreenRect {
        /// Left edge, e.g. `100.0`.
        #[offset(0)]
        pub x: f32,
        /// Top edge, e.g. `80.0`.
        #[offset(4)]
        pub y: f32,
        /// Width, e.g. `480.0`. Must be greater than `0` for `initial_bounds`.
        #[offset(8)]
        pub width: f32,
        /// Height, e.g. `320.0`. Must be greater than `0` for `initial_bounds`.
        #[offset(12)]
        pub height: f32,
    }

    /// Width and height in logical (density-independent) units.
    #[repr(C)]
    #[nv_hybrid_struct(size = 8)]
    pub struct Size2f {
        /// Width, e.g. `320.0`. Must be greater than `0`.
        #[offset(0)]
        pub width: f32,
        /// Height, e.g. `240.0`. Must be greater than `0`.
        #[offset(4)]
        pub height: f32,
    }

    /// One connected display: its full area and its usable work area (without Dock, taskbar or
    /// menu bar). Coordinates are logical units.
    #[repr(C)]
    #[nv_hybrid_struct(size = 44)]
    pub struct DisplayInfo {
        /// Identifier of this display, e.g. `1`.
        #[offset(0)]
        pub display_id: u32,
        /// Left edge of the full display area, e.g. `0.0`.
        #[offset(4)]
        pub bounds_x: f32,
        /// Top edge of the full display area, e.g. `0.0`.
        #[offset(8)]
        pub bounds_y: f32,
        /// Width of the full display area, e.g. `1920.0`.
        #[offset(12)]
        pub bounds_width: f32,
        /// Height of the full display area, e.g. `1080.0`.
        #[offset(16)]
        pub bounds_height: f32,
        /// Left edge of the usable area, e.g. `0.0`.
        #[offset(20)]
        pub work_x: f32,
        /// Top edge of the usable area, e.g. `25.0` below a menu bar.
        #[offset(24)]
        pub work_y: f32,
        /// Width of the usable area, e.g. `1920.0`.
        #[offset(28)]
        pub work_width: f32,
        /// Height of the usable area, e.g. `1055.0`.
        #[offset(32)]
        pub work_height: f32,
        /// Physical pixels per logical unit, e.g. `2.0` on a Retina display.
        #[offset(36)]
        pub scale_factor: f32,
        /// `true` for the main display.
        #[offset(40)]
        pub is_primary: bool,
        /// Reserved; always `0`.
        #[offset(41)]
        pub reserved0: u8,
        /// Reserved; always `0`.
        #[offset(42)]
        pub reserved1: u8,
        /// Reserved; always `0`.
        #[offset(43)]
        pub reserved2: u8,
    }

    /// New position and size of a surface. Delivered by `surface_bounds_changed`.
    #[repr(C)]
    #[nv_hybrid_struct(size = 24)]
    pub struct SurfaceBoundsUpdate {
        /// The surface that moved or resized, as returned by `open_surface`.
        #[offset(0)]
        pub surface_id: u32,
        /// Left edge in logical units, e.g. `100.0`.
        #[offset(4)]
        pub x: f32,
        /// Top edge in logical units, e.g. `80.0`.
        #[offset(8)]
        pub y: f32,
        /// Width in logical units, e.g. `480.0`.
        #[offset(12)]
        pub width: f32,
        /// Height in logical units, e.g. `320.0`.
        #[offset(16)]
        pub height: f32,
        /// Physical pixels per logical unit, e.g. `2.0`.
        #[offset(20)]
        pub scale_factor: f32,
    }

    /// Describes a surface to open with `open_surface` or `toggle_surface`.
    #[nv_hybrid_struct]
    pub struct SurfaceOpenSpec {
        /// Your name for this surface, e.g. `"settings"`. Must be non-empty, at most 128 bytes,
        /// with no control characters. With `singleton == true`, `open_surface` shows the
        /// existing surface with this key instead of opening a second one.
        pub surface_key: String,
        /// `true` to reuse an existing surface with the same `surface_key`, e.g. `true` for a
        /// settings window.
        pub singleton: bool,
        /// What kind of surface to open, e.g. `SurfaceRole::Secondary`.
        pub role: SurfaceRole,
        /// Title shown in the window title bar, e.g. `"Settings"`. Empty means no title. At most
        /// 16,384 bytes.
        pub title: String,
        /// Initial properties passed to the new surface's component, as bytes (at most 1 MiB).
        /// Empty means none.
        pub initial_props: Vec<u8>,
        /// Starting position and size in logical units, e.g. `x: 100.0, y: 80.0, width: 480.0,
        /// height: 320.0`. Width and height must be greater than `0`.
        pub initial_bounds: ScreenRect,
        /// Smallest size the surface can have. Omit for no minimum. Must not exceed
        /// `max_size`.
        pub min_size: Option<Size2f>,
        /// Largest size the surface can have. Omit for no maximum.
        pub max_size: Option<Size2f>,
        /// Window option bits from `nativeview_interop::WindowFlags` (`RESIZABLE`, `DECORATED`,
        /// `ALWAYS_ON_TOP`, `MODAL`, ...). Unknown bits are rejected. `0` sets none of them.
        pub flags: u32,
        /// `surface_id` of the parent: required for a `Sheet` and a `SurfaceRect` anchor, and
        /// honored by `Secondary`, `FloatingPanel` and `PictureInPicture`. `0` means no parent.
        pub parent_surface_id: u32,
        /// What a flyout is attached to. Only used by `AnchoredFlyout`; use
        /// `FlyoutAnchorKind::None` for other roles.
        pub anchor_kind: FlyoutAnchorKind,
        /// Id of the tray item when `anchor_kind` is `StatusItem` (must be non-zero), else `0`.
        pub anchor_id: u32,
        /// Rectangle the flyout points at, in logical units. Required for `SurfaceRect` and
        /// `ScreenRect` anchors; for a `StatusItem` anchor it is the fallback position when the
        /// tray item's location is unknown.
        pub anchor_rect: Option<ScreenRect>,
        /// Side of the anchor to open on, e.g. `FlyoutEdge::Auto`.
        pub preferred_edge: FlyoutEdge,
        /// Window style of a flyout, e.g. `FlyoutChrome::AttachedPopover`.
        pub chrome: FlyoutChrome,
        /// How a flyout is sized, e.g. `FlyoutSizing::Fixed`.
        pub sizing: FlyoutSizing,
        /// When the surface closes on its own, e.g. `DismissPolicy::Transient` for a popover.
        pub dismiss: DismissPolicy,
        /// Background of the surface, e.g. `SurfaceMaterial::Opaque`.
        pub material: SurfaceMaterial,
        /// `true` to hide the surface (`SceneState::Hibernated`) when it is dismissed, keeping its
        /// UI state, instead of destroying it.
        pub hibernate_on_dismiss: bool,
        /// `true` to show the surface on every macOS Space and over full-screen apps, where the
        /// platform supports it.
        pub follow_active_space: bool,
    }

    /// New anchor for a visible flyout, applied without closing it (for example after the status
    /// item moved). Passed to `reanchor_flyout`.
    #[nv_hybrid_struct]
    pub struct FlyoutReanchorSpec {
        /// The flyout to move, as returned by `open_surface`. Must be non-zero.
        pub surface_id: u32,
        /// New anchor type. `FlyoutAnchorKind::None` is rejected.
        pub anchor_kind: FlyoutAnchorKind,
        /// Tray item id for a `StatusItem` anchor or target `surface_id` for a `SurfaceRect`
        /// anchor (both must be non-zero; passing `0` fails with `InvalidArg`), else `0`.
        pub anchor_id: u32,
        /// New anchor rectangle in logical units; required for rectangle anchors.
        pub anchor_rect: Option<ScreenRect>,
        /// Side of the anchor to open on, e.g. `FlyoutEdge::Auto`.
        pub preferred_edge: FlyoutEdge,
    }

    #[nv_hybrid_module(
        name = "AppScene",
        binding = "direct",
        impl = "host",
        contract = "crate::AppSceneRules"
    )]
    pub trait AppSceneSpec {
        /// Returns which scene features this platform supports.
        fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus>;
        /// Sets how the app appears in the Dock, taskbar and app switcher, e.g.
        /// `AppPresence::Accessory`. Fires `presence_changed`.
        fn set_app_presence(&self, presence: AppPresence) -> Result<(), NvModStatus>;
        /// Sets the app badge (Dock, taskbar, launcher, Home Screen or extension icon) to `label`,
        /// e.g. `"3"`. Omit (null/absent) to clear it. At most 64 bytes, no control characters.
        fn set_app_badge(&self, label: Option<String>) -> Result<(), NvModStatus>;
        /// Updates the Dock, taskbar, launcher or terminal indicator. Use `Clear` on
        /// completion. Hosts without an app progress indicator accept this as a no-op.
        fn set_app_progress(&self, progress: AppProgress) -> Result<(), NvModStatus>;
        /// Asks the app to quit.
        fn request_app_quit(&self) -> Result<(), NvModStatus>;

        /// Opens a surface described by `spec`. Returns its `surface_id` (non-zero). With a
        /// `singleton` spec and an existing `surface_key`, returns the existing surface's id.
        /// Fails if `spec` is invalid.
        fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NvModStatus>;
        /// Opens the surface in `spec` if it is closed, or closes it if it is open; `spec` is
        /// treated as `singleton = true`. Repeated status-item clicks within a short time are
        /// ignored. Returns the `surface_id` if the surface was opened or shown, or null/absent if
        /// it was closed or the click was ignored.
        fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus>;
        /// Closes surface `surface_id`. With `force == false`, a surface opened with
        /// `hibernate_on_dismiss` is hidden; any other surface fires a `CloseRequested`
        /// lifecycle event and stays open until the app calls
        /// `respond_close_request(surface_id, true)`. With `force == true` the surface is
        /// destroyed at once, even with `hibernate_on_dismiss`.
        fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), NvModStatus>;
        /// Brings the surface `surface_id` to the front and gives it keyboard focus.
        fn focus_surface(&self, surface_id: u32) -> Result<(), NvModStatus>;
        /// Changes the title of surface `surface_id`, e.g. `"Settings"`.
        fn set_surface_title(&self, surface_id: u32, title: String) -> Result<(), NvModStatus>;
        /// Moves and resizes surface `surface_id` to `bounds` (logical units).
        fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NvModStatus>;
        /// Sets the display state (minimized, maximized, ...) of surface `surface_id`.
        fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NvModStatus>;
        /// Moves a visible flyout to a new anchor without closing it.
        fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), NvModStatus>;
        /// Answers a `CloseRequested` event for `surface_id`: `true` lets it close, `false` keeps
        /// it open.
        fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), NvModStatus>;

        /// Returns the connected displays.
        fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus>;

        /// Fires when a surface opens, closes, gains or loses focus, and so on. `kind` says what
        /// happened to `surface_id`.
        #[event]
        fn surface_lifecycle(&self, surface_id: u32, kind: SurfaceLifecycleKind);
        /// Fires when a surface moves or resizes; `update` has its new position and size.
        #[event]
        fn surface_bounds_changed(&self, update: SurfaceBoundsUpdate);
        /// Fires when a surface's `SceneState` changes to `state`.
        #[event]
        fn surface_state_changed(&self, surface_id: u32, state: SceneState);
        /// Fires when displays are added, removed or rearranged; `displays` is the full new list.
        #[event(retained)]
        fn displays_changed(&self, displays: Vec<DisplayInfo>);
        /// Fires when the app's `AppPresence` changes to `presence`.
        #[event(retained)]
        fn presence_changed(&self, presence: AppPresence);
    }
}
pub use ffi::*;
