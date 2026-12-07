//! Cross-target multi-surface & popup window coordination for web hosts.
//!
//! Coordinates multiple independent [`WebAppSession`] surfaces alongside [`WindowManager`]
//! lifecycle rules, popup window feature formatting, graceful popup-blocker errors, and
//! direct typed [`WindowCommand`] / [`WindowLifecycleEvent`] synchronization.

use std::collections::BTreeMap;
use std::fmt;

use nativeview_abi::SurfaceId;
use nativeview_interop::{
    SurfacePresentation, WindowCommand, WindowDescriptor, WindowError, WindowLifecycleEvent,
    WindowManager,
};

use crate::session::WebAppSession;

/// Default `BroadcastChannel` name used to synchronize window state across browser windows.
pub const DEFAULT_WINDOW_SYNC_CHANNEL: &str = "nv-window-sync-v1";

/// Validated specification for opening a secondary browser popup window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupWindowSpec {
    /// Non-null [`SurfaceId`] mounted inside the popup window.
    pub surface_id: SurfaceId,
    /// Document/window title for the popup.
    pub title: String,
    /// Initial popup width in logical CSS pixels (`> 0`).
    pub width: u32,
    /// Initial popup height in logical CSS pixels (`> 0`).
    pub height: u32,
    /// `BroadcastChannel` name used to synchronize window commands.
    pub channel_name: String,
}

impl PopupWindowSpec {
    /// Validates inputs and builds a [`PopupWindowSpec`] using [`DEFAULT_WINDOW_SYNC_CHANNEL`].
    pub fn new(
        surface_id: SurfaceId,
        title: impl Into<String>,
        width: u32,
        height: u32,
    ) -> Result<Self, PopupWindowError> {
        if surface_id.is_null() {
            return Err(PopupWindowError::InvalidSurfaceId);
        }
        if width == 0 || height == 0 {
            return Err(PopupWindowError::InvalidDimensions { width, height });
        }
        Ok(Self {
            surface_id,
            title: title.into(),
            width,
            height,
            channel_name: DEFAULT_WINDOW_SYNC_CHANNEL.to_owned(),
        })
    }

    /// Returns the deterministic `window.open` target name (`nv-surface-<id>`).
    pub fn target_name(&self) -> String {
        format!("nv-surface-{}", self.surface_id.raw())
    }

    /// Returns the DOM mount-root element ID inside the popup document.
    pub fn mount_root_id(&self) -> String {
        format!("nv-popup-root-{}", self.surface_id.raw())
    }

    /// Formats the `window.open` feature string (`popup=yes,width=...,height=...`).
    pub fn format_window_features(&self) -> String {
        format!(
            "popup=yes,width={},height={},resizable=yes,scrollbars=yes",
            self.width, self.height
        )
    }

    /// Converts this spec into a [`SurfacePresentation::SecondaryWindow`] descriptor.
    pub fn to_presentation(&self, parent: Option<SurfaceId>) -> SurfacePresentation {
        SurfacePresentation::SecondaryWindow {
            parent,
            modal: false,
            descriptor: WindowDescriptor::new(
                self.title.clone(),
                self.width as f32,
                self.height as f32,
            ),
        }
    }
}

/// Errors produced by multi-surface mounting, popup creation, or `BroadcastChannel` sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupWindowError {
    /// A null or zero [`SurfaceId`] was supplied.
    InvalidSurfaceId,
    /// Popup `width` or `height` was zero.
    InvalidDimensions {
        /// Requested popup width.
        width: u32,
        /// Requested popup height.
        height: u32,
    },
    /// The requested [`SurfaceId`] is already mounted.
    DuplicateSurface(SurfaceId),
    /// The browser's popup blocker prevented `window.open`.
    PopupBlocked {
        /// Surface ID whose popup was blocked.
        surface_id: SurfaceId,
        /// Requested popup title.
        title: String,
    },
    /// `BroadcastChannel` API is unavailable or failed to initialize.
    BroadcastChannelUnavailable(String),
    /// Underlying [`WindowManager`] validation or lifecycle error.
    WindowManager(WindowError),
}

impl fmt::Display for PopupWindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSurfaceId => write!(f, "surface_id must be non-zero"),
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid popup dimensions {width}x{height} (must be > 0)")
            }
            Self::DuplicateSurface(sid) => write!(f, "surface {sid} is already mounted"),
            Self::PopupBlocked { surface_id, title } => write!(
                f,
                "browser popup blocker prevented opening window '{title}' for surface {surface_id}; allow popups for this origin or invoke from a user gesture"
            ),
            Self::BroadcastChannelUnavailable(msg) => {
                write!(f, "BroadcastChannel unavailable: {msg}")
            }
            Self::WindowManager(err) => write!(f, "window manager error: {err}"),
        }
    }
}

impl std::error::Error for PopupWindowError {}

impl From<WindowError> for PopupWindowError {
    fn from(value: WindowError) -> Self {
        Self::WindowManager(value)
    }
}

/// Cross-target multi-surface web host pairing independent [`WebAppSession`]s with [`WindowManager`]
/// lifecycle state and direct typed [`WindowCommand`] / [`WindowLifecycleEvent`] APIs.
pub struct WebMultiWindowHost {
    sessions: BTreeMap<SurfaceId, WebAppSession>,
    window_manager: WindowManager,
}

impl Default for WebMultiWindowHost {
    fn default() -> Self {
        Self::new()
    }
}

impl WebMultiWindowHost {
    /// Creates an empty multi-window web host.
    pub fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
            window_manager: WindowManager::new(),
        }
    }

    /// Registers `session` under `surface_id` with `presentation` in the [`WindowManager`].
    pub fn mount_surface(
        &mut self,
        surface_id: SurfaceId,
        session: WebAppSession,
        presentation: SurfacePresentation,
    ) -> Result<SurfaceId, PopupWindowError> {
        if surface_id.is_null() {
            return Err(PopupWindowError::InvalidSurfaceId);
        }
        if self.sessions.contains_key(&surface_id) {
            return Err(PopupWindowError::DuplicateSurface(surface_id));
        }
        let opened = self.window_manager.open_window(surface_id, presentation)?;
        self.sessions.insert(surface_id, session);
        Ok(opened)
    }

    /// Closes `surface_id` (and any owned child surfaces) and returns all unmounted surface IDs.
    pub fn unmount_surface(&mut self, surface_id: SurfaceId) -> Vec<SurfaceId> {
        if !self.window_manager.contains(surface_id) {
            return if self.sessions.remove(&surface_id).is_some() {
                vec![surface_id]
            } else {
                Vec::new()
            };
        }
        let closed = self
            .window_manager
            .close_window(surface_id)
            .unwrap_or_default();
        for &sid in &closed {
            self.sessions.remove(&sid);
        }
        closed
    }

    /// Returns a shared reference to the [`WebAppSession`] for `surface_id`, if mounted.
    pub fn session(&self, surface_id: SurfaceId) -> Option<&WebAppSession> {
        self.sessions.get(&surface_id)
    }

    /// Returns a mutable reference to the [`WebAppSession`] for `surface_id`, if mounted.
    pub fn session_mut(&mut self, surface_id: SurfaceId) -> Option<&mut WebAppSession> {
        self.sessions.get_mut(&surface_id)
    }

    /// Returns all currently mounted [`SurfaceId`]s in ascending order.
    pub fn active_surface_ids(&self) -> Vec<SurfaceId> {
        self.sessions.keys().copied().collect()
    }

    /// Returns the number of currently mounted surfaces.
    pub fn surface_count(&self) -> usize {
        self.sessions.len()
    }

    /// Returns a shared reference to the underlying [`WindowManager`].
    pub fn window_manager(&self) -> &WindowManager {
        &self.window_manager
    }

    /// Returns a mutable reference to the underlying [`WindowManager`].
    pub fn window_manager_mut(&mut self) -> &mut WindowManager {
        &mut self.window_manager
    }

    /// Applies a single [`WindowCommand`] to the window manager.
    pub fn apply_window_command(
        &mut self,
        command: WindowCommand,
    ) -> Result<Option<SurfaceId>, PopupWindowError> {
        Ok(self.window_manager.apply_command(command)?)
    }

    /// Applies a batch of [`WindowCommand`]s, returning the number applied.
    pub fn apply_window_commands(
        &mut self,
        commands: &[WindowCommand],
    ) -> Result<usize, PopupWindowError> {
        self.window_manager.apply_commands(commands)?;
        Ok(commands.len())
    }

    /// Drains all pending [`WindowLifecycleEvent`]s emitted by the window manager.
    pub fn drain_lifecycle_events(&mut self) -> Vec<WindowLifecycleEvent> {
        self.window_manager.drain_events()
    }
}

/// Registers `surface_id` in `mgr` if not already tracked (reusing existing entries on remount).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn register_mounted_window(
    mgr: &mut WindowManager,
    surface_id: SurfaceId,
    title: &str,
    width: f32,
    height: f32,
) -> Option<SurfaceId> {
    if mgr.contains(surface_id) {
        return Some(surface_id);
    }
    let desc = WindowDescriptor::new(title, width.max(1.0), height.max(1.0));
    let pres = if mgr.is_empty() {
        SurfacePresentation::PrimaryWindow(desc)
    } else {
        SurfacePresentation::SecondaryWindow {
            parent: None,
            modal: false,
            descriptor: desc,
        }
    };
    mgr.open_window(surface_id, pres).ok()
}

/// Closes `handle` in `mgr` during shell teardown unless `unregister_window` is `false`
/// (same-`surface_id` replacement where the window entry is already reused).
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn teardown_window_handle(
    mgr: &mut WindowManager,
    handle: Option<SurfaceId>,
    unregister_window: bool,
) {
    if unregister_window
        && let Some(id) = handle
    {
        let _ = mgr.close_window(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teardown_window_handle_unregisters_on_remove_and_preserves_on_replace() {
        let mut mgr = WindowManager::new();
        let s1 = SurfaceId::new(1, 0);
        let s2 = SurfaceId::new(2, 0);

        let h1 = register_mounted_window(&mut mgr, s1, "Primary", 800.0, 600.0);
        let h2 = register_mounted_window(&mut mgr, s2, "Secondary", 400.0, 300.0);
        assert_eq!(h1, Some(s1));
        assert_eq!(h2, Some(s2));
        assert!(mgr.contains(s1));
        assert!(mgr.contains(s2));

        // Same-surface replacement reuses the entry and tears down the old shell with false.
        let h2_reused = register_mounted_window(&mut mgr, s2, "Secondary v2", 400.0, 300.0);
        assert_eq!(h2_reused, Some(s2));
        teardown_window_handle(&mut mgr, h2, false);
        assert!(mgr.contains(s2), "replacement teardown must keep reused window handle");

        // `remove_active_shell` tears down with `unregister_window = true`, leaving zero leak.
        teardown_window_handle(&mut mgr, h2_reused, true);
        assert!(!mgr.contains(s2), "remove_active_shell must unregister window handle");
        assert!(mgr.contains(s1));

        // Remounting s2 after removal succeeds cleanly.
        assert_eq!(register_mounted_window(&mut mgr, s2, "Secondary v3", 400.0, 300.0), Some(s2));
        teardown_window_handle(&mut mgr, Some(s2), true);
        teardown_window_handle(&mut mgr, h1, true);
        assert!(mgr.is_empty(), "all torn-down shells must leave WindowManager empty");
    }

    #[test]
    fn popup_spec_validates_inputs_and_formats_features_and_blocker_error() {
        assert_eq!(
            PopupWindowSpec::new(SurfaceId::NULL, "Bad", 400, 300),
            Err(PopupWindowError::InvalidSurfaceId)
        );
        assert_eq!(
            PopupWindowSpec::new(SurfaceId::new(0, 1), "BadGen", 400, 300),
            Err(PopupWindowError::InvalidSurfaceId)
        );
        assert_eq!(
            PopupWindowSpec::new(SurfaceId::new(2, 0), "Bad", 0, 300),
            Err(PopupWindowError::InvalidDimensions { width: 0, height: 300 })
        );

        let spec = PopupWindowSpec::new(SurfaceId::new(7, 0), "Panel", 480, 640).unwrap();
        assert_eq!(spec.target_name(), "nv-surface-7");
        assert_eq!(spec.mount_root_id(), "nv-popup-root-7");
        assert_eq!(
            spec.format_window_features(),
            "popup=yes,width=480,height=640,resizable=yes,scrollbars=yes"
        );

        let blocked = PopupWindowError::PopupBlocked {
            surface_id: SurfaceId::new(7, 0),
            title: "Panel".into(),
        };
        let msg = blocked.to_string();
        assert!(msg.contains("popup blocker"));
        assert!(msg.contains("Panel"));
        assert!(msg.contains("surface(7,0)"));
    }
}
