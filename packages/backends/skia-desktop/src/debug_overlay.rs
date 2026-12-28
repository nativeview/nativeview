//! Optional post-scene visual debug overlay seam for [`DesktopSession`].
//!
//! Runnable shells can inject an external visual layout overlay (such as `nativeview-inspector-skia`)
//! without coupling `nativeview-backend-skia-desktop` to optional capability modules.

use std::any::Any;

use nativeview_abi::{EventBatchBuf, EventFlags, NodeId, ScrubTarget, SurfaceId, TimestampUs};
use nativeview_backend_skia::PaintLayer;
use nativeview_store::{ChangeSet, NodeStore};

use super::session::{DesktopSession, ShellSkiaBackend};
use super::DesktopApp;

/// Result of routing a pointer or keyboard event to a [`TransientOverlayHost`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayInputOutcome {
    /// Whether the overlay consumed the input event (suppressing scene/app dispatch).
    pub consumed: bool,
    /// Whether the overlay's visual state changed and requires repainting.
    pub visual_changed: bool,
}

/// Pluggable per-session interactive top-layer overlay controller (e.g. popup surfaces).
///
/// Decouples `nativeview-backend-skia-desktop` from optional `packages/modules/*` capabilities
/// while supporting input interception, post-commit store synchronization, and post-scene
/// [`PaintLayer`] compositing above the entire retained scene.
pub trait TransientOverlayHost: Send {
    /// Returns `true` when an interactive transient overlay is currently open.
    fn is_open(&self) -> bool;

    /// Attempts to open an overlay for `target` (or its nearest matching ancestor in `store`)
    /// at logical `(x, y)` inside `(view_w, view_h)`, pushing lifecycle events into `events`.
    /// `touch`: a finger asked for it.
    #[allow(clippy::too_many_arguments)]
    fn try_open_at(
        &mut self,
        store: &NodeStore,
        target: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
        touch: bool,
    ) -> bool;

    /// Attempts to open an overlay for `target` (or its nearest matching ancestor in `store`)
    /// at logical `(x, y)` inside `(view_w, view_h)` using live `backend` layout/metrics.
    /// Defaults to [`Self::try_open_at`].
    #[allow(clippy::too_many_arguments)]
    fn try_open_in_backend(
        &mut self,
        _backend: &ShellSkiaBackend,
        store: &NodeStore,
        target: NodeId,
        x: f32,
        y: f32,
        view_w: f32,
        view_h: f32,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
        touch: bool,
    ) -> bool {
        self.try_open_at(store, target, x, y, view_w, view_h, surface, timestamp, events, touch)
    }

    /// The nodes a long press opens this overlay on.
    fn long_press_trigger(&self) -> Option<fn(&NodeStore, NodeId) -> bool> {
        None
    }

    /// Routes a pointer move at logical `(x, y)` while open.
    fn handle_pointer_move(&mut self, x: f32, y: f32) -> OverlayInputOutcome;

    /// Routes a pointer move at logical `(x, y)` with monotonic timestamp `now_ms` while open.
    fn handle_pointer_move_at(&mut self, x: f32, y: f32, _now_ms: u64) -> OverlayInputOutcome {
        self.handle_pointer_move(x, y)
    }

    /// Next timed wakeup needed by an open overlay (e.g. cascading submenu dwell timer).
    fn next_tick_demand(&self, _now_ms: u64) -> nativeview_engine::TickDemand {
        nativeview_engine::TickDemand::Idle
    }

    /// Advances any due overlay timers at monotonic `now_ms`. Returns `true` when visuals changed.
    fn tick(&mut self, _now_ms: u64) -> bool {
        false
    }

    /// Routes a pointer press at logical `(x, y)` with `button` while open, pushing any
    /// resulting events into `events`.
    fn handle_pointer_down(
        &mut self,
        x: f32,
        y: f32,
        button: u8,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> OverlayInputOutcome;

    /// Backend-aware variant of [`Self::handle_pointer_down`] using live `backend` + `store`
    /// transform/clip hit-testing and subtree relayout. Defaults to [`Self::handle_pointer_down`].
    #[allow(clippy::too_many_arguments)]
    fn handle_pointer_down_in_backend(
        &mut self,
        _backend: &ShellSkiaBackend,
        _store: &NodeStore,
        x: f32,
        y: f32,
        button: u8,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> OverlayInputOutcome {
        self.handle_pointer_down(x, y, button, surface, timestamp, events)
    }

    /// What releasing the held pointer that opened the overlay at logical `(x, y)` would activate:
    /// a scene node, or a row of the overlay's own (activated through
    /// [`Self::handle_pointer_down`] at the same point). Asked for on every sample.
    fn scrub_target(&self, _x: f32, _y: f32) -> Option<ScrubTarget> {
        None
    }

    /// Backend-aware variant of [`Self::scrub_target`] using live `backend` + `store`
    /// transform/clip hit-testing. Defaults to [`Self::scrub_target`].
    fn scrub_target_in_backend(
        &self,
        _backend: &ShellSkiaBackend,
        _store: &NodeStore,
        x: f32,
        y: f32,
    ) -> Option<ScrubTarget> {
        self.scrub_target(x, y)
    }

    /// Routes a W3C key name while open, pushing any resulting events into `events`.
    fn handle_key(
        &mut self,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> OverlayInputOutcome;

    /// Backend-aware variant of [`Self::handle_key`] so submenu relayouts recompute live
    /// subtrees (`StretchTarget`, hooks, scale). Defaults to [`Self::handle_key`].
    fn handle_key_in_backend(
        &mut self,
        _backend: &ShellSkiaBackend,
        _store: &NodeStore,
        key: &str,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> OverlayInputOutcome {
        self.handle_key(key, surface, timestamp, events)
    }

    /// Dismisses any open overlay, pushing close events into `events` when supplied.
    fn dismiss(
        &mut self,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: Option<&mut EventBatchBuf>,
    ) -> bool;

    /// Synchronizes an open overlay with committed `store` state, pushing lifecycle or request
    /// events into `events`. Returns `true` when overlay visuals changed.
    fn sync_after_commit(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool;

    /// Backend-aware variant of [`Self::sync_after_commit`] preserving live scale factor,
    /// `MediaEnv`, `TextMeasurer`, `LeafMeasureHook`s, and trigger geometry.
    fn sync_after_commit_in_backend(
        &mut self,
        _backend: &ShellSkiaBackend,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        events: &mut EventBatchBuf,
    ) -> bool {
        self.sync_after_commit(store, surface, timestamp, events)
    }

    /// Prepares the post-scene [`PaintLayer`] snapshot for the current frame; `backend` resolves
    /// the live state-rule styles of scene nodes the overlay paints.
    fn prepare_paint(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, default_is_dark: bool);

    /// Returns the post-scene [`PaintLayer`] to composite above the scene, or `None` when closed.
    fn paint_layer(&self) -> Option<&dyn PaintLayer>;
}

/// Pluggable per-session post-scene visual debug overlay controller.
pub trait DebugOverlayHost: Send {
    /// Returns the active overlay flag bitmask (`0` when disabled).
    fn flags_bits(&self) -> u8;
    /// Returns `true` when any debug overlay flag is enabled.
    fn is_enabled(&self) -> bool {
        self.flags_bits() != 0
    }
    /// Returns `true` when interactive node-picking mode is active.
    fn is_pick_mode(&self) -> bool;
    /// Returns `true` if `(key, code, modifiers)` matches this overlay's toggle shortcut.
    fn is_shortcut(&self, key: &str, code: &str, modifiers: EventFlags) -> bool;
    /// Sets overlay flags and updates backend inspection state against `store`.
    fn set_flags_bits(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, bits: u8);
    /// Sets overlay flags without requiring an active `NodeStore`.
    fn set_flags_bits_no_store(&mut self, backend: &mut ShellSkiaBackend, bits: u8);
    /// Toggles the overlay between disabled and its default enabled flags, returning the new bits.
    fn flip_enabled(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> u8;
    /// Clears transient overlay state (e.g. after a keyframe reset or reload).
    fn reset(&mut self);
    /// Records committed store changes for paint-flash or mutation-heatmap overlays.
    fn record_commit(&mut self, backend: &ShellSkiaBackend, store: &NodeStore, changes: &ChangeSet);
    /// Updates the hovered node under logical `(x, y)` during pick mode.
    fn hover_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    /// Returns the currently hovered node in pick mode, if any.
    fn hovered_node(&self) -> Option<NodeId>;
    /// Pins the node under logical `(x, y)` and exits pick mode.
    fn pin_at(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    /// Handles `Escape` (exiting pick mode or clearing a pinned node); returns `true` if consumed.
    fn handle_escape(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore) -> bool;
    /// Clears transient hover highlight; returns `true` if the hover target changed.
    fn clear_hover(&mut self) -> bool;
    /// Clears any currently pinned node selection.
    fn clear_pin(&mut self);
    /// Programmatically selects or clears the inspected node.
    fn set_selected_node(&mut self, id: Option<NodeId>);
    /// Returns the currently selected/pinned node, if any.
    fn selected_node(&self) -> Option<NodeId> { None }
    /// Programmatically sets or clears the hovered overlay node.
    fn set_hovered_node(&mut self, _id: Option<NodeId>) {}
    /// Returns `(dirty_commits, paint_reemits, layout_commits)` for `id`, if heat tracking is active.
    fn heat_of(&self, _id: NodeId) -> Option<(u32, u32, u32)> { None }
    /// Returns `true` while animated overlay flashes require another frame tick.
    fn needs_next_frame(&self) -> bool {
        false
    }
    /// Advances time-based overlay animations, returning `true` if visuals changed.
    fn advance_frame(&mut self) -> bool {
        false
    }
    /// Prepares cached overlay draw geometry for the current frame given `last_record_us`.
    fn prepare_overlays(&mut self, backend: &mut ShellSkiaBackend, store: &NodeStore, last_record_us: u64);
    /// Returns the [`PaintLayer`] to composite after the scene, or `None` when inactive.
    fn overlay_layer(&self) -> Option<&dyn PaintLayer>;
    /// Downcast hook for shell-specific overlay inspection.
    fn as_any(&self) -> &dyn Any;
    /// Mutable downcast hook for shell-specific overlay mutation.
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

    /// Installs or replaces this session's interactive [`TransientOverlayHost`].
    pub fn set_transient_overlay(&mut self, overlay: Option<Box<dyn TransientOverlayHost>>) {
        let trigger = overlay.as_ref().and_then(|o| o.long_press_trigger());
        self.replica.backend_mut().layout_tree_mut().scene_mut().set_menu_trigger(trigger);
        self.transient_overlay = overlay;
    }

    /// What releasing a held contact at logical `(x, y)` of the open transient overlay would
    /// activate ([`TransientOverlayHost::scrub_target`]).
    pub fn transient_overlay_target(&self, x: f32, y: f32) -> Option<ScrubTarget> {
        self.transient_overlay
            .as_ref()
            .filter(|o| o.is_open())?
            .scrub_target_in_backend(self.replica.backend(), self.replica.store(), x, y)
    }

    /// Returns `true` when an interactive transient overlay is currently open on this session.
    #[inline]
    pub fn has_open_transient_overlay(&self) -> bool {
        self.transient_overlay.as_ref().is_some_and(|o| o.is_open())
    }

    /// Builds the current frame's post-scene debug overlay list (no-op when disabled).
    pub(super) fn prepare_debug_overlays(&mut self) {
        let last_us = self.last_frame_telemetry().map_or(0, |t| t.record_us);
        let (store, backend) = self.replica.store_and_backend_mut();
        self.debug_overlay.prepare_overlays(backend, store, last_us);
    }
}
