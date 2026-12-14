//! Window lifecycle state, managed-window metadata, typed commands, events, and errors.

use std::fmt;

use nativeview_abi::SurfaceId;
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use super::{SceneState, SurfacePresentation, WindowDescriptor, WindowRect, WindowState};

/// Lifecycle state of a managed window inside [`super::WindowManager`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum WindowLifecycleState {
    /// Window is open and active.
    Open = 0,
    /// User or host requested close; waiting for [`super::WindowManager::respond_close_request`].
    ClosePending = 1,
    /// Window has been closed and removed.
    Closed = 2,
}

/// Complete state record for one managed surface/window inside [`super::WindowManager`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct ManagedWindow {
    /// Owning surface identifier.
    pub surface_id: SurfaceId,
    /// Presentation mode (`PrimaryWindow`, `FloatingPanel`, `AnchoredFlyout`, `Sheet`, `Headless`, etc.).
    pub presentation: SurfacePresentation,
    /// Current window title, bounds, constraints, state, and flags.
    pub descriptor: WindowDescriptor,
    /// Optional parent window surface ID.
    pub parent_window: Option<SurfaceId>,
    /// Direct child window surface IDs.
    pub children: Vec<SurfaceId>,
    /// Current open / close-pending / closed lifecycle status.
    pub lifecycle: WindowLifecycleState,
    /// Current window/scene visibility state (`Normal`, `Minimized`, `Maximized`, `Fullscreen`, `Hibernated`).
    pub scene_state: SceneState,
    /// Whether this window currently holds OS focus.
    pub focused: bool,
    /// Whether this window blocks focus on its parent while open and non-hibernated.
    pub modal: bool,
    /// Whether closing `parent_window` cascades and closes this child window too.
    pub cascade_close: bool,
}

/// Error returned by [`super::WindowManager`] operations and descriptor validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowError {
    /// Referenced surface does not have an open window.
    WindowNotFound(SurfaceId),
    /// Referenced surface already owns an open managed window.
    SurfaceAlreadyHasWindow(SurfaceId),
    /// Referenced parent surface is missing, closed, or not a windowed presentation.
    ParentSurfaceNotWindow(SurfaceId),
    /// Descriptor, bounds, anchor, or title failed validation.
    InvalidDescriptor(String),
    /// Focusing `target` is blocked by an active modal child window.
    BlockedByModalChild {
        /// Parent window that could not be focused.
        target: SurfaceId,
        /// Deepest active modal child blocking `target`.
        modal_child: SurfaceId,
    },
    /// Attempted to respond to a close request when the window is not in `ClosePending`.
    NotClosePending(SurfaceId),
    /// Attempted to mutate or close an already-closed window.
    WindowAlreadyClosed(SurfaceId),
}

impl fmt::Display for WindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "window error: {self:?}")
    }
}

impl std::error::Error for WindowError {}

/// Typed command dispatched into [`super::WindowManager::apply_command`].
#[derive(Debug, Clone, PartialEq)]
pub enum WindowCommand {
    /// Opens a new managed window or headless scene for `surface_id`.
    OpenWindow {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// Requested presentation mode and descriptor.
        presentation: SurfacePresentation,
    },
    /// Closes `surface_id` and any cascading child windows.
    CloseWindow {
        /// Target surface identifier.
        surface_id: SurfaceId,
    },
    /// Updates the window title text.
    SetTitle {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New UTF-8 title string.
        title: String,
    },
    /// Updates window position and dimensions (clamped to size constraints).
    SetBounds {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New logical window rectangle.
        bounds: WindowRect,
    },
    /// Updates minimum and maximum logical size bounds.
    SetSizeConstraints {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// Optional minimum `(width, height)`.
        min_size: Option<(f32, f32)>,
        /// Optional maximum `(width, height)`.
        max_size: Option<(f32, f32)>,
    },
    /// Transitions the window's [`WindowState`].
    SetWindowState {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// Target window state.
        state: WindowState,
    },
    /// Transitions the surface's [`SceneState`].
    SetSceneState {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// Target scene state.
        state: SceneState,
    },
    /// Moves OS focus to `surface_id`.
    FocusWindow {
        /// Target surface identifier.
        surface_id: SurfaceId,
    },
    /// Toggles native window chrome / titlebar decorations.
    SetDecorations {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// `true` to enable native decorations, `false` for borderless.
        decorated: bool,
    },
    /// Toggles floating always-on-top window level.
    SetAlwaysOnTop {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// `true` to float above regular windows.
        always_on_top: bool,
    },
    /// Approves or cancels a pending [`WindowLifecycleEvent::CloseRequested`].
    RespondCloseRequest {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// `true` to proceed with closing, `false` to cancel and return to `Open`.
        allow: bool,
    },
}

/// Lifecycle notification emitted by [`super::WindowManager`].
#[derive(Debug, Clone, PartialEq)]
pub enum WindowLifecycleEvent {
    /// Window or scene was opened.
    Opened {
        /// Opened surface identifier.
        surface_id: SurfaceId,
        /// Initial logical bounds.
        bounds: WindowRect,
        /// Initial window state.
        state: WindowState,
    },
    /// User/host requested closing `surface_id`; awaiting app approval.
    CloseRequested {
        /// Target surface identifier.
        surface_id: SurfaceId,
    },
    /// Window was closed and removed from the manager.
    Closed {
        /// Closed surface identifier.
        surface_id: SurfaceId,
    },
    /// Window gained or lost focus.
    Focused {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// `true` if now focused, `false` if blurred.
        focused: bool,
    },
    /// Window origin moved in screen coordinates.
    Moved {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New logical X coordinate.
        x: f32,
        /// New logical Y coordinate.
        y: f32,
    },
    /// Window size changed.
    Resized {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New logical width.
        width: f32,
        /// New logical height.
        height: f32,
        /// Active display scale factor.
        scale_factor: f32,
    },
    /// Window [`WindowState`] changed.
    StateChanged {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New window state.
        state: WindowState,
    },
    /// Scene [`SceneState`] changed (including hibernation transitions).
    SceneStateChanged {
        /// Target surface identifier.
        surface_id: SurfaceId,
        /// New scene state.
        state: SceneState,
    },
}
