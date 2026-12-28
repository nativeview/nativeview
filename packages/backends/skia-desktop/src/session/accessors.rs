//! Read/write accessors and state inspection methods for [`DesktopSession`].

use nativeview_abi::NodeId;
use nativeview_backend_skia::gpu::{FrameTelemetry, GpuBackendKind};
use nativeview_backend_skia::{CursorKind, GpuSurfaceBackend, PixelBuffer, RetainedEditHost};
use nativeview_engine::{LayoutRect, StoreWireReplica, Viewport};
use nativeview_store::NodeStore;

use crate::session::{DesktopSession, ShellSkiaBackend};
use crate::{DesktopApp, LayoutEngineChoice};
use nativeview_engine::TextExchange;

impl<A: DesktopApp> DesktopSession<A> {
    /// Records the [`LayoutEngineChoice`] associated with this session's replica.
    pub fn with_layout_choice(mut self, layout_choice: LayoutEngineChoice) -> Self {
        self.layout_choice = layout_choice;
        self
    }

    /// Returns the monotonic store generation (bumped on keyframe resets / reloads).
    #[inline]
    pub fn store_generation(&self) -> u32 {
        self.store_generation
    }

    /// Returns an immutable reference to the hosted [`DesktopApp`].
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Returns a mutable reference to the hosted [`DesktopApp`].
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Returns the underlying [`ShellSkiaBackend`].
    pub fn backend(&self) -> &ShellSkiaBackend {
        self.replica.backend()
    }

    /// Returns mutable access to the underlying [`ShellSkiaBackend`].
    pub fn backend_mut(&mut self) -> &mut ShellSkiaBackend {
        self.replica.backend_mut()
    }

    /// Returns the replicated [`NodeStore`] of the current frame.
    pub fn store(&self) -> &NodeStore {
        self.replica.store()
    }

    /// Resolves the active pointer [`CursorKind`] (preferring drag-and-drop cursor overrides).
    pub fn active_cursor(&self) -> CursorKind {
        self.drag
            .active_cursor()
            .unwrap_or_else(|| self.replica.backend().current_cursor(self.replica.store()))
    }

    /// Returns the CPU [`PixelBuffer`] populated in [`super::OffscreenMode::Lazy`].
    pub fn pixel_buffer(&self) -> &PixelBuffer {
        &self.pixel_buffer
    }

    /// Returns the raw `NV02` wire bytes of the most recently ingested frame.
    pub fn last_frame_bytes(&self) -> &[u8] {
        &self.last_frame_bytes
    }

    /// Returns the current logical [`Viewport`] and HiDPI scale factor.
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Returns the optional developer HUD status banner text.
    pub fn status_banner(&self) -> Option<&str> {
        self.status_banner.as_deref()
    }

    /// Updates or clears the developer HUD status banner text.
    pub fn set_status_banner(&mut self, banner: Option<String>) {
        if self.status_banner != banner {
            self.status_banner = banner;
            self.pixel_buffer_dirty = true;
        }
    }

    /// Drains queued `HotPatchMsg::DevStatus` messages received from `nv dev` for DevTools forwarding.
    pub fn drain_dev_statuses(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_dev_statuses)
    }

    /// Returns the currently focused [`NodeId`], if any.
    pub fn focused_node(&self) -> Option<NodeId> {
        self.replica.backend().focused_node()
    }

    /// Returns the laid-out [`LayoutRect`] of `node_id` in logical coordinates, if laid out.
    pub fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.replica.backend().layout_tree().layout_of(node_id)
    }

    /// Returns the currently selected plain text inside the focused editable control, if any.
    pub fn selected_text(&self) -> Option<String> {
        self.replica
            .backend()
            .focused_selected_text(self.replica.store())
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect_logical(&self) -> Option<LayoutRect> {
        self.replica.backend().ime_cursor_rect(self.replica.store())
    }

    /// Physical-pixel viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect_physical(&self) -> Option<LayoutRect> {
        let r = self.ime_cursor_rect_logical()?;
        let s = self.viewport.scale_factor;
        Some(LayoutRect {
            x: r.x * s,
            y: r.y * s,
            width: r.width * s,
            height: r.height * s,
        })
    }

    /// Installs a custom [`TextExchange`] clipboard adapter using builder style.
    pub fn with_text_exchange(mut self, exchange: Box<dyn TextExchange>) -> Self {
        self.text_exchange = exchange;
        self
    }

    /// Replaces the active [`TextExchange`] clipboard adapter in place.
    pub fn set_text_exchange(&mut self, exchange: Box<dyn TextExchange>) {
        self.text_exchange = exchange;
    }

    /// Returns mutable access to the active [`TextExchange`] clipboard adapter.
    pub fn text_exchange_mut(&mut self) -> &mut dyn TextExchange {
        self.text_exchange.as_mut()
    }

    /// Returns the [`GpuBackendKind`] of the offscreen surface (or `CpuRaster` when uninitialized).
    pub fn active_backend(&self) -> GpuBackendKind {
        self.gpu_surface
            .as_ref()
            .map_or(GpuBackendKind::CpuRaster, GpuSurfaceBackend::kind)
    }

    /// Returns per-frame telemetry from the most recently presented frame, if any.
    pub fn last_frame_telemetry(&self) -> Option<&FrameTelemetry> {
        self.last_telemetry.as_ref()
    }

    /// Returns the last observed pointer cursor position in logical viewport coordinates.
    pub fn cursor_logical(&self) -> (f32, f32) {
        self.cursor_logical
    }

    /// Returns an immutable reference to the [`StoreWireReplica`].
    pub fn replica(&self) -> &StoreWireReplica<ShellSkiaBackend> {
        &self.replica
    }

    /// Returns a mutable reference to the [`StoreWireReplica`].
    pub fn replica_mut(&mut self) -> &mut StoreWireReplica<ShellSkiaBackend> {
        &mut self.replica
    }

    /// Replaces the [`StoreWireReplica`] backing this session.
    pub fn set_replica(&mut self, replica: StoreWireReplica<ShellSkiaBackend>) {
        self.replica = replica;
        let _ = self.report_host_environment();
    }

    /// Marks the cached offscreen [`PixelBuffer`] dirty so the next raster pass repaints it.
    pub fn mark_pixel_buffer_dirty(&mut self) {
        self.pixel_buffer_dirty = true;
    }

    /// Updates host display/window corner radii on both the local layout engine (for
    /// `CornerRadiusMode::Concentric`) and the mounted app via the canonical zero-alloc
    /// `NV_EVENT_WINDOW_DISPLAY_CORNERS` host push event.
    pub fn set_display_corners(&mut self, corners: nativeview_abi::DisplayCornerRadii) -> bool {
        let clean = corners.sanitized();
        let layout_changed = self.replica.backend_mut().set_display_corners(clean);
        let payload = clean.to_le_bytes();
        const BATCH_LEN: usize = match nativeview_abi::single_record_batch_len(
            nativeview_abi::NV_WINDOW_DISPLAY_CORNERS_BYTES as usize,
        ) {
            Some(n) => n,
            None => 0,
        };
        let mut buf = [0u8; BATCH_LEN];
        let app_handled = match nativeview_abi::encode_single_push_into(
            &mut buf,
            nativeview_abi::NV_SERVICE_WINDOW,
            nativeview_abi::NV_EVENT_WINDOW_DISPLAY_CORNERS,
            &payload,
        ) {
            Ok(batch) => self.app.dispatch_host_batch(batch),
            Err(_) => false,
        };
        if app_handled {
            self.pixel_buffer_dirty = true;
            if self.replica.store().frame() > 0 {
                let _ = self.render_and_rasterize();
            }
        } else if layout_changed {
            self.pixel_buffer_dirty = true;
            if self.replica.store().frame() > 0 {
                let _ = self
                    .replica
                    .commit_changes(&nativeview_store::ChangeSet::default());
            }
        }
        layout_changed || app_handled
    }
}
