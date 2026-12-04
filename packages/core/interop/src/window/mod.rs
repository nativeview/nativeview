//! Multi-surface scene & window lifecycle state machine ([`WindowManager`]), surface presentation
//! modes ([`SurfacePresentation`]), zero-alloc flyout anchor placement ([`compute_flyout_rect`]),
//! toggle-close debounce ([`ToggleDebounce`]), and direct typed [`WindowCommand`] /
//! [`WindowLifecycleEvent`] APIs — all keyed directly by [`SurfaceId`].

mod commands;
mod flyout;
mod manager;

use std::fmt;

use nativeview_abi::SurfaceId;
use serde::{Deserialize, Serialize};

pub use flyout::{
    compute_flyout_placement, compute_flyout_rect, snap_rect_to_scale, BarEdge, FlyoutPlacement,
    ToggleDebounce, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
    DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};
pub use manager::WindowManager;

pub type SizeBounds = (Option<(f32, f32)>, Option<(f32, f32)>);

pub(crate) const MAX_WINDOW_TITLE_BYTES: usize = 16_384;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for WindowRect {
    fn default() -> Self {
        Self::new(0.0, 0.0, 800.0, 600.0)
    }
}

impl WindowRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    pub const fn from_size(width: f32, height: f32) -> Self {
        Self::new(0.0, 0.0, width, height)
    }

    pub fn validate(&self, allow_zero: bool) -> Result<(), WindowError> {
        let min = if allow_zero { 0.0 } else { f32::EPSILON };
        if [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width >= min
            && self.height >= min
        {
            Ok(())
        } else {
            Err(WindowError::InvalidDescriptor("invalid window rect".into()))
        }
    }
}

/// Window / scene lifecycle state (discriminants match `app_scene.nv.rs::SceneState`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum WindowState {
    #[default]
    Normal = 0,
    Minimized = 1,
    Maximized = 2,
    Fullscreen = 3,
    /// Hidden with FrameClock paused and GPU swapchain/caches evicted.
    Hibernated = 4,
}

/// Canonical alias matching `app_scene.nv.rs::SceneState`.
pub type SceneState = WindowState;

/// Process presence in OS app switchers, Dock, taskbar, and 0-window lifetime
/// (discriminants match `app_scene.nv.rs::AppPresence`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum AppPresence {
    #[default]
    Standard = 1,
    Accessory = 2,
    Adaptive = 3,
}

/// Preferred edge relative to a flyout anchor (discriminants match `app_scene.nv.rs::FlyoutEdge`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum FlyoutEdge {
    #[default]
    Auto = 0,
    Top = 1,
    Bottom = 2,
    Left = 3,
    Right = 4,
}

/// Native window chrome style for an anchored flyout (discriminants match `app_scene.nv.rs::FlyoutChrome`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum FlyoutChrome {
    #[default]
    FloatingPanel = 1,
    AttachedPopover = 2,
}

/// Sizing mode for an anchored flyout (discriminants match `app_scene.nv.rs::FlyoutSizing`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum FlyoutSizing {
    #[default]
    Fixed = 1,
    Intrinsic = 2,
}

/// Dismissal policy for flyouts/panels/sheets (discriminants match `app_scene.nv.rs::DismissPolicy`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum DismissPolicy {
    #[default]
    Manual = 0,
    Transient = 1,
}

/// Surface backdrop/translucency material (discriminants match `app_scene.nv.rs::SurfaceMaterial`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, nativeview_abi::ReprEnum)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceMaterial {
    #[default]
    Opaque = 0,
    Transparent = 1,
    PopoverVibrancy = 2,
    WindowBackdrop = 3,
}

/// Semantic anchor for [`SurfacePresentation::AnchoredFlyout`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlyoutAnchor {
    StatusItem {
        item_id: u32,
        fallback_rect: Option<WindowRect>,
    },
    SurfaceRect {
        surface_id: SurfaceId,
        rect: WindowRect,
    },
    ScreenRect(WindowRect),
}

impl FlyoutAnchor {
    pub fn validate(&self) -> Result<(), WindowError> {
        match self {
            Self::StatusItem { fallback_rect, .. } => {
                if let Some(r) = fallback_rect {
                    r.validate(true)?;
                }
                Ok(())
            }
            Self::SurfaceRect { surface_id, rect } => {
                if surface_id.is_null() {
                    return Err(WindowError::InvalidDescriptor(
                        "FlyoutAnchor::SurfaceRect requires non-null surface_id".into(),
                    ));
                }
                rect.validate(true)
            }
            Self::ScreenRect(rect) => rect.validate(true),
        }
    }
}

nativeview_abi::define_bitflags! {
    #[derive(Serialize, Deserialize)]
    pub struct WindowFlags(u32) {
        const RESIZABLE = 1 << 0;
        const DECORATED = 1 << 1;
        const TRANSPARENT = 1 << 2;
        const ALWAYS_ON_TOP = 1 << 3;
        const MODAL = 1 << 4;
        const EXIT_ON_CLOSE = 1 << 5;
        const CLOSABLE = 1 << 6;
        const MINIMIZABLE = 1 << 7;
        const MAXIMIZABLE = 1 << 8;
    }
}

impl WindowFlags {
    pub const fn standard() -> Self {
        Self::RESIZABLE
            .union(Self::DECORATED)
            .union(Self::CLOSABLE)
            .union(Self::MINIMIZABLE)
            .union(Self::MAXIMIZABLE)
    }
}

impl Default for WindowFlags {
    fn default() -> Self {
        Self::standard()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowDescriptor {
    pub title: String,
    pub bounds: WindowRect,
    pub min_size: Option<(f32, f32)>,
    pub max_size: Option<(f32, f32)>,
    pub state: WindowState,
    pub flags: WindowFlags,
}

impl Default for WindowDescriptor {
    fn default() -> Self {
        Self {
            title: "NV Window".to_owned(),
            bounds: WindowRect::default(),
            min_size: None,
            max_size: None,
            state: WindowState::Normal,
            flags: WindowFlags::standard(),
        }
    }
}

impl WindowDescriptor {
    pub fn new(title: impl Into<String>, w: f32, h: f32) -> Self {
        Self {
            title: title.into(),
            bounds: WindowRect::from_size(w, h),
            ..Default::default()
        }
    }
    pub fn with_bounds(mut self, b: WindowRect) -> Self {
        self.bounds = b;
        self
    }
    pub fn with_min_size(mut self, w: f32, h: f32) -> Self {
        self.min_size = Some((w, h));
        self
    }
    pub fn with_max_size(mut self, w: f32, h: f32) -> Self {
        self.max_size = Some((w, h));
        self
    }
    pub fn with_state(mut self, s: WindowState) -> Self {
        self.state = s;
        self
    }
    pub fn with_flags(mut self, f: WindowFlags) -> Self {
        self.flags = f;
        self
    }
    pub fn validate(&self) -> Result<(), WindowError> {
        if self.title.len() > MAX_WINDOW_TITLE_BYTES {
            return Err(WindowError::InvalidDescriptor("title too long".into()));
        }
        self.bounds.validate(false)?;
        validate_constraints(self.min_size, self.max_size)
    }
}

pub(crate) fn validate_constraints(
    min: Option<(f32, f32)>,
    max: Option<(f32, f32)>,
) -> Result<(), WindowError> {
    if min.is_some_and(|(w, h)| !w.is_finite() || !h.is_finite() || w < 0.0 || h < 0.0) {
        return Err(WindowError::InvalidDescriptor("invalid min_size".into()));
    }
    if max.is_some_and(|(w, h)| !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0) {
        return Err(WindowError::InvalidDescriptor("invalid max_size".into()));
    }
    if let (Some((mw, mh)), Some((xw, xh))) = (min, max)
        && (mw > xw || mh > xh)
    {
        return Err(WindowError::InvalidDescriptor(
            "min_size exceeds max_size".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfacePresentation {
    #[default]
    Embedded,
    /// Non-rendered controller surface (`SurfaceId(1)`): zero OS window, zero GPU swapchain,
    /// stays alive at 0 visible windows and never counts toward `Adaptive` visible-scene count.
    Headless,
    PrimaryWindow(WindowDescriptor),
    SecondaryWindow {
        parent: Option<SurfaceId>,
        modal: bool,
        descriptor: WindowDescriptor,
    },
    FloatingPanel {
        parent: Option<SurfaceId>,
        always_on_top: bool,
        follow_active_space: bool,
        descriptor: WindowDescriptor,
    },
    PictureInPicture {
        parent: Option<SurfaceId>,
        descriptor: WindowDescriptor,
    },
    AnchoredFlyout {
        anchor: FlyoutAnchor,
        sizing: FlyoutSizing,
        preferred_edge: FlyoutEdge,
        chrome: FlyoutChrome,
        dismiss: DismissPolicy,
        material: SurfaceMaterial,
        descriptor: WindowDescriptor,
    },
    Sheet {
        parent: SurfaceId,
        descriptor: WindowDescriptor,
    },
}

impl SurfacePresentation {
    pub fn is_embedded(&self) -> bool {
        matches!(self, Self::Embedded)
    }
    pub fn is_headless(&self) -> bool {
        matches!(self, Self::Headless)
    }
    pub fn is_window(&self) -> bool {
        !matches!(self, Self::Embedded | Self::Headless)
    }
    pub fn is_primary(&self) -> bool {
        matches!(self, Self::PrimaryWindow(_))
    }
    /// Returns `true` for scenes that promote `AppPresence::Adaptive` from `Accessory` to `Standard`.
    pub fn promotes_adaptive_presence(&self) -> bool {
        matches!(self, Self::PrimaryWindow(_) | Self::SecondaryWindow { .. })
    }
    pub fn is_modal(&self) -> bool {
        match self {
            Self::SecondaryWindow {
                modal, descriptor, ..
            } => *modal || descriptor.flags.contains(WindowFlags::MODAL),
            Self::Sheet { descriptor, .. } => descriptor.flags.contains(WindowFlags::MODAL),
            _ => false,
        }
    }
    pub fn cascades_with_parent(&self) -> bool {
        matches!(
            self,
            Self::Sheet { .. }
                | Self::AnchoredFlyout {
                    anchor: FlyoutAnchor::SurfaceRect { .. },
                    ..
                }
                | Self::FloatingPanel {
                    parent: Some(_),
                    ..
                }
                | Self::PictureInPicture {
                    parent: Some(_),
                    ..
                }
                | Self::SecondaryWindow {
                    parent: Some(_),
                    modal: true,
                    ..
                }
        )
    }
    pub fn parent_surface(&self) -> Option<SurfaceId> {
        match self {
            Self::Embedded | Self::Headless | Self::PrimaryWindow(_) => None,
            Self::SecondaryWindow { parent, .. }
            | Self::FloatingPanel { parent, .. }
            | Self::PictureInPicture { parent, .. } => *parent,
            Self::AnchoredFlyout {
                anchor: FlyoutAnchor::SurfaceRect { surface_id, .. },
                ..
            } => Some(*surface_id),
            Self::AnchoredFlyout { .. } => None,
            Self::Sheet { parent, .. } => Some(*parent),
        }
    }
    pub fn descriptor(&self) -> Option<&WindowDescriptor> {
        match self {
            Self::Embedded | Self::Headless => None,
            Self::PrimaryWindow(d)
            | Self::SecondaryWindow { descriptor: d, .. }
            | Self::FloatingPanel { descriptor: d, .. }
            | Self::PictureInPicture { descriptor: d, .. }
            | Self::AnchoredFlyout { descriptor: d, .. }
            | Self::Sheet { descriptor: d, .. } => Some(d),
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowLifecycleState {
    Open = 0,
    ClosePending = 1,
    Closed = 2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManagedWindow {
    pub surface_id: SurfaceId,
    pub presentation: SurfacePresentation,
    pub descriptor: WindowDescriptor,
    pub parent_window: Option<SurfaceId>,
    pub children: Vec<SurfaceId>,
    pub lifecycle: WindowLifecycleState,
    pub scene_state: SceneState,
    pub focused: bool,
    pub modal: bool,
    pub cascade_close: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowError {
    WindowNotFound(SurfaceId),
    SurfaceAlreadyHasWindow(SurfaceId),
    ParentSurfaceNotWindow(SurfaceId),
    InvalidDescriptor(String),
    BlockedByModalChild {
        target: SurfaceId,
        modal_child: SurfaceId,
    },
    NotClosePending(SurfaceId),
    WindowAlreadyClosed(SurfaceId),
}

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window error: {self:?}")
    }
}

impl std::error::Error for WindowError {}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowCommand {
    OpenWindow {
        surface_id: SurfaceId,
        presentation: SurfacePresentation,
    },
    CloseWindow {
        surface_id: SurfaceId,
    },
    SetTitle {
        surface_id: SurfaceId,
        title: String,
    },
    SetBounds {
        surface_id: SurfaceId,
        bounds: WindowRect,
    },
    SetSizeConstraints {
        surface_id: SurfaceId,
        min_size: Option<(f32, f32)>,
        max_size: Option<(f32, f32)>,
    },
    SetWindowState {
        surface_id: SurfaceId,
        state: WindowState,
    },
    SetSceneState {
        surface_id: SurfaceId,
        state: SceneState,
    },
    FocusWindow {
        surface_id: SurfaceId,
    },
    SetDecorations {
        surface_id: SurfaceId,
        decorated: bool,
    },
    SetAlwaysOnTop {
        surface_id: SurfaceId,
        always_on_top: bool,
    },
    RespondCloseRequest {
        surface_id: SurfaceId,
        allow: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum WindowLifecycleEvent {
    Opened {
        surface_id: SurfaceId,
        bounds: WindowRect,
        state: WindowState,
    },
    CloseRequested {
        surface_id: SurfaceId,
    },
    Closed {
        surface_id: SurfaceId,
    },
    Focused {
        surface_id: SurfaceId,
        focused: bool,
    },
    Moved {
        surface_id: SurfaceId,
        x: f32,
        y: f32,
    },
    Resized {
        surface_id: SurfaceId,
        width: f32,
        height: f32,
        scale_factor: f32,
    },
    StateChanged {
        surface_id: SurfaceId,
        state: WindowState,
    },
    SceneStateChanged {
        surface_id: SurfaceId,
        state: SceneState,
    },
}
