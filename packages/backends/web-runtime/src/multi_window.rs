//! Cross-target multi-surface & popup window coordination for web hosts.
//!
//! Coordinates multiple independent [`WebAppSession`] surfaces alongside [`WindowManager`]
//! lifecycle rules, popup window feature formatting, graceful popup-blocker errors, and
//! direct typed [`WindowCommand`] / [`WindowLifecycleEvent`] synchronization.

use std::collections::BTreeMap;
use std::fmt;

use nve_abi::SurfaceId;
use nve_interop::{
    SurfacePresentation, WindowCommand, WindowDescriptor, WindowError, WindowLifecycleEvent,
    WindowManager,
};

use crate::session::WebAppSession;

/// Default `BroadcastChannel` name used to synchronize window state across browser windows.
pub const DEFAULT_WINDOW_SYNC_CHANNEL: &str = "nve-window-sync-v1";

/// Validated specification for opening a secondary browser popup window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupWindowSpec {
    pub surface_id: SurfaceId,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub channel_name: String,
}

impl PopupWindowSpec {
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

    pub fn target_name(&self) -> String {
        format!("nve-surface-{}", self.surface_id.raw())
    }

    pub fn mount_root_id(&self) -> String {
        format!("nve-popup-root-{}", self.surface_id.raw())
    }

    pub fn format_window_features(&self) -> String {
        format!(
            "popup=yes,width={},height={},resizable=yes,scrollbars=yes",
            self.width, self.height
        )
    }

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
    InvalidSurfaceId,
    InvalidDimensions { width: u32, height: u32 },
    DuplicateSurface(SurfaceId),
    PopupBlocked { surface_id: SurfaceId, title: String },
    BroadcastChannelUnavailable(String),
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
    pub fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
            window_manager: WindowManager::new(),
        }
    }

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

    pub fn session(&self, surface_id: SurfaceId) -> Option<&WebAppSession> {
        self.sessions.get(&surface_id)
    }

    pub fn session_mut(&mut self, surface_id: SurfaceId) -> Option<&mut WebAppSession> {
        self.sessions.get_mut(&surface_id)
    }

    pub fn active_surface_ids(&self) -> Vec<SurfaceId> {
        self.sessions.keys().copied().collect()
    }

    pub fn surface_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn window_manager(&self) -> &WindowManager {
        &self.window_manager
    }

    pub fn window_manager_mut(&mut self) -> &mut WindowManager {
        &mut self.window_manager
    }

    pub fn apply_window_command(
        &mut self,
        command: WindowCommand,
    ) -> Result<Option<SurfaceId>, PopupWindowError> {
        Ok(self.window_manager.apply_command(command)?)
    }

    pub fn apply_window_commands(
        &mut self,
        commands: &[WindowCommand],
    ) -> Result<usize, PopupWindowError> {
        self.window_manager.apply_commands(commands)?;
        Ok(commands.len())
    }

    pub fn drain_lifecycle_events(&mut self) -> Vec<WindowLifecycleEvent> {
        self.window_manager.drain_events()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(spec.target_name(), "nve-surface-7");
        assert_eq!(spec.mount_root_id(), "nve-popup-root-7");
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
