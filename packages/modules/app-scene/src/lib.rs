//! Platform-universal multi-surface lifecycle, process presence, anchored flyout, and display
//! capability module (`NVE_MOD_APP_SCENE_SERVICE_ID = 0x001A`, `SLOT_APP_SCENE = 9`) backed by
//! `spec/app_scene.nve.rs`.
//!
//! Provides:
//! - Wire-free Direct-FFI ops ([`NveModAppSceneHostOps`] / [`DirectAppSceneClient`]).
//! - Lock-free single-binary [`ServiceSlots`](nve_host_services::ServiceSlots) dispatch via
//!   [`AppSceneBackend`] (`SLOT_APP_SCENE = 9`).
//! - Single-source policy constants ([`policy::APP_SCENE_POLICY`]) rendered across host languages.
//! - Strict ingress validation ([`validate`]) and deterministic [`MemoryAppScene`] for tests & SSR.
//! - Ergonomic [`SurfaceOpenSpec`] constructors for primary, secondary, floating-panel, PiP,
//!   status-item flyout, surface-anchored flyout, and sheet surfaces.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod generated {
    include!(concat!(env!("OUT_DIR"), "/app_scene_hybrid.generated.rs"));
}

pub mod memory;
pub mod policy;
pub mod validate;

use std::mem::{offset_of, size_of};
use std::sync::Arc;

pub use generated::{
    box_app_scene_host_ops, decode_app_scene_displays_changed, decode_app_scene_presence_changed,
    decode_app_scene_surface_bounds_changed, decode_app_scene_surface_lifecycle,
    decode_app_scene_surface_state_changed, emit_app_scene_displays_changed,
    emit_app_scene_presence_changed, emit_app_scene_surface_bounds_changed,
    emit_app_scene_surface_lifecycle, emit_app_scene_surface_state_changed,
    register_app_scene_wire_bridge, AppPresence, AppSceneCapabilities,
    AppSceneDisplaysChangedEvent, AppScenePresenceChangedEvent, AppSceneSurfaceBoundsChangedEvent,
    AppSceneSurfaceLifecycleEvent, AppSceneSurfaceStateChangedEvent, DirectAppSceneClient,
    DismissPolicy, DisplayInfo, FlyoutAnchorKind, FlyoutChrome, FlyoutEdge, FlyoutReanchorSpec,
    FlyoutSizing, NveModAppSceneHostOps, SceneState, ScreenRect, Size2f, SurfaceBoundsUpdate,
    SurfaceLifecycleKind, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
    NVE_MOD_APP_SCENE_SCHEMA_HASH, NVE_MOD_APP_SCENE_SERVICE_ID,
};
pub use memory::MemoryAppScene;
pub use policy::{
    APP_SCENE_POLICY, FLYOUT_ANCHOR_GAP_PX, FLYOUT_SCREEN_MARGIN_PX, MAX_SURFACE_KEY_BYTES,
    MAX_TRAY_ICON_DIM_PX, MAX_TRAY_ICON_FRAMES, MAX_WINDOW_TITLE_BYTES, TRAY_TOGGLE_DEBOUNCE_MS,
};
pub use validate::{
    validate_badge, validate_flyout_reanchor_spec, validate_screen_rect, validate_size2f,
    validate_surface_id, validate_surface_key, validate_surface_open_spec, validate_title,
};

use nve_abi::{NveModStatus, OwnedHostOps, SurfaceId};
use nve_host_services::{ServiceError, ServiceSlot, ServiceSlotId, SLOT_APP_SCENE};
use nve_interop::WindowFlags;

pub const METHOD_CAPABILITIES: u32 = generated::NVE_MOD_APP_SCENE_METHOD_CAPABILITIES;
pub const METHOD_SET_APP_PRESENCE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_SET_APP_PRESENCE;
pub const METHOD_SET_APP_BADGE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_SET_APP_BADGE;
pub const METHOD_REQUEST_APP_QUIT: u32 = generated::NVE_MOD_APP_SCENE_METHOD_REQUEST_APP_QUIT;
pub const METHOD_OPEN_SURFACE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_OPEN_SURFACE;
pub const METHOD_TOGGLE_SURFACE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_TOGGLE_SURFACE;
pub const METHOD_CLOSE_SURFACE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_CLOSE_SURFACE;
pub const METHOD_FOCUS_SURFACE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_FOCUS_SURFACE;
pub const METHOD_SET_SURFACE_TITLE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_SET_SURFACE_TITLE;
pub const METHOD_SET_SURFACE_BOUNDS: u32 = generated::NVE_MOD_APP_SCENE_METHOD_SET_SURFACE_BOUNDS;
pub const METHOD_SET_SURFACE_STATE: u32 = generated::NVE_MOD_APP_SCENE_METHOD_SET_SURFACE_STATE;
pub const METHOD_REANCHOR_FLYOUT: u32 = generated::NVE_MOD_APP_SCENE_METHOD_REANCHOR_FLYOUT;
pub const METHOD_RESPOND_CLOSE_REQUEST: u32 =
    generated::NVE_MOD_APP_SCENE_METHOD_RESPOND_CLOSE_REQUEST;
pub const METHOD_LIST_DISPLAYS: u32 = generated::NVE_MOD_APP_SCENE_METHOD_LIST_DISPLAYS;

pub const EVENT_SURFACE_LIFECYCLE: u32 = generated::NVE_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE;
pub const EVENT_SURFACE_BOUNDS_CHANGED: u32 =
    generated::NVE_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED;
pub const EVENT_SURFACE_STATE_CHANGED: u32 =
    generated::NVE_MOD_APP_SCENE_EVENT_SURFACE_STATE_CHANGED;
pub const EVENT_DISPLAYS_CHANGED: u32 = generated::NVE_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED;
pub const EVENT_PRESENCE_CHANGED: u32 = generated::NVE_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED;

const _: () = {
    assert!(NVE_MOD_APP_SCENE_SERVICE_ID.raw() == 0x001A);
    assert!(SLOT_APP_SCENE.raw() == 9);

    assert!(size_of::<AppSceneCapabilities>() == 12);
    assert!(offset_of!(AppSceneCapabilities, supports_multi_surface) == 0);
    assert!(offset_of!(AppSceneCapabilities, supports_app_badge) == 8);
    assert!(offset_of!(AppSceneCapabilities, reserved2) == 11);

    assert!(size_of::<ScreenRect>() == 16);
    assert!(offset_of!(ScreenRect, x) == 0);
    assert!(offset_of!(ScreenRect, y) == 4);
    assert!(offset_of!(ScreenRect, width) == 8);
    assert!(offset_of!(ScreenRect, height) == 12);

    assert!(size_of::<Size2f>() == 8);
    assert!(offset_of!(Size2f, width) == 0);
    assert!(offset_of!(Size2f, height) == 4);

    assert!(size_of::<DisplayInfo>() == 44);
    assert!(offset_of!(DisplayInfo, display_id) == 0);
    assert!(offset_of!(DisplayInfo, work_x) == 20);
    assert!(offset_of!(DisplayInfo, scale_factor) == 36);
    assert!(offset_of!(DisplayInfo, is_primary) == 40);

    assert!(size_of::<SurfaceBoundsUpdate>() == 24);
    assert!(offset_of!(SurfaceBoundsUpdate, surface_id) == 0);
    assert!(offset_of!(SurfaceBoundsUpdate, scale_factor) == 20);
};

/// Typed discriminant for `NVE_MOD_APP_SCENE_SERVICE_ID` push events.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, nve_abi::ReprEnum)]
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

/// Direct typed push event emitted by `NVE_MOD_APP_SCENE_SERVICE_ID`.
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
    /// Parses a `NVE_MOD_APP_SCENE_SERVICE_ID` Direct-FFI push event into [`AppSceneEvent`].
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
        spec.flags = (WindowFlags::RESIZABLE | WindowFlags::ALWAYS_ON_TOP).bits();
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
        spec.flags = WindowFlags::ALWAYS_ON_TOP.bits();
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
        spec.flags = WindowFlags::ALWAYS_ON_TOP.bits();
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

    /// Attaches opaque binary initial props delivered via `NveComponentApi::set_props`.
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

/// Direct typed in-process backend for multi-surface app scene lifecycle & displays.
pub trait AppSceneBackend: Send + Sync {
    fn capabilities(&self) -> Result<AppSceneCapabilities, ServiceError>;
    fn set_app_presence(&self, presence: AppPresence) -> Result<(), ServiceError>;
    fn set_app_badge(&self, label: Option<String>) -> Result<(), ServiceError>;
    fn request_app_quit(&self) -> Result<(), ServiceError>;
    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<SurfaceId, ServiceError>;
    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<SurfaceId>, ServiceError>;
    fn close_surface(&self, surface_id: SurfaceId, force: bool) -> Result<(), ServiceError>;
    fn focus_surface(&self, surface_id: SurfaceId) -> Result<(), ServiceError>;
    fn set_surface_title(&self, surface_id: SurfaceId, title: String) -> Result<(), ServiceError>;
    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
    ) -> Result<(), ServiceError>;
    fn set_surface_state(&self, surface_id: SurfaceId, state: SceneState)
        -> Result<(), ServiceError>;
    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), ServiceError>;
    fn respond_close_request(&self, surface_id: SurfaceId, allow: bool)
        -> Result<(), ServiceError>;
    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError>;
}

impl ServiceSlot for dyn AppSceneBackend {
    const SLOT: ServiceSlotId = SLOT_APP_SCENE;
}

struct OwnedBackendAdapter<B: AppSceneBackend + ?Sized>(Arc<B>);

impl<B: AppSceneBackend + ?Sized> generated::AppSceneBackend for OwnedBackendAdapter<B> {
    fn capabilities(&self) -> Result<AppSceneCapabilities, NveModStatus> {
        self.0.capabilities().map_err(NveModStatus::from)
    }

    fn set_app_presence(&self, presence: AppPresence) -> Result<(), NveModStatus> {
        self.0
            .set_app_presence(presence)
            .map_err(NveModStatus::from)
    }

    fn set_app_badge(&self, label: Option<String>) -> Result<(), NveModStatus> {
        self.0.set_app_badge(label).map_err(NveModStatus::from)
    }

    fn request_app_quit(&self) -> Result<(), NveModStatus> {
        self.0.request_app_quit().map_err(NveModStatus::from)
    }

    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NveModStatus> {
        self.0
            .open_surface(spec)
            .map(SurfaceId::raw)
            .map_err(NveModStatus::from)
    }

    fn toggle_surface(&self, spec: SurfaceOpenSpec) -> Result<Option<u32>, NveModStatus> {
        self.0
            .toggle_surface(spec)
            .map(|opt| opt.map(SurfaceId::raw))
            .map_err(NveModStatus::from)
    }

    fn close_surface(&self, surface_id: u32, force: bool) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0
            .close_surface(sid, force)
            .map_err(NveModStatus::from)
    }

    fn focus_surface(&self, surface_id: u32) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0.focus_surface(sid).map_err(NveModStatus::from)
    }

    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0
            .set_surface_title(sid, title.to_owned())
            .map_err(NveModStatus::from)
    }

    fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0
            .set_surface_bounds(sid, bounds)
            .map_err(NveModStatus::from)
    }

    fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0
            .set_surface_state(sid, state)
            .map_err(NveModStatus::from)
    }

    fn reanchor_flyout(&self, spec: FlyoutReanchorSpec) -> Result<(), NveModStatus> {
        self.0.reanchor_flyout(spec).map_err(NveModStatus::from)
    }

    fn respond_close_request(&self, surface_id: u32, allow: bool) -> Result<(), NveModStatus> {
        let sid = validate_surface_id(surface_id).map_err(NveModStatus::from)?;
        self.0
            .respond_close_request(sid, allow)
            .map_err(NveModStatus::from)
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NveModStatus> {
        self.0.list_displays().map_err(NveModStatus::from)
    }
}

/// Wraps an [`Arc<B>`] implementing [`AppSceneBackend`] into a Direct-FFI [`OwnedHostOps`].
pub fn box_app_scene_backend_host_ops<B: AppSceneBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModAppSceneHostOps> {
    box_app_scene_host_ops(Arc::new(OwnedBackendAdapter(backend)))
}
