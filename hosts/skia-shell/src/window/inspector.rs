//! Live Visual Layout Inspector controls and post-scene overlay helpers for [`DesktopSession`].

use nve_abi::NodeId;
use nve_backend_skia::raster::draw_inspector_overlays;
use nve_backend_skia::InspectorFlags;
#[cfg(test)]
use nve_backend_skia::InspectorNodeSnapshot;

use super::session::DesktopSession;
use super::DesktopApp;

impl<A: DesktopApp> DesktopSession<A> {
    /// Returns the active [`InspectorFlags`] (`InspectorFlags::NONE` when disabled).
    #[inline]
    pub fn inspector_flags(&self) -> InspectorFlags {
        self.replica.backend().inspector_flags()
    }

    /// Enables, reconfigures, or disables the live Visual Layout Inspector on this session and
    /// immediately re-rasterizes the overlay pass (without mutating `NodeStore`).
    pub fn set_inspector_flags(&mut self, flags: InspectorFlags) {
        let prev = self.inspector_flags();
        let entering_picker =
            !prev.contains(InspectorFlags::PICKER_MODE) && flags.contains(InspectorFlags::PICKER_MODE);
        if entering_picker {
            let _ = self.cancel_active_pointer_for_picker();
        }
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_inspector_flags_with_store(store, flags);
            if entering_picker {
                backend.inspector_clear_pin();
            }
        }
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
    }

    /// Toggles the Visual Layout Inspector between `InspectorFlags::ALL` and `InspectorFlags::NONE`.
    pub fn toggle_inspector(&mut self) -> InspectorFlags {
        let next = if self.inspector_flags().is_enabled() {
            InspectorFlags::NONE
        } else {
            InspectorFlags::ALL
        };
        self.set_inspector_flags(next);
        next
    }

    /// Updates the hovered inspected node at logical `(x, y)` and re-rasterizes if the target changed.
    pub fn inspector_pick_at(&mut self, x: f32, y: f32) -> Option<NodeId> {
        let prev = self
            .replica
            .backend()
            .inspector_state()
            .and_then(|s| s.hovered_node);
        let hit = {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.inspector_hover_at(store, x, y)
        };
        if hit != prev {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
        }
        hit
    }

    /// Pins the deepest visible node at logical `(x, y)` and exits `PICKER_MODE` (DevTools
    /// click-to-pin semantics so subsequent pointer motion never overwrites or re-rasterizes).
    pub fn inspector_pin_at(&mut self, x: f32, y: f32) -> Option<NodeId> {
        let hit = {
            let (store, backend) = self.replica.store_and_backend_mut();
            let hit = backend.inspector_pin_at(store, x, y);
            let next = backend.inspector_flags().without(InspectorFlags::PICKER_MODE);
            backend.set_inspector_flags_with_store(store, next);
            hit
        };
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
        hit
    }

    /// Exits `PICKER_MODE` if active, or unpins the currently pinned node when picker is inactive.
    /// Returns `true` when Escape was consumed by the inspector.
    pub fn inspector_escape(&mut self) -> bool {
        let flags = self.inspector_flags();
        if !flags.is_enabled() {
            return false;
        }
        if flags.contains(InspectorFlags::PICKER_MODE) {
            let next = flags.without(InspectorFlags::PICKER_MODE);
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_inspector_flags_with_store(store, next);
            backend.inspector_set_hovered_node(None);
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
            return true;
        }
        let had_pin = self
            .replica
            .backend()
            .inspector_state()
            .is_some_and(|s| s.pinned_node.is_some());
        if had_pin {
            let backend = self.replica.backend_mut();
            backend.inspector_clear_pin();
            backend.inspector_set_hovered_node(None);
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
            return true;
        }
        false
    }

    /// Clears transient hovered node highlighting (e.g. on cursor leave or OS window blur).
    pub(super) fn inspector_clear_hover(&mut self) -> bool {
        let Some(state) = self.replica.backend().inspector_state() else {
            return false;
        };
        if state.hovered_node.is_none() {
            return false;
        }
        let had_pin = state.pinned_node.is_some();
        self.replica.backend_mut().inspector_set_hovered_node(None);
        if !had_pin {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
            return true;
        }
        false
    }

    /// Returns a stack-allocated [`InspectorNodeSnapshot`] for `id` (0 heap allocations).
    #[cfg(test)]
    pub fn inspector_snapshot_of(&self, id: NodeId) -> Option<InspectorNodeSnapshot> {
        self.replica
            .backend()
            .inspector_node_snapshot(self.replica.store(), id)
    }

    /// Explicitly selects an inspected node and re-rasterizes (test & tooling helper).
    #[cfg(test)]
    pub fn inspector_set_node(&mut self, id: Option<NodeId>) {
        self.replica.backend_mut().inspector_set_inspected_node(id);
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
    }

    /// Builds the current frame's post-scene inspector overlay list (no-op when disabled).
    pub(super) fn prepare_inspector_overlays(&mut self) {
        let last_us = self.last_frame_telemetry().map_or(0, |t| t.record_us);
        let (store, backend) = self.replica.store_and_backend_mut();
        let _ = backend.build_inspector_overlays(store, last_us);
    }

    /// Draws the built inspector & drag-ghost overlay lists onto `self.pixel_buffer` for software rendering.
    pub(super) fn draw_software_inspector_overlays(&mut self) {
        let scale = self.viewport.scale_factor;
        let backend = self.replica.backend();
        let inspector = backend.inspector_overlays();
        let ghost = self.drag.ghost_overlay();
        if inspector.is_none() && ghost.is_none() {
            return;
        }
        let text_engine = backend.text_engine().clone();
        if let Some(overlays) = inspector {
            draw_inspector_overlays(&mut self.pixel_buffer, scale, overlays, &text_engine);
        }
        if let Some(ghost_overlays) = ghost {
            draw_inspector_overlays(&mut self.pixel_buffer, scale, ghost_overlays, &text_engine);
        }
    }
}
