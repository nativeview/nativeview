//! Typed command dispatch for [`WindowManager`].

use nativeview_abi::SurfaceId;

use super::manager::WindowManager;
use super::{WindowCommand, WindowError};

impl WindowManager {
    /// Applies a typed [`WindowCommand`] to this manager, returning `Some(surface_id)` when opening a window.
    pub fn apply_command(&mut self, cmd: WindowCommand) -> Result<Option<SurfaceId>, WindowError> {
        match cmd {
            WindowCommand::OpenWindow {
                surface_id,
                presentation,
            } => Ok(Some(self.open_window(surface_id, presentation)?)),
            WindowCommand::CloseWindow { surface_id } => {
                self.close_window(surface_id)?;
                Ok(None)
            }
            WindowCommand::SetTitle { surface_id, title } => {
                self.set_title(surface_id, title)?;
                Ok(None)
            }
            WindowCommand::SetBounds { surface_id, bounds } => {
                self.set_bounds(surface_id, bounds)?;
                Ok(None)
            }
            WindowCommand::SetSizeConstraints {
                surface_id,
                min_size,
                max_size,
            } => {
                self.set_size_constraints(surface_id, min_size, max_size)?;
                Ok(None)
            }
            WindowCommand::SetWindowState { surface_id, state } => {
                self.set_window_state(surface_id, state)?;
                Ok(None)
            }
            WindowCommand::SetSceneState { surface_id, state } => {
                self.set_scene_state(surface_id, state)?;
                Ok(None)
            }
            WindowCommand::FocusWindow { surface_id } => {
                self.focus_window(surface_id)?;
                Ok(None)
            }
            WindowCommand::SetDecorations {
                surface_id,
                decorated,
            } => {
                self.set_decorations(surface_id, decorated)?;
                Ok(None)
            }
            WindowCommand::SetAlwaysOnTop {
                surface_id,
                always_on_top,
            } => {
                self.set_always_on_top(surface_id, always_on_top)?;
                Ok(None)
            }
            WindowCommand::RespondCloseRequest { surface_id, allow } => {
                self.respond_close_request(surface_id, allow)?;
                Ok(None)
            }
        }
    }

    /// Applies a slice of typed [`WindowCommand`]s in FIFO order with zero serialization.
    pub fn apply_commands(
        &mut self,
        cmds: &[WindowCommand],
    ) -> Result<Vec<Option<SurfaceId>>, WindowError> {
        let mut results = Vec::with_capacity(cmds.len());
        for cmd in cmds {
            results.push(self.apply_command(cmd.clone())?);
        }
        Ok(results)
    }
}
