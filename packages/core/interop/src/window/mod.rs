//! Multi-surface scene & window lifecycle state machine ([`WindowManager`]), surface presentation
//! modes ([`SurfacePresentation`]), zero-alloc flyout anchor placement ([`compute_flyout_rect`]),
//! toggle-close debounce ([`ToggleDebounce`]), and direct typed [`WindowCommand`] /
//! [`WindowLifecycleEvent`] APIs — all keyed directly by [`SurfaceId`].

mod commands;
mod flyout;
mod manager;
mod protocol;

use nativeview_abi::SurfaceId;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

pub use flyout::{
    compute_flyout_placement, compute_flyout_rect, snap_rect_to_scale, BarEdge, FlyoutPlacement,
    ToggleDebounce, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
    DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};
pub use manager::WindowManager;
pub use protocol::{
    ManagedWindow, WindowCommand, WindowError, WindowLifecycleEvent, WindowLifecycleState,
};

/// Optional `(min_size, max_size)` logical `(width, height)` constraint pair.
pub type SizeBounds = (Option<(f32, f32)>, Option<(f32, f32)>);

pub(crate) const MAX_WINDOW_TITLE_BYTES: usize = 16_384;

/// C-compatible logical window position and size rectangle.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct WindowRect {
    /// Left X origin in logical points.
    pub x: f32,
    /// Top Y origin in logical points.
    pub y: f32,
    /// Width in logical points.
    pub width: f32,
    /// Height in logical points.
    pub height: f32,
}

impl Default for WindowRect {
    fn default() -> Self {
        Self::new(0.0, 0.0, 800.0, 600.0)
    }
}

impl WindowRect {
    /// Constructs a [`WindowRect`] from origin `(x, y)` and dimensions `(width, height)`.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    /// Constructs a [`WindowRect`] at `(0, 0)` with dimensions `(width, height)`.
    pub const fn from_size(width: f32, height: f32) -> Self {
        Self::new(0.0, 0.0, width, height)
    }

    /// Validates that all coordinates are finite and dimensions are positive (or `>= 0` when `allow_zero`).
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum WindowState {
    /// Standard visible window.
    #[default]
    Normal = 0,
    /// Minimized / iconified to taskbar or Dock.
    Minimized = 1,
    /// Maximized to the display work area.
    Maximized = 2,
    /// Fullscreen across the entire display.
    Fullscreen = 3,
    /// Hidden with FrameClock paused and GPU swapchain/caches evicted.
    Hibernated = 4,
}

/// Canonical alias matching `app_scene.nv.rs::SceneState`.
pub type SceneState = WindowState;

/// Process presence in OS app switchers, Dock, taskbar, and 0-window lifetime
/// (discriminants match `app_scene.nv.rs::AppPresence`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum AppPresence {
    /// Regular foreground application visible in Dock / taskbar; exits when last window closes.
    #[default]
    Standard = 1,
    /// Background / menu-bar / tray accessory; stays alive with 0 visible windows.
    Accessory = 2,
    /// Promotes to `Standard` while any main window is open and demotes to `Accessory` when only flyouts/headless scenes remain.
    Adaptive = 3,
}

/// Preferred edge relative to a flyout anchor (discriminants match `app_scene.nv.rs::FlyoutEdge`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FlyoutEdge {
    /// Pick edge automatically based on available screen work area and bar edge.
    #[default]
    Auto = 0,
    /// Place flyout above the anchor rectangle.
    Top = 1,
    /// Place flyout below the anchor rectangle.
    Bottom = 2,
    /// Place flyout to the left of the anchor rectangle.
    Left = 3,
    /// Place flyout to the right of the anchor rectangle.
    Right = 4,
}

/// Native window chrome style for an anchored flyout (discriminants match `app_scene.nv.rs::FlyoutChrome`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FlyoutChrome {
    /// Borderless floating panel positioned near the anchor.
    #[default]
    FloatingPanel = 1,
    /// Native OS attached popover (e.g. `NSPopover` arrow chrome).
    AttachedPopover = 2,
}

/// Sizing mode for an anchored flyout (discriminants match `app_scene.nv.rs::FlyoutSizing`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FlyoutSizing {
    /// Use the explicit dimensions from `WindowDescriptor::bounds`.
    #[default]
    Fixed = 1,
    /// Size dynamically to the content's measured intrinsic bounds.
    Intrinsic = 2,
}

/// Dismissal policy for flyouts/panels/sheets (discriminants match `app_scene.nv.rs::DismissPolicy`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum DismissPolicy {
    /// Stay open until explicitly dismissed by application logic.
    #[default]
    Manual = 0,
    /// Automatically dismiss on outside click, focus loss, or Escape.
    Transient = 1,
}

/// Surface backdrop/translucency material (discriminants match `app_scene.nv.rs::SurfaceMaterial`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SurfaceMaterial {
    /// Standard opaque window background.
    #[default]
    Opaque = 0,
    /// Fully transparent alpha-composited surface.
    Transparent = 1,
    /// Translucent popover vibrancy material.
    PopoverVibrancy = 2,
    /// Translucent window backdrop material (Mica/Acrylic/NSVisualEffectView).
    WindowBackdrop = 3,
}

/// Semantic anchor for [`SurfacePresentation::AnchoredFlyout`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum FlyoutAnchor {
    /// Anchored to an OS menu-bar / system-tray status item.
    StatusItem {
        /// Status item identifier registered with the host tray service.
        item_id: u32,
        /// Optional fallback screen rectangle when OS anchor lookup is unavailable.
        fallback_rect: Option<WindowRect>,
    },
    /// Anchored to a rectangle inside another open window surface.
    SurfaceRect {
        /// Parent window surface identifier.
        surface_id: SurfaceId,
        /// Anchor rectangle in `surface_id`'s logical coordinate space.
        rect: WindowRect,
    },
    /// Anchored directly to an absolute screen-space logical rectangle.
    ScreenRect(WindowRect),
}

impl FlyoutAnchor {
    /// Validates that any embedded rectangle and surface reference are well-formed.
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
    /// Bitmask of native OS window behavioral and chrome flags.
    #[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
    pub struct WindowFlags(u32) {
        /// User can interactively resize the window.
        const RESIZABLE = 1 << 0;
        /// Window displays native titlebar and border chrome.
        const DECORATED = 1 << 1;
        /// Window framebuffer supports per-pixel alpha transparency.
        const TRANSPARENT = 1 << 2;
        /// Window floats above regular application windows.
        const ALWAYS_ON_TOP = 1 << 3;
        /// Window blocks interaction with its parent window while open.
        const MODAL = 1 << 4;
        /// Closing this window requests process exit.
        const EXIT_ON_CLOSE = 1 << 5;
        /// Window exposes a user close button.
        const CLOSABLE = 1 << 6;
        /// Window can be minimized by the user.
        const MINIMIZABLE = 1 << 7;
        /// Window can be maximized or zoomed by the user.
        const MAXIMIZABLE = 1 << 8;
    }
}

impl WindowFlags {
    /// Standard desktop window flags (`RESIZABLE | DECORATED | CLOSABLE | MINIMIZABLE | MAXIMIZABLE`).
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

/// Initial and mutable configuration of a managed OS window.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct WindowDescriptor {
    /// Window title string (bounded to `16 KiB`).
    pub title: String,
    /// Initial or current logical position and dimensions.
    pub bounds: WindowRect,
    /// Optional minimum logical `(width, height)`.
    pub min_size: Option<(f32, f32)>,
    /// Optional maximum logical `(width, height)`.
    pub max_size: Option<(f32, f32)>,
    /// Initial or current [`WindowState`].
    pub state: WindowState,
    /// Behavioral and chrome [`WindowFlags`].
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
    /// Creates a [`WindowDescriptor`] with `title` and logical size `(w, h)`.
    pub fn new(title: impl Into<String>, w: f32, h: f32) -> Self {
        Self {
            title: title.into(),
            bounds: WindowRect::from_size(w, h),
            ..Default::default()
        }
    }
    /// Sets the window's logical [`WindowRect`].
    pub fn with_bounds(mut self, b: WindowRect) -> Self {
        self.bounds = b;
        self
    }
    /// Sets the minimum logical `(width, height)`.
    pub fn with_min_size(mut self, w: f32, h: f32) -> Self {
        self.min_size = Some((w, h));
        self
    }
    /// Sets the maximum logical `(width, height)`.
    pub fn with_max_size(mut self, w: f32, h: f32) -> Self {
        self.max_size = Some((w, h));
        self
    }
    /// Sets the initial [`WindowState`].
    pub fn with_state(mut self, s: WindowState) -> Self {
        self.state = s;
        self
    }
    /// Sets the behavioral and chrome [`WindowFlags`].
    pub fn with_flags(mut self, f: WindowFlags) -> Self {
        self.flags = f;
        self
    }
    /// Validates title length, bounds finiteness/positivity, and size constraints.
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

/// How a surface is presented by the host shell (embedded, headless, main window, panel, flyout, or sheet).
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SurfacePresentation {
    /// Embedded inline inside another framework's view hierarchy (no OS window).
    #[default]
    Embedded,
    /// Non-rendered controller surface (`SurfaceId(1)`): zero OS window, zero GPU swapchain,
    /// stays alive at 0 visible windows and never counts toward `Adaptive` visible-scene count.
    Headless,
    /// Application's primary top-level OS window.
    PrimaryWindow(WindowDescriptor),
    /// Additional top-level or parent-owned secondary window.
    SecondaryWindow {
        /// Optional owning parent window surface.
        parent: Option<SurfaceId>,
        /// Whether this secondary window blocks interaction on `parent`.
        modal: bool,
        /// Window title, bounds, constraints, state, and flags.
        descriptor: WindowDescriptor,
    },
    /// Utility or inspector floating panel.
    FloatingPanel {
        /// Optional owning parent window surface.
        parent: Option<SurfaceId>,
        /// Whether the panel floats above regular windows.
        always_on_top: bool,
        /// Whether the panel follows the user across OS virtual desktops/spaces.
        follow_active_space: bool,
        /// Panel title, bounds, constraints, state, and flags.
        descriptor: WindowDescriptor,
    },
    /// Picture-in-picture floating media window.
    PictureInPicture {
        /// Optional owning parent window surface.
        parent: Option<SurfaceId>,
        /// PiP window bounds, constraints, state, and flags.
        descriptor: WindowDescriptor,
    },
    /// Popover or floating panel anchored to a status item, surface rect, or screen rect.
    AnchoredFlyout {
        /// Anchor geometry defining placement origin.
        anchor: FlyoutAnchor,
        /// Fixed vs intrinsic content sizing policy.
        sizing: FlyoutSizing,
        /// Preferred side relative to `anchor`.
        preferred_edge: FlyoutEdge,
        /// Native chrome style (`FloatingPanel` vs `AttachedPopover`).
        chrome: FlyoutChrome,
        /// Manual vs transient outside-click dismissal policy.
        dismiss: DismissPolicy,
        /// Translucent backdrop / vibrancy material.
        material: SurfaceMaterial,
        /// Window bounds, constraints, state, and flags.
        descriptor: WindowDescriptor,
    },
    /// Sheet attached to a required parent window.
    Sheet {
        /// Required parent window surface hosting the sheet.
        parent: SurfaceId,
        /// Sheet bounds, constraints, state, and flags.
        descriptor: WindowDescriptor,
    },
}

impl SurfacePresentation {
    /// Returns `true` for [`Self::Embedded`].
    pub fn is_embedded(&self) -> bool {
        matches!(self, Self::Embedded)
    }
    /// Returns `true` for [`Self::Headless`].
    pub fn is_headless(&self) -> bool {
        matches!(self, Self::Headless)
    }
    /// Returns `true` for any windowed presentation (everything except `Embedded` and `Headless`).
    pub fn is_window(&self) -> bool {
        !matches!(self, Self::Embedded | Self::Headless)
    }
    /// Returns `true` for [`Self::PrimaryWindow`].
    pub fn is_primary(&self) -> bool {
        matches!(self, Self::PrimaryWindow(_))
    }
    /// Returns `true` for scenes that promote `AppPresence::Adaptive` from `Accessory` to `Standard`.
    pub fn promotes_adaptive_presence(&self) -> bool {
        matches!(self, Self::PrimaryWindow(_) | Self::SecondaryWindow { .. })
    }
    /// Returns `true` if this presentation is modal over its parent window.
    pub fn is_modal(&self) -> bool {
        match self {
            Self::SecondaryWindow {
                modal, descriptor, ..
            } => *modal || descriptor.flags.contains(WindowFlags::MODAL),
            Self::Sheet { descriptor, .. } => descriptor.flags.contains(WindowFlags::MODAL),
            _ => false,
        }
    }
    /// Returns `true` if closing the parent window should cascade and close this window too.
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
    /// Returns the owning parent window [`SurfaceId`], if any.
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
    /// Borrows the underlying [`WindowDescriptor`], or `None` for `Embedded`/`Headless`.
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
