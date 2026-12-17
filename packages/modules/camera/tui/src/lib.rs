//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-camera` (`nv.camera.preview`).
//!
//! Presents live CPU-mappable camera frames (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`) from
//! [`CameraFrameHub`] through [`TuiPainter::paint_raster_keyed`] with orientation rotation,
//! horizontal mirroring, object-fit (`Cover`/`Contain`/`Fill`), stdout-backpressure frame dropping,
//! streaming-gated [`TuiTableSystem::is_time_varying`], and a status placeholder when no camera
//! stream is active.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, BorderGlyphs, CellAttrs, CellMetrics, CellRect, PixelBuffer, ScratchLease,
    TuiBackend, TuiPainter, TuiTableRegistry, TuiTableSystem,
};
pub use nativeview_camera::{camera_session_texture_id, CameraFrameHub, CAMERA_TEXTURE_ID_TAG};
use nativeview_camera::CameraPreviewTable;
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_media_fit::compute_placement;
use nativeview_resources::external_frame::{extract_transformed_rgba8, with_decoded_cpu_frame};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

const CAM_BG_DARK: ColorRgba = ColorRgba::rgb(16, 20, 28);
const CAM_BG_LIGHT: ColorRgba = ColorRgba::rgb(236, 241, 248);
const CAM_BORDER_DARK: ColorRgba = ColorRgba::rgb(71, 85, 105);
const CAM_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(148, 163, 184);
const CAM_FG_DARK: ColorRgba = ColorRgba::rgb(226, 232, 240);
const CAM_FG_LIGHT: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Dynamic cell-multiple [`LeafMeasureHook`] for `nv.camera.preview` nodes on terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct CameraTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for CameraTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl CameraTuiMeasureHook {
    /// Creates a camera measure hook using `metrics` as fallback when `ctx.text_measurer` is
    /// absent.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for CameraTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let _row = ctx.store.try_row::<CameraPreviewTable>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(32.0f32, |w| (w / cw).round().max(1.0));
        let rows = ctx
            .known_dimensions
            .height
            .filter(|h| h.is_finite() && *h > 0.0)
            .map_or(10.0f32, |h| (h / ch).round().max(1.0));

        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

#[derive(Default)]
struct CameraScratch {
    decode: Vec<u8>,
    rgba: Vec<u8>,
}

/// [`TuiTableSystem`] painting [`CameraPreviewTable`] (`nv.camera.preview`) nodes via
/// `PixelPresenter`.
#[derive(Clone)]
pub struct CameraTuiSystem {
    hub: Arc<CameraFrameHub>,
    scratch: Arc<Mutex<CameraScratch>>,
}

impl Default for CameraTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl CameraTuiSystem {
    /// Creates a [`CameraTuiSystem`] backed by [`CameraFrameHub::shared()`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_hub(CameraFrameHub::shared())
    }

    /// Creates a [`CameraTuiSystem`] bound to `hub`.
    #[must_use]
    pub fn with_hub(hub: Arc<CameraFrameHub>) -> Self {
        Self {
            hub,
            scratch: Arc::new(Mutex::new(CameraScratch::default())),
        }
    }

    /// Returns the attached [`CameraFrameHub`].
    #[inline]
    pub fn hub(&self) -> &Arc<CameraFrameHub> {
        &self.hub
    }
}

fn paint_camera_placeholder(
    painter: &mut TuiPainter<'_>,
    stage: CellRect,
    session_id: u32,
    streaming: bool,
) {
    let dark = painter.is_dark_color_scheme();
    let bg = if dark { CAM_BG_DARK } else { CAM_BG_LIGHT };
    let border = if dark {
        CAM_BORDER_DARK
    } else {
        CAM_BORDER_LIGHT
    };
    let fg = ensure_min_contrast(if dark { CAM_FG_DARK } else { CAM_FG_LIGHT }, bg, 4.5);
    painter.fill_rect(stage, bg);
    if stage.width >= 3 && stage.height >= 3 {
        painter.stroke_border(stage, BorderGlyphs::ROUNDED, border, CellAttrs::NONE);
    }

    let inner = if stage.width >= 3 && stage.height >= 3 {
        CellRect::new(stage.x + 1, stage.y + 1, stage.width - 2, stage.height - 2)
    } else {
        stage
    };
    let title = if session_id == 0 {
        "No Camera"
    } else {
        "Camera Preview"
    };
    let status = if session_id == 0 {
        "Disconnected"
    } else if streaming {
        "● Starting stream..."
    } else {
        "Idle"
    };
    if inner.height >= 2 {
        let cy = inner.y + inner.height / 2;
        painter.draw_text_centered(
            CellRect::new(inner.x, cy - 1, inner.width, 1),
            title,
            fg,
            CellAttrs::BOLD,
        );
        painter.draw_text_centered(
            CellRect::new(inner.x, cy, inner.width, 1),
            status,
            fg,
            CellAttrs::DIM,
        );
    } else {
        painter.draw_text_centered(inner, title, fg, CellAttrs::BOLD);
    }
}

impl CompositorTableSystem for CameraTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        CameraPreviewTable::slot()
    }

    #[inline]
    fn paint_phase(&self) -> PluginPaintPhase {
        PluginPaintPhase::BeforeBorders
    }

    #[inline]
    fn watched_slots(&self) -> TableSet {
        TableSet(Layout::slot().bit() | Visual::slot().bit() | Typography::slot().bit())
    }
}

impl TuiTableSystem for CameraTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    #[inline]
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<CameraPreviewTable>(node)
            .is_some_and(|row| row.session_id() != 0 && self.hub.is_streaming(row.session_id()))
    }

    #[inline]
    fn time_varying_state_epoch(&self) -> u64 {
        self.hub.state_epoch()
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return false;
        };
        let stage = painter.content_rect(store, node);
        if stage.is_empty() {
            return false;
        }
        let session_id = row.session_id();
        let streaming = self.hub.is_streaming(session_id);

        if session_id != 0
            && let Some(lease) = self.hub.acquire_session(session_id)
        {
            let raw_frame = lease.frame();
            let frame_turns = ((raw_frame.rotation_deg / 90) & 3) as u8;
            let turns = row.orientation_lock().resolve_quarter_turns(frame_turns);
            let mirror_x = row.mirror().resolve_mirror(raw_frame.is_mirrored());
            let fit = row.fit().to_image_fit();
            let metrics = painter.metrics();
            let cell_aspect = (metrics.cell_width / metrics.cell_height.max(1.0)).max(0.25);
            let stable_key = 0x4341_4D54_0000_0000u64 ^ u64::from(node.raw()).max(1);

            let mut scratch = ScratchLease::take(&self.scratch);
            let CameraScratch { decode, rgba } = &mut *scratch;
            if let Some((dst_rect, out_w, out_h)) = with_decoded_cpu_frame(&lease, decode, |frame| {
                let (ori_w, ori_h) = if turns & 1 == 1 {
                    (frame.height, frame.width)
                } else {
                    (frame.width, frame.height)
                };
                let dst_w_px = f32::from(stage.width) * cell_aspect;
                let dst_h_px = f32::from(stage.height);
                let p = compute_placement(0.0, 0.0, dst_w_px, dst_h_px, ori_w as f32, ori_h as f32, fit)?;
                let wx = (p.src_x.floor().max(0.0) as u32).min(ori_w.saturating_sub(1));
                let wy = (p.src_y.floor().max(0.0) as u32).min(ori_h.saturating_sub(1));
                let ww = (p.src_w.round().max(1.0) as u32).min(ori_w.saturating_sub(wx).max(1));
                let wh = (p.src_h.round().max(1.0) as u32).min(ori_h.saturating_sub(wy).max(1));

                if !extract_transformed_rgba8(&frame, turns, mirror_x, wx, wy, ww, wh, rgba) {
                    return None;
                }
                let dst = stage.fit_placement(p.dst_x, p.dst_y, p.dst_w, p.dst_h, cell_aspect);
                Some((dst, ww, wh))
            }) {
                let bg = if painter.is_dark_color_scheme() {
                    CAM_BG_DARK
                } else {
                    CAM_BG_LIGHT
                };
                if dst_rect != stage {
                    painter.fill_rect(stage, bg);
                }
                let pb = PixelBuffer::new(rgba, out_w, out_h);
                return painter.paint_raster_keyed(dst_rect, stable_key, &pb);
            }
        }

        paint_camera_placeholder(painter, stage, session_id, streaming);
        true
    }
}

/// Registers [`CameraTuiSystem`] (using [`CameraFrameHub::shared()`]) on `registry`.
pub fn register(registry: &mut TuiTableRegistry) {
    registry.register(CameraTuiSystem::new());
}

/// Registers [`CameraTuiSystem`] (using [`CameraFrameHub::shared()`]) and
/// [`CameraTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_hub(backend, CameraFrameHub::shared());
}

/// Registers [`CameraTuiSystem`] bound to `hub` and [`CameraTuiMeasureHook`] on `backend`.
pub fn register_on_with_hub<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    hub: Arc<CameraFrameHub>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(CameraTuiSystem::with_hub(hub));
    backend.register_measure_hook(
        CameraPreviewTable::slot(),
        Arc::new(CameraTuiMeasureHook::new(metrics)),
    );
}
