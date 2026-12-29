//! Multi-window and multi-surface lifecycle, process presence (`Standard`, `Accessory`, `Adaptive`),
//! anchored flyouts and popovers, parent-owned modal sheets, Picture-in-Picture, app badges, and
//! display work-area metrics for Native View Engine applications.
//!
//! ## Quickstart
//!
//! ```rust
//! use nativeview_app_scene::{
//!     AppPresence, AppProgress, AppSceneBackend, MemoryAppScene, ScreenRect, Size2f, SurfaceOpenSpec,
//! };
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let scene = MemoryAppScene::new();
//!     scene.set_app_presence(AppPresence::Adaptive)?;
//!     scene.set_app_progress(AppProgress::Indeterminate)?;
//!
//!     let settings_id = scene.open_surface(SurfaceOpenSpec::secondary_singleton(
//!         "settings", "Settings", 680.0, 480.0,
//!     ))?;
//!     assert_eq!(scene.effective_presence(), AppPresence::Standard);
//!
//!     let flyout = SurfaceOpenSpec::status_flyout(
//!         "popover",
//!         1,
//!         Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
//!         Size2f::new(340.0, 480.0),
//!     );
//!     let _flyout_id = scene.toggle_surface(flyout)?.expect("flyout opened");
//!
//!     scene.set_app_progress(AppProgress::Normal(75))?;
//!     scene.set_app_progress(AppProgress::Clear)?;
//!     scene.close_surface(settings_id, true)?;
//!     assert_eq!(scene.effective_presence(), AppPresence::Accessory);
//!     Ok(())
//! }
//! ```
//!
//! Progress is app-wide. The Dock, Windows taskbar and compatible terminals show a percentage,
//! an indeterminate indicator, or a paused or failed operation. Linux launchers receive the
//! percentage and use urgency for errors. Web and mobile hosts accept updates without changing
//! the badge. Clear the indicator when work finishes.
//!
//! ## Platform Support
//!
//! Backed by native platform leaves on macOS (AppKit), iOS/iPadOS/visionOS (UIKit), Windows
//! (Win32), Linux (GTK4 and Qt6), Android (Kotlin `Activity` / bottom sheets / PiP), Web
//! (`wasm32` `window.open`, Document PiP, `[popover]`, MV3 extension popups), JS/TS, and
//! Dart/Flutter, plus deterministic headless testing via [`MemoryAppScene`].
//!
//! See the full guides in `docs/` (rendered at <https://nativeview.org/docs/modules/app-scene>)
//! for component wiring, anchored flyout sizing and debounce, close-request vetoes, host
//! coordination (`HostAppScene`), and per-platform capability details.

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct Index;
    #[doc = include_str!("../docs/getting-started.mdx")]
    pub struct GettingStarted;
    #[doc = include_str!("../docs/surfaces-and-flyouts.mdx")]
    pub struct SurfacesAndFlyouts;
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    pub struct TestingAndPlatforms;
}

pub mod spec;

pub mod convert;
#[cfg(feature = "native")]
pub mod coordinator;
mod memory;
pub mod morph;
#[cfg(feature = "native")]
pub mod native;
pub mod policy;
pub mod validate;

pub use spec::{
    box_app_scene_host_ops, decode_app_scene_displays_changed, decode_app_scene_presence_changed,
    decode_app_scene_surface_bounds_changed, decode_app_scene_surface_lifecycle,
    decode_app_scene_surface_state_changed, emit_app_scene_displays_changed,
    emit_app_scene_presence_changed, emit_app_scene_surface_bounds_changed,
    emit_app_scene_surface_lifecycle, emit_app_scene_surface_state_changed,
    register_app_scene_wire_bridge, AppPresence, AppProgress, AppSceneBackend, AppSceneCapabilities,
    AppSceneContract, AppSceneDisplaysChangedEvent, AppScenePresenceChangedEvent, AppSceneProvider,
    AppSceneService, AppSceneSurfaceBoundsChangedEvent, AppSceneSurfaceLifecycleEvent,
    AppSceneSurfaceStateChangedEvent, DirectAppSceneClient, DismissPolicy, DisplayInfo,
    FlyoutAnchorKind, FlyoutChrome, FlyoutEdge, FlyoutReanchorSpec, FlyoutSizing,
    NvModAppSceneHostOps, SceneState, ScreenRect, Size2f, SurfaceBoundsUpdate,
    SurfaceLifecycleKind, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
    NV_MOD_APP_SCENE_SCHEMA_HASH, NV_MOD_APP_SCENE_SERVICE_ID,
};
#[cfg(feature = "native")]
pub use coordinator::{
    AppSceneCommand, AppSceneCommandSink, HostAppScene, OsCloseAction, ResolvedStatusAnchor,
    StatusItemAnchorResolver,
};
pub use memory::MemoryAppScene;
pub use morph::{
    project_detent, ColorPolarity, DetentKind, DetentMorphConfig, DetentMorphEngine, DetentSpec,
    LiftConfig, LiftController, LiftPhase, LiftSnapshot, MorphFrame, MorphSpringSpec,
    MorphSpringState, ScreenAnchorRect, MAX_MORPH_DETENTS,
};
#[cfg(feature = "native")]
pub use native::{input_pane_occluded_to_insets, NativeAppScenePlatform, WinInputPaneObserver};
pub use policy::{
    APP_SCENE_POLICY, APP_SCENE_SURFACE_POLICY, FLYOUT_ANCHOR_GAP_PX, FLYOUT_SCREEN_MARGIN_PX,
    MAX_APP_BADGE_BYTES, MAX_INITIAL_PROPS_BYTES, MAX_SURFACE_KEY_BYTES, MAX_TRAY_ICON_DIM_PX,
    MAX_TRAY_ICON_FRAMES, MAX_WINDOW_TITLE_BYTES, TRAY_TOGGLE_DEBOUNCE_MS,
};
pub use validate::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_size2f,
    validate_surface_id, validate_surface_key, validate_surface_open_spec, validate_title,
    AppSceneRules,
};

use nativeview_abi::SurfaceId;
use nativeview_host_services::{ServiceSlot, ServiceSlotId, SLOT_APP_SCENE};
use nativeview_interop::WindowFlags;

pub const METHOD_CAPABILITIES: u32 = spec::NV_MOD_APP_SCENE_METHOD_CAPABILITIES;
pub const METHOD_SET_APP_PRESENCE: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_APP_PRESENCE;
pub const METHOD_SET_APP_PROGRESS: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_APP_PROGRESS;
pub const METHOD_SET_APP_BADGE: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_APP_BADGE;
pub const METHOD_REQUEST_APP_QUIT: u32 = spec::NV_MOD_APP_SCENE_METHOD_REQUEST_APP_QUIT;
pub const METHOD_OPEN_SURFACE: u32 = spec::NV_MOD_APP_SCENE_METHOD_OPEN_SURFACE;
pub const METHOD_TOGGLE_SURFACE: u32 = spec::NV_MOD_APP_SCENE_METHOD_TOGGLE_SURFACE;
pub const METHOD_CLOSE_SURFACE: u32 = spec::NV_MOD_APP_SCENE_METHOD_CLOSE_SURFACE;
pub const METHOD_FOCUS_SURFACE: u32 = spec::NV_MOD_APP_SCENE_METHOD_FOCUS_SURFACE;
pub const METHOD_SET_SURFACE_TITLE: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_SURFACE_TITLE;
pub const METHOD_SET_SURFACE_BOUNDS: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_SURFACE_BOUNDS;
pub const METHOD_SET_SURFACE_STATE: u32 = spec::NV_MOD_APP_SCENE_METHOD_SET_SURFACE_STATE;
pub const METHOD_REANCHOR_FLYOUT: u32 = spec::NV_MOD_APP_SCENE_METHOD_REANCHOR_FLYOUT;
pub const METHOD_RESPOND_CLOSE_REQUEST: u32 =
    spec::NV_MOD_APP_SCENE_METHOD_RESPOND_CLOSE_REQUEST;
pub const METHOD_LIST_DISPLAYS: u32 = spec::NV_MOD_APP_SCENE_METHOD_LIST_DISPLAYS;

pub const EVENT_SURFACE_LIFECYCLE: u32 = spec::NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE;
pub const EVENT_SURFACE_BOUNDS_CHANGED: u32 =
    spec::NV_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED;
pub const EVENT_SURFACE_STATE_CHANGED: u32 =
    spec::NV_MOD_APP_SCENE_EVENT_SURFACE_STATE_CHANGED;
pub const EVENT_DISPLAYS_CHANGED: u32 = spec::NV_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED;
pub const EVENT_PRESENCE_CHANGED: u32 = spec::NV_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED;

const _: () = {
    assert!(
        NV_MOD_APP_SCENE_SERVICE_ID.raw()
            == nativeview_abi::hybrid_module_interface_id("AppScene").raw()
    );
    assert!(NV_MOD_APP_SCENE_SERVICE_ID.raw() >= nativeview_abi::NV_HYBRID_INTERFACE_ID_BASE);
    assert!(SLOT_APP_SCENE.raw() == 9);
};

/// Typed discriminant for `NV_MOD_APP_SCENE_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nativeview_abi::ReprEnum)]
pub enum AppSceneEventKind {
    SurfaceLifecycle = 1,
    SurfaceBoundsChanged = 2,
    SurfaceStateChanged = 3,
    DisplaysChanged = 4,
    PresenceChanged = 5,
}

const _: () = {
    assert!(AppSceneEventKind::SurfaceLifecycle as u32 == EVENT_SURFACE_LIFECYCLE);
    assert!(AppSceneEventKind::SurfaceBoundsChanged as u32 == EVENT_SURFACE_BOUNDS_CHANGED);
    assert!(AppSceneEventKind::SurfaceStateChanged as u32 == EVENT_SURFACE_STATE_CHANGED);
    assert!(AppSceneEventKind::DisplaysChanged as u32 == EVENT_DISPLAYS_CHANGED);
    assert!(AppSceneEventKind::PresenceChanged as u32 == EVENT_PRESENCE_CHANGED);
};

/// Direct typed push event emitted by `NV_MOD_APP_SCENE_SERVICE_ID`.
#[derive(Debug, Clone, PartialEq)]
pub enum AppSceneEvent {
    SurfaceLifecycle {
        surface_id: SurfaceId,
        kind: SurfaceLifecycleKind,
    },
    SurfaceBoundsChanged {
        update: SurfaceBoundsUpdate,
    },
    SurfaceStateChanged {
        surface_id: SurfaceId,
        state: SceneState,
    },
    DisplaysChanged {
        displays: Vec<DisplayInfo>,
    },
    PresenceChanged {
        presence: AppPresence,
    },
}

impl AppSceneEvent {
    /// Parses a `NV_MOD_APP_SCENE_SERVICE_ID` Direct-FFI push event into [`AppSceneEvent`].
    pub fn read_direct(event_id: u32, payload: &[u8]) -> Option<Self> {
        match AppSceneEventKind::try_from_u32(event_id)? {
            AppSceneEventKind::SurfaceLifecycle => {
                let ev = decode_app_scene_surface_lifecycle(payload).ok()?;
                Some(Self::SurfaceLifecycle {
                    surface_id: SurfaceId::from_raw(ev.surface_id)?,
                    kind: ev.kind,
                })
            }
            AppSceneEventKind::SurfaceBoundsChanged => {
                let ev = decode_app_scene_surface_bounds_changed(payload).ok()?;
                Some(Self::SurfaceBoundsChanged { update: ev.update })
            }
            AppSceneEventKind::SurfaceStateChanged => {
                let ev = decode_app_scene_surface_state_changed(payload).ok()?;
                Some(Self::SurfaceStateChanged {
                    surface_id: SurfaceId::from_raw(ev.surface_id)?,
                    state: ev.state,
                })
            }
            AppSceneEventKind::DisplaysChanged => {
                let ev = decode_app_scene_displays_changed(payload).ok()?;
                Some(Self::DisplaysChanged {
                    displays: ev.displays,
                })
            }
            AppSceneEventKind::PresenceChanged => {
                let ev = decode_app_scene_presence_changed(payload).ok()?;
                Some(Self::PresenceChanged {
                    presence: ev.presence,
                })
            }
        }
    }
}

impl AppProgress {
    /// Normalize a request before storing it or updating the system indicator.
    #[must_use]
    pub fn clamped(self) -> Self {
        match self {
            Self::Normal(n) => Self::Normal(n.min(100)),
            Self::Error(n) => Self::Error(n.min(100)),
            Self::Warning(n) => Self::Warning(n.min(100)),
            Self::Indeterminate | Self::Clear => self,
        }
    }
}

impl Size2f {
    #[must_use]
    #[inline]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

impl ScreenRect {
    #[must_use]
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

impl SurfaceOpenSpec {
    fn base(
        surface_key: impl Into<String>,
        role: SurfaceRole,
        title: impl Into<String>,
        width: f32,
        height: f32,
    ) -> Self {
        Self {
            surface_key: surface_key.into(),
            singleton: false,
            role,
            title: title.into(),
            initial_props: Vec::new(),
            initial_bounds: ScreenRect::new(0.0, 0.0, width, height),
            min_size: None,
            max_size: None,
            flags: WindowFlags::default().bits(),
            parent_surface_id: 0,
            anchor_kind: FlyoutAnchorKind::None,
            anchor_id: 0,
            anchor_rect: None,
            preferred_edge: FlyoutEdge::Auto,
            chrome: FlyoutChrome::FloatingPanel,
            sizing: FlyoutSizing::Fixed,
            dismiss: DismissPolicy::Manual,
            material: SurfaceMaterial::Opaque,
            hibernate_on_dismiss: false,
            follow_active_space: false,
        }
    }

    /// Standard top-level primary scene/window.
    #[must_use]
    pub fn primary(
        surface_key: impl Into<String>,
        title: impl Into<String>,
        width: f32,
        height: f32,
    ) -> Self {
        let mut spec = Self::base(surface_key, SurfaceRole::Primary, title, width, height);
        spec.singleton = true;
        spec
    }

    /// Singleton independent secondary scene/window (e.g. `"settings"`).
    #[must_use]
    pub fn secondary_singleton(
        surface_key: impl Into<String>,
        title: impl Into<String>,
        width: f32,
        height: f32,
    ) -> Self {
        let mut spec = Self::base(surface_key, SurfaceRole::Secondary, title, width, height);
        spec.singleton = true;
        spec
    }

    /// Always-on-top utility / Spotlight-style floating panel.
    #[must_use]
    pub fn floating_panel(
        surface_key: impl Into<String>,
        title: impl Into<String>,
        width: f32,
        height: f32,
    ) -> Self {
        let mut spec = Self::base(
            surface_key,
            SurfaceRole::FloatingPanel,
            title,
            width,
            height,
        );
        spec.flags =
            (WindowFlags::RESIZABLE | WindowFlags::ALWAYS_ON_TOP | WindowFlags::TRANSPARENT).bits();
        spec.material = SurfaceMaterial::WindowBackdrop;
        spec.follow_active_space = true;
        spec
    }

    /// Always-on-top Picture-in-Picture scene.
    #[must_use]
    pub fn picture_in_picture(
        surface_key: impl Into<String>,
        title: impl Into<String>,
        width: f32,
        height: f32,
    ) -> Self {
        let mut spec = Self::base(
            surface_key,
            SurfaceRole::PictureInPicture,
            title,
            width,
            height,
        );
        spec.singleton = true;
        spec.flags = (WindowFlags::RESIZABLE | WindowFlags::ALWAYS_ON_TOP).bits();
        spec
    }

    /// Singleton transient flyout anchored to a `desktop-menu` status item (`tray_id`).
    #[must_use]
    pub fn status_flyout(
        surface_key: impl Into<String>,
        tray_id: u32,
        anchor_rect: Option<ScreenRect>,
        size: Size2f,
    ) -> Self {
        let mut spec = Self::base(
            surface_key,
            SurfaceRole::AnchoredFlyout,
            "",
            size.width,
            size.height,
        );
        spec.singleton = true;
        spec.flags = (WindowFlags::ALWAYS_ON_TOP | WindowFlags::TRANSPARENT).bits();
        spec.anchor_kind = FlyoutAnchorKind::StatusItem;
        spec.anchor_id = tray_id;
        spec.anchor_rect = anchor_rect;
        spec.preferred_edge = FlyoutEdge::Auto;
        spec.chrome = FlyoutChrome::FloatingPanel;
        spec.sizing = FlyoutSizing::Intrinsic;
        spec.dismiss = DismissPolicy::Transient;
        spec.material = SurfaceMaterial::PopoverVibrancy;
        spec.hibernate_on_dismiss = true;
        spec.follow_active_space = true;
        spec
    }

    /// Transient flyout anchored to a logical rectangle inside `parent`.
    #[must_use]
    pub fn surface_flyout(
        surface_key: impl Into<String>,
        parent: SurfaceId,
        anchor_rect: ScreenRect,
        size: Size2f,
    ) -> Self {
        let mut spec = Self::base(
            surface_key,
            SurfaceRole::AnchoredFlyout,
            "",
            size.width,
            size.height,
        );
        spec.singleton = true;
        spec.flags = (WindowFlags::ALWAYS_ON_TOP | WindowFlags::TRANSPARENT).bits();
        spec.parent_surface_id = parent.raw();
        spec.anchor_kind = FlyoutAnchorKind::SurfaceRect;
        spec.anchor_rect = Some(anchor_rect);
        spec.sizing = FlyoutSizing::Intrinsic;
        spec.dismiss = DismissPolicy::Transient;
        spec.material = SurfaceMaterial::PopoverVibrancy;
        spec
    }

    /// Parent-owned modal sheet.
    #[must_use]
    pub fn sheet(
        surface_key: impl Into<String>,
        parent: SurfaceId,
        title: impl Into<String>,
        size: Size2f,
    ) -> Self {
        let mut spec = Self::base(
            surface_key,
            SurfaceRole::Sheet,
            title,
            size.width,
            size.height,
        );
        spec.parent_surface_id = parent.raw();
        spec.flags = WindowFlags::MODAL.bits();
        spec
    }

    /// Attaches opaque binary initial props delivered via `NvComponentApi::set_props`.
    #[must_use]
    pub fn with_initial_props(mut self, props: Vec<u8>) -> Self {
        self.initial_props = props;
        self
    }

    /// Sets optional min/max logical size clamps.
    #[must_use]
    pub fn with_size_limits(mut self, min_size: Option<Size2f>, max_size: Option<Size2f>) -> Self {
        self.min_size = min_size;
        self.max_size = max_size;
        self
    }
}

impl ServiceSlot for AppSceneService {
    const SLOT: ServiceSlotId = SLOT_APP_SCENE;
}
