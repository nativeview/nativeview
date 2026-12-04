//! Optional post-scene visual debug overlay seam for [`DesktopSession`].
//!
//! Runnable shells can inject an external visual layout overlay (such as `nativeview-inspector-skia`)
//! without coupling `nativeview-backend-skia-desktop` to optional capability modules.

use std::any::Any;

use nativeview_abi::{EventFlags, NodeId};
use nativeview_backend_skia::PaintLayer;
use nativeview_store::{ChangeSet, NodeStore};

use super::session::{DesktopSession, ShellSkiaBackend};
use super::DesktopApp;

/// Pluggable per-session post-scene visual debug overlay controller.
pub trait DebugOverlayHost: Send {
    fn flags_bits(&self) -> u8;
    fn is_enabled(&self) -> bool {
        self.flags_bits() != 0
    }
    fn is_pick_mode(&self) -> bool;
    fn is_shortcut(&self, key: &str, code: &str, modifiers: EventFlags) -> bool;
    fn set_flags_bits(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, bits: u8);
    fn set_flags_bits_no_store(&mut self, backend: &mut ShellSkiaBackend, bits: u8);
    fn flip_enabled(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> u8;
    fn reset(&mut self);
    fn record_commit(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, changes: &ChangeSet);
    fn hover_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    fn hovered_node(&self) -> Option<NodeId>;
    fn pin_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    fn handle_escape(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> bool;
    fn clear_hover(&mut self) -> bool;
    fn clear_pin(&mut self);
    fn set_selected_node(&mut self, id: Option<NodeId>);
    fn needs_next_frame(&self) -> bool {
        false
    }
    fn advance_frame(&mut self) -> bool {
        false
    }
    fn prepare_overlays(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, last_record_us: u64);
    fn overlay_layer(&self) -> Option<&dyn PaintLayer>;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Zero-overhead no-op overlay used when no visual debug overlay module is attached.
#[derive(Debug, Default)]
pub struct NoopDebugOverlay;

impl DebugOverlayHost for NoopDebugOverlay {
    fn flags_bits(&self) -> u8 { 0 }
    fn is_pick_mode(&self) -> bool { false }
    fn is_shortcut(&self, _key: &str, _code: &str, _modifiers: EventFlags) -> bool { false }
    fn set_flags_bits(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore, _bits: u8) {}
    fn set_flags_bits_no_store(&mut self, _backend: &mut ShellSkiaBackend, _bits: u8) {}
    fn flip_enabled(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore) -> u8 { 0 }
    fn reset(&mut self) {}
    fn record_commit(&mut self, _backend: &ShellSkiaBackend, _store: &NodeStore, _changes: &ChangeSet) {}
    fn hover_at(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore, _x: f32, _y: f32) -> Option<NodeId> { None }
    fn hovered_node(&self) -> Option<NodeId> { None }
    fn pin_at(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore, _x: f32, _y: f32) -> Option<NodeId> { None }
    fn handle_escape(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore) -> bool { false }
    fn clear_hover(&mut self) -> bool { false }
    fn clear_pin(&mut self) {}
    fn set_selected_node(&mut self, _id: Option<NodeId>) {}
    fn prepare_overlays(&mut self, _backend: &mut ShellSkiaBackend, _store: &NodeStore, _last_record_us: u64) {}
    fn overlay_layer(&self) -> Option<&dyn PaintLayer> { None }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Installs an external [`DebugOverlayHost`] implementation on this session.
    pub fn with_debug_overlay(mut self, overlay: Box<dyn DebugOverlayHost>) -> Self {
        self.debug_overlay = overlay;
        self
    }

    /// Installs or replaces the session's [`DebugOverlayHost`] in place.
    pub fn set_debug_overlay(&mut self, overlay: Box<dyn DebugOverlayHost>) {
        self.debug_overlay = overlay;
    }

    /// Borrow the active [`DebugOverlayHost`] for module-specific inspection or tests.
    pub fn debug_overlay(&self) -> &dyn DebugOverlayHost {
        self.debug_overlay.as_ref()
    }

    /// Mutably borrow the active [`DebugOverlayHost`].
    pub fn debug_overlay_mut(&mut self) -> &mut dyn DebugOverlayHost {
        self.debug_overlay.as_mut()
    }

    /// Returns the active debug overlay flags bitmask (`0` when disabled).
    #[inline]
    pub fn debug_overlay_flags_bits(&self) -> u8 {
        self.debug_overlay.flags_bits()
    }

    /// Enables, reconfigures, or disables the visual debug overlay and immediately re-rasterizes.
    pub fn set_debug_overlay_flags_bits(&mut self, bits: u8) {
        let was_pick = self.debug_overlay.is_pick_mode();
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            self.debug_overlay.set_flags_bits(backend, store, bits);
        }
        let now_pick = self.debug_overlay.is_pick_mode();
        if !was_pick && now_pick {
            let _ = self.cancel_active_pointer_for_picker();
            self.debug_overlay.clear_pin();
        }
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
    }

    /// Flips the visual debug overlay between enabled and disabled.
    pub fn flip_debug_overlay(&mut self) -> u8 {
        let next = {
            let (store, backend) = self.replica.store_and_backend_mut();
            self.debug_overlay.flip_enabled(backend, store)
        };
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
        next
    }

    /// Updates the hovered debug target at logical `(x, y)` and re-rasterizes if it changed.
    pub fn debug_overlay_pick_at(&mut self, x: f32, y: f32) -> Option<NodeId> {
        let prev = self.debug_overlay.hovered_node();
        let hit = {
            let (store, backend) = self.replica.store_and_backend_mut();
            self.debug_overlay.hover_at(backend, store, x, y)
        };
        if hit != prev {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
        }
        hit
    }

    /// Pins the deepest visible node at logical `(x, y)` and exits pick mode.
    pub fn debug_overlay_pin_at(&mut self, x: f32, y: f32) -> Option<NodeId> {
        let hit = {
            let (store, backend) = self.replica.store_and_backend_mut();
            self.debug_overlay.pin_at(backend, store, x, y)
        };
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
        hit
    }

    /// Exits pick mode or clears any pinned node on Escape. Returns `true` if consumed.
    pub fn debug_overlay_escape(&mut self) -> bool {
        let consumed = {
            let (store, backend) = self.replica.store_and_backend_mut();
            self.debug_overlay.handle_escape(backend, store)
        };
        if consumed {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
        }
        consumed
    }

    /// Clears transient hover highlighting (e.g. on cursor leave or OS window unfocus).
    pub(super) fn debug_overlay_clear_hover(&mut self) -> bool {
        if self.debug_overlay.clear_hover() {
            self.pixel_buffer_dirty = true;
            self.rasterize_current();
            return true;
        }
        false
    }

    /// Explicitly selects a debug overlay target node and re-rasterizes.
    pub fn debug_overlay_set_node(&mut self, id: Option<NodeId>) {
        self.debug_overlay.set_selected_node(id);
        self.pixel_buffer_dirty = true;
        self.rasterize_current();
    }

    /// Builds the current frame's post-scene debug overlay list (no-op when disabled).
    pub(super) fn prepare_debug_overlays(&mut self) {
        let last_us = self.last_frame_telemetry().map_or(0, |t| t.record_us);
        let (store, backend) = self.replica.store_and_backend_mut();
        self.debug_overlay.prepare_overlays(backend, store, last_us);
    }
}
