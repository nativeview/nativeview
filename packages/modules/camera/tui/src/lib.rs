//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-camera` (`nv.camera.preview`).
//!
//! Presents live CPU-mappable camera frames (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`) from
//! [`CameraTuiFrameHub`] through [`TuiPainter::paint_raster_keyed`] with orientation rotation,
//! horizontal mirroring, object-fit (`Cover`/`Contain`/`Fill`), stdout-backpressure frame dropping,
//! streaming-gated [`TuiTableSystem::is_time_varying`], and a status placeholder when no camera
//! stream is active.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, RwLock};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{
    ensure_min_contrast, BorderGlyphs, CellAttrs, CellMetrics, CellRect, PixelBuffer, TuiBackend,
    TuiPainter, TuiTableRegistry, TuiTableSystem,
};
use nativeview_camera::{
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
};
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_media_fit::{compute_placement, ImageFit};
use nativeview_resources::external_frame::{
    with_decoded_cpu_frame, CpuPixelLayout, ExternalFrameHub, ExternalFrameLease,
    ExternalFrameSource, ExternalMirrorMode, ExternalTextureId, FrameWakeFn,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};

/// High-bit namespace tag isolating camera session [`ExternalTextureId`]s.
pub const CAMERA_TUI_TEXTURE_TAG: u64 = 0x4341_4D00_0000_0000;

const CAM_BG_DARK: ColorRgba = ColorRgba::rgb(16, 20, 28);
const CAM_BG_LIGHT: ColorRgba = ColorRgba::rgb(236, 241, 248);
const CAM_BORDER_DARK: ColorRgba = ColorRgba::rgb(71, 85, 105);
const CAM_BORDER_LIGHT: ColorRgba = ColorRgba::rgb(148, 163, 184);
const CAM_FG_DARK: ColorRgba = ColorRgba::rgb(226, 232, 240);
const CAM_FG_LIGHT: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Maps a camera `session_id` to its namespaced [`ExternalTextureId`] (`0` -> `NONE`).
#[inline]
#[must_use]
pub const fn camera_tui_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(CAMERA_TUI_TEXTURE_TAG | (session_id as u64))
    }
}

/// Shared camera preview frame and streaming-state hub consumed by [`CameraTuiSystem`].
#[derive(Debug, Default)]
pub struct CameraTuiFrameHub {
    frames: ExternalFrameHub,
    active_sessions: RwLock<Vec<u32>>,
}

impl CameraTuiFrameHub {
    /// Creates an empty [`CameraTuiFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`CameraTuiFrameHub`] bound to `waker` so new camera frames wake the terminal loop.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            frames: ExternalFrameHub::with_waker(waker),
            active_sessions: RwLock::new(Vec::new()),
        }
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.frames
            .publish(camera_tui_texture_id(session_id), lease)
    }

    /// Acquires the latest buffered camera frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.frames
            .acquire_latest(camera_tui_texture_id(session_id))
    }

    /// Marks `session_id` as actively streaming (`true`) or stopped (`false`) so
    /// [`CameraTuiSystem::is_time_varying`] ticks only while frames are live.
    pub fn set_streaming(&self, session_id: u32, streaming: bool) {
        if session_id == 0 {
            return;
        }
        let mut sessions = self
            .active_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if streaming {
            if !sessions.contains(&session_id) {
                sessions.push(session_id);
            }
        } else {
            sessions.retain(|&id| id != session_id);
        }
    }

    /// Returns `true` when `session_id` is currently marked as actively streaming.
    #[must_use]
    pub fn is_streaming(&self, session_id: u32) -> bool {
        if session_id == 0 {
            return false;
        }
        self.active_sessions
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active streaming mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.set_streaming(session_id, false);
        self.frames.remove(camera_tui_texture_id(session_id))
    }

    /// Clears all buffered camera frames and active streaming state.
    pub fn clear(&self) {
        self.frames.clear();
        self.active_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl ExternalFrameSource for CameraTuiFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.frames.acquire_latest(id)
    }
}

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
    hub: Arc<CameraTuiFrameHub>,
    scratch: Arc<Mutex<CameraScratch>>,
}

impl Default for CameraTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl CameraTuiSystem {
    /// Creates a [`CameraTuiSystem`] backed by a fresh [`CameraTuiFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_hub(Arc::new(CameraTuiFrameHub::new()))
    }

    /// Creates a [`CameraTuiSystem`] bound to `hub`.
    #[must_use]
    pub fn with_hub(hub: Arc<CameraTuiFrameHub>) -> Self {
        Self {
            hub,
            scratch: Arc::new(Mutex::new(CameraScratch::default())),
        }
    }

    /// Returns the attached [`CameraTuiFrameHub`].
    #[inline]
    pub fn hub(&self) -> &Arc<CameraTuiFrameHub> {
        &self.hub
    }
}

#[inline]
fn resolve_quarter_turns(lock: CameraOrientationLock, frame_turns: u8) -> u8 {
    match lock {
        CameraOrientationLock::Auto => frame_turns & 3,
        CameraOrientationLock::Portrait => 0,
        CameraOrientationLock::LandscapeLeft => 1,
        CameraOrientationLock::PortraitUpsideDown => 2,
        CameraOrientationLock::LandscapeRight => 3,
    }
}

#[inline]
fn resolve_mirror(mode: CameraMirrorMode, frame_mirrored: bool) -> bool {
    let ext = match mode {
        CameraMirrorMode::Auto => ExternalMirrorMode::Auto,
        CameraMirrorMode::Never => ExternalMirrorMode::Never,
        CameraMirrorMode::Always => ExternalMirrorMode::Always,
    };
    ext.resolve(frame_mirrored)
}

#[inline]
fn camera_fit(mode: CameraResizeMode) -> ImageFit {
    match mode {
        CameraResizeMode::Cover => ImageFit::Cover,
        CameraResizeMode::Contain => ImageFit::Contain,
        CameraResizeMode::Fill => ImageFit::Fill,
    }
}

/// Samples the cropped, rotated, and optionally mirrored RGBA8 window from `bytes` into `out`
/// with zero steady-state heap allocations.
#[allow(clippy::too_many_arguments)]
fn transform_camera_window(
    bytes: &[u8],
    src_w: u32,
    src_h: u32,
    stride: usize,
    layout: CpuPixelLayout,
    turns: u8,
    mirror_x: bool,
    win_x: u32,
    win_y: u32,
    win_w: u32,
    win_h: u32,
    out: &mut Vec<u8>,
) -> bool {
    let ow = win_w as usize;
    let oh = win_h as usize;
    let total = match ow.checked_mul(oh).and_then(|n| n.checked_mul(4)) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    let (ori_w, ori_h) = if turns & 1 == 1 {
        (src_h, src_w)
    } else {
        (src_w, src_h)
    };
    if ori_w == 0 || ori_h == 0 {
        return false;
    }

    out.clear();
    if out.capacity() < total {
        out.reserve(total - out.capacity());
    }
    let swap_rb = matches!(layout, CpuPixelLayout::Bgra8Premul | CpuPixelLayout::Bgra8Opaque);

    for dy in 0..win_h {
        let oy = (win_y + dy).min(ori_h - 1);
        for dx in 0..win_w {
            let mut ox = (win_x + dx).min(ori_w - 1);
            if mirror_x {
                ox = (ori_w - 1) - ox;
            }
            let (sx, sy) = match turns & 3 {
                1 => (oy, src_h - 1 - ox),
                2 => (src_w - 1 - ox, src_h - 1 - oy),
                3 => (src_w - 1 - oy, ox),
                _ => (ox, oy),
            };
            let off = (sy as usize)
                .saturating_mul(stride)
                .saturating_add((sx as usize) * 4);
            let Some(px) = bytes.get(off..off + 4) else {
                return false;
            };
            if swap_rb {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            } else {
                out.extend_from_slice(px);
            }
        }
    }
    true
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
            let turns = resolve_quarter_turns(row.orientation_lock(), frame_turns);
            let mirror_x = resolve_mirror(row.mirror(), raw_frame.is_mirrored());
            let fit = camera_fit(row.fit());
            let metrics = painter.metrics();
            let cell_aspect = (metrics.cell_width / metrics.cell_height.max(1.0)).max(0.25);
            let stable_key = 0x4341_4D54_0000_0000u64 ^ u64::from(node.raw()).max(1);

            let mut guard = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
            let CameraScratch { decode, rgba } = &mut *guard;
            if let Some((dst_rect, out_w, out_h)) = with_decoded_cpu_frame(&lease, decode, |frame| {
                let (ori_w, ori_h) = if turns & 1 == 1 {
                    (frame.height, frame.width)
                } else {
                    (frame.width, frame.height)
                };
                let dst_w_px = f32::from(stage.width) * cell_aspect;
                let dst_h_px = f32::from(stage.height);
                let p = compute_placement(0.0, 0.0, dst_w_px, dst_h_px, ori_w, ori_h, fit)?;
                let wx = (p.src_x.floor().max(0.0) as u32).min(ori_w.saturating_sub(1));
                let wy = (p.src_y.floor().max(0.0) as u32).min(ori_h.saturating_sub(1));
                let ww = (p.src_w.round().max(1.0) as u32).min(ori_w.saturating_sub(wx).max(1));
                let wh = (p.src_h.round().max(1.0) as u32).min(ori_h.saturating_sub(wy).max(1));

                if !transform_camera_window(
                    frame.bytes,
                    frame.width,
                    frame.height,
                    frame.stride,
                    frame.layout,
                    turns,
                    mirror_x,
                    wx,
                    wy,
                    ww,
                    wh,
                    rgba,
                ) {
                    return None;
                }
                let inv_a = 1.0 / cell_aspect;
                let dx = stage.x.saturating_add((p.dst_x * inv_a).round().max(0.0) as u16);
                let dy = stage.y.saturating_add(p.dst_y.round().max(0.0) as u16);
                let dw = (p.dst_w * inv_a)
                    .round()
                    .clamp(1.0, f32::from(stage.right().saturating_sub(dx)).max(1.0))
                    as u16;
                let dh = p
                    .dst_h
                    .round()
                    .clamp(1.0, f32::from(stage.bottom().saturating_sub(dy)).max(1.0))
                    as u16;
                Some((CellRect::new(dx, dy, dw, dh), ww, wh))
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

/// Registers [`CameraTuiSystem`] (with a fresh [`CameraTuiFrameHub`]) into `registry`.
pub fn register_into(registry: &mut TuiTableRegistry) {
    registry.register(CameraTuiSystem::new());
}

/// Registers [`CameraTuiSystem`] (with a fresh [`CameraTuiFrameHub`]) and
/// [`CameraTuiMeasureHook`] on `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_hub(backend, Arc::new(CameraTuiFrameHub::new()));
}

/// Registers [`CameraTuiSystem`] bound to `hub` and [`CameraTuiMeasureHook`] on `backend`.
pub fn register_on_with_hub<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    hub: Arc<CameraTuiFrameHub>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(CameraTuiSystem::with_hub(hub));
    backend.register_measure_hook(
        CameraPreviewTable::slot(),
        Arc::new(CameraTuiMeasureHook::new(metrics)),
    );
}
