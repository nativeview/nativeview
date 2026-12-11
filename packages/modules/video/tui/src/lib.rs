//! TUI [`TuiTableSystem`] leaf adapter for `nativeview-video` (`nv.video_player`).
//!
//! Presents live CPU-mappable video frames (`Rgba8`, `Bgra8`, `Nv12`, `P010`, `Yuv420_888`) from
//! [`VideoTuiFrameHub`] through [`TuiPainter::paint_raster_keyed`] with object-fit
//! (`Contain`/`Cover`/`Fill`), optional bottom transport chrome, poster/placeholder fallback,
//! stdout-backpressure frame dropping via `stable_key`, and playback-gated
//! [`TuiTableSystem::is_time_varying`] ticks.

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
use nativeview_compositor::{CompositorTableSystem, PluginPaintPhase};
use nativeview_layout::{LeafMeasureContext, LeafMeasureHook, Size, StoreLayoutEngine};
use nativeview_media_fit::{compute_placement, ImageFit};
use nativeview_resources::external_frame::{
    with_decoded_cpu_frame, CpuPixelLayout, ExternalFrameHub, ExternalFrameLease,
    ExternalFrameSource, ExternalTextureId, FrameWakeFn,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Layout, Typography, Visual};
use nativeview_video::{VideoPlayer, VideoResizeMode};

/// High-bit namespace tag isolating video session [`ExternalTextureId`]s.
pub const VIDEO_TUI_TEXTURE_TAG: u64 = 0x5649_4400_0000_0000;

const STAGE_BG_DARK: ColorRgba = ColorRgba::rgb(14, 17, 24);
const STAGE_BG_LIGHT: ColorRgba = ColorRgba::rgb(236, 240, 246);
const BAR_BG_DARK: ColorRgba = ColorRgba::rgb(24, 30, 42);
const BAR_BG_LIGHT: ColorRgba = ColorRgba::rgb(222, 228, 238);
const BORDER_DARK: ColorRgba = ColorRgba::rgb(71, 85, 105);
const BORDER_LIGHT: ColorRgba = ColorRgba::rgb(148, 163, 184);
const FG_DARK: ColorRgba = ColorRgba::rgb(226, 232, 240);
const FG_LIGHT: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Maps a video `session_id` to its namespaced [`ExternalTextureId`] (`0` -> `NONE`).
#[inline]
#[must_use]
pub const fn video_tui_texture_id(session_id: u32) -> ExternalTextureId {
    if session_id == 0 {
        ExternalTextureId::NONE
    } else {
        ExternalTextureId::new(VIDEO_TUI_TEXTURE_TAG | (session_id as u64))
    }
}

/// Shared video frame and playback-state hub consumed by [`VideoTuiSystem`].
#[derive(Debug, Default)]
pub struct VideoTuiFrameHub {
    frames: ExternalFrameHub,
    playing_sessions: RwLock<Vec<u32>>,
}

impl VideoTuiFrameHub {
    /// Creates an empty [`VideoTuiFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a [`VideoTuiFrameHub`] wired to `waker` so incoming frames wake the terminal loop.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            frames: ExternalFrameHub::with_waker(waker),
            playing_sessions: RwLock::new(Vec::new()),
        }
    }

    /// Publishes `lease` for `session_id` (zero heap allocations on a warm session).
    pub fn publish_session(&self, session_id: u32, lease: ExternalFrameLease) -> bool {
        self.frames
            .publish(video_tui_texture_id(session_id), lease)
    }

    /// Acquires the latest buffered frame lease for `session_id`, if any.
    #[must_use]
    pub fn acquire_session(&self, session_id: u32) -> Option<ExternalFrameLease> {
        self.frames
            .acquire_latest(video_tui_texture_id(session_id))
    }

    /// Marks `session_id` as actively playing (`true`) or paused/idle (`false`) so
    /// [`VideoTuiSystem::is_time_varying`] ticks only while playback is active.
    pub fn set_playing(&self, session_id: u32, playing: bool) {
        if session_id == 0 {
            return;
        }
        let mut list = self
            .playing_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let pos = list.iter().position(|&id| id == session_id);
        match (playing, pos) {
            (true, None) => list.push(session_id),
            (false, Some(idx)) => {
                list.swap_remove(idx);
            }
            _ => {}
        }
    }

    /// Returns `true` when `session_id` is currently marked as actively playing.
    #[must_use]
    pub fn is_playing(&self, session_id: u32) -> bool {
        if session_id == 0 {
            return false;
        }
        let list = self
            .playing_sessions
            .read()
            .unwrap_or_else(|e| e.into_inner());
        list.contains(&session_id)
    }

    /// Removes `session_id`'s buffered frame slot and clears its active playback mark.
    pub fn remove_session(&self, session_id: u32) -> bool {
        self.set_playing(session_id, false);
        self.frames.remove(video_tui_texture_id(session_id))
    }

    /// Clears all buffered frames and playback state.
    pub fn clear(&self) {
        self.frames.clear();
        self.playing_sessions
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl ExternalFrameSource for VideoTuiFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        self.frames.acquire_latest(id)
    }
}

/// Dynamic cell-multiple [`LeafMeasureHook`] for `nv.video_player` nodes on terminal grids.
#[derive(Debug, Clone, Copy)]
pub struct VideoTuiMeasureHook {
    metrics: CellMetrics,
}

impl Default for VideoTuiMeasureHook {
    fn default() -> Self {
        Self::new(CellMetrics::default())
    }
}

impl VideoTuiMeasureHook {
    /// Creates a video measure hook using `metrics` as fallback when `ctx.text_measurer` is absent.
    #[inline]
    pub const fn new(metrics: CellMetrics) -> Self {
        Self { metrics }
    }
}

impl LeafMeasureHook for VideoTuiMeasureHook {
    fn measure(&self, ctx: &LeafMeasureContext<'_>) -> Option<Size<f32>> {
        let row = ctx.store.try_row::<VideoPlayer>(ctx.node)?;
        let metrics = self.metrics.resolve_from_measurer(ctx.text_measurer);
        let cw = metrics.cell_width.max(1.0);
        let ch = metrics.cell_height.max(1.0);

        let def_rows = if row.controls() { 10.0f32 } else { 9.0f32 };
        let cols = ctx
            .known_dimensions
            .width
            .filter(|w| w.is_finite() && *w > 0.0)
            .map_or(32.0f32, |w| (w / cw).round().max(1.0));
        let rows = ctx
            .known_dimensions
            .height
            .filter(|h| h.is_finite() && *h > 0.0)
            .map_or(def_rows, |h| (h / ch).round().max(1.0));

        Some(Size {
            width: cols * cw,
            height: rows * ch,
        })
    }
}

#[derive(Default)]
struct VideoScratch {
    decode: Vec<u8>,
    rgba: Vec<u8>,
}

/// [`TuiTableSystem`] painting [`VideoPlayer`] (`nv.video_player`) nodes via `PixelPresenter`.
#[derive(Clone)]
pub struct VideoTuiSystem {
    hub: Arc<VideoTuiFrameHub>,
    scratch: Arc<Mutex<VideoScratch>>,
}

impl Default for VideoTuiSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoTuiSystem {
    /// Creates a [`VideoTuiSystem`] backed by a fresh [`VideoTuiFrameHub`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_hub(Arc::new(VideoTuiFrameHub::new()))
    }

    /// Creates a [`VideoTuiSystem`] bound to `hub`.
    #[must_use]
    pub fn with_hub(hub: Arc<VideoTuiFrameHub>) -> Self {
        Self {
            hub,
            scratch: Arc::new(Mutex::new(VideoScratch::default())),
        }
    }

    /// Returns the attached [`VideoTuiFrameHub`].
    #[inline]
    pub fn hub(&self) -> &Arc<VideoTuiFrameHub> {
        &self.hub
    }
}

#[inline]
fn resize_to_fit(mode: VideoResizeMode) -> ImageFit {
    match mode {
        VideoResizeMode::Contain => ImageFit::Contain,
        VideoResizeMode::Cover => ImageFit::Cover,
        VideoResizeMode::Fill => ImageFit::Fill,
    }
}

#[inline]
fn uri_basename(uri: &str) -> &str {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return "";
    }
    let no_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    no_query.rsplit('/').next().unwrap_or(no_query)
}

#[allow(clippy::too_many_arguments)]
fn crop_and_convert_to_rgba(
    bytes: &[u8],
    stride: usize,
    layout: CpuPixelLayout,
    src_x: u32,
    src_y: u32,
    src_w: u32,
    src_h: u32,
    out: &mut Vec<u8>,
) -> bool {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let total = match sw.checked_mul(sh).and_then(|n| n.checked_mul(4)) {
        Some(n) if n > 0 => n,
        _ => return false,
    };
    out.clear();
    if out.capacity() < total {
        out.reserve(total - out.capacity());
    }
    let sx = src_x as usize;
    let sy = src_y as usize;
    let row_bytes = sw * 4;
    let swap_rb = matches!(layout, CpuPixelLayout::Bgra8Premul | CpuPixelLayout::Bgra8Opaque);

    for row in 0..sh {
        let off = (sy + row).saturating_mul(stride).saturating_add(sx * 4);
        let Some(slice) = bytes.get(off..off + row_bytes) else {
            return false;
        };
        if !swap_rb {
            out.extend_from_slice(slice);
        } else {
            let (pxs, _) = slice.as_chunks::<4>();
            for p in pxs {
                out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
        }
    }
    true
}

fn paint_video_controls(
    painter: &mut TuiPainter<'_>,
    bar: CellRect,
    playing: bool,
    session_id: u32,
    label: &str,
) {
    let dark = painter.is_dark_color_scheme();
    let bg = if dark { BAR_BG_DARK } else { BAR_BG_LIGHT };
    let fg = ensure_min_contrast(if dark { FG_DARK } else { FG_LIGHT }, bg, 4.5);
    painter.fill_rect(bar, bg);

    let badge = if playing {
        "▶ Playing"
    } else if session_id != 0 {
        "⏸ Paused"
    } else {
        "■ Idle"
    };
    painter.with_clip(bar, |p| {
        p.draw_text(bar.x + 1, bar.y, badge, fg, CellAttrs::BOLD);
        if !label.is_empty() {
            let badge_w = p.measure_text_cols(badge) as u16;
            let lx = bar.x.saturating_add(badge_w + 3);
            if lx < bar.right() {
                p.draw_text(lx, bar.y, label, fg, CellAttrs::DIM);
            }
        }
    });
}

fn paint_video_poster(
    painter: &mut TuiPainter<'_>,
    stage: CellRect,
    playing: bool,
    session_id: u32,
    poster_uri: &str,
    initial_src: &str,
) {
    let dark = painter.is_dark_color_scheme();
    let bg = if dark { STAGE_BG_DARK } else { STAGE_BG_LIGHT };
    let border = if dark { BORDER_DARK } else { BORDER_LIGHT };
    let fg = ensure_min_contrast(if dark { FG_DARK } else { FG_LIGHT }, bg, 4.5);
    painter.fill_rect(stage, bg);
    if stage.width >= 3 && stage.height >= 3 {
        painter.stroke_border(stage, BorderGlyphs::ROUNDED, border, CellAttrs::NONE);
    }

    let inner = if stage.width >= 3 && stage.height >= 3 {
        CellRect::new(stage.x + 1, stage.y + 1, stage.width - 2, stage.height - 2)
    } else {
        stage
    };
    let name = {
        let p = uri_basename(poster_uri);
        if !p.is_empty() {
            p
        } else {
            let s = uri_basename(initial_src);
            if !s.is_empty() { s } else { "Video" }
        }
    };
    let status = if playing {
        "▶ Buffering..."
    } else if session_id != 0 {
        "⏸ Paused"
    } else {
        "No video source"
    };
    if inner.height >= 2 {
        let cy = inner.y + inner.height / 2;
        painter.draw_text_centered(
            CellRect::new(inner.x, cy - 1, inner.width, 1),
            name,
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
        painter.draw_text_centered(inner, status, fg, CellAttrs::BOLD);
    }
}

impl CompositorTableSystem for VideoTuiSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        VideoPlayer::slot()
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

impl TuiTableSystem for VideoTuiSystem {
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        true
    }

    #[inline]
    fn is_time_varying(&self, store: &NodeStore, node: NodeId) -> bool {
        store
            .try_row::<VideoPlayer>(node)
            .is_some_and(|row| row.session_id() != 0 && self.hub.is_playing(row.session_id()))
    }

    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool {
        let Some(row) = store.try_row::<VideoPlayer>(node) else {
            return false;
        };
        let inner = painter.content_rect(store, node);
        if inner.is_empty() {
            return false;
        }

        let session_id = row.session_id();
        let playing = self.hub.is_playing(session_id);
        let show_bar = row.controls() && inner.height >= 3;
        let stage = if show_bar {
            CellRect::new(inner.x, inner.y, inner.width, inner.height - 1)
        } else {
            inner
        };

        let mut presented = false;
        if session_id != 0
            && let Some(lease) = self.hub.acquire_session(session_id)
        {
            let fit = resize_to_fit(row.fit());
            let metrics = painter.metrics();
            let cell_aspect = (metrics.cell_width / metrics.cell_height.max(1.0)).max(0.25);
            let stable_key = 0x5649_4454_0000_0000u64 ^ u64::from(node.raw()).max(1);

            let mut guard = self.scratch.lock().unwrap_or_else(|e| e.into_inner());
            let VideoScratch { decode, rgba } = &mut *guard;
            if let Some((dst_rect, out_w, out_h)) = with_decoded_cpu_frame(&lease, decode, |frame| {
                let dst_w_px = f32::from(stage.width) * cell_aspect;
                let dst_h_px = f32::from(stage.height);
                let p = compute_placement(
                    0.0,
                    0.0,
                    dst_w_px,
                    dst_h_px,
                    frame.width,
                    frame.height,
                    fit,
                )?;
                let sx = (p.src_x.floor().max(0.0) as u32).min(frame.width.saturating_sub(1));
                let sy = (p.src_y.floor().max(0.0) as u32).min(frame.height.saturating_sub(1));
                let sw = (p.src_w.round().max(1.0) as u32).min(frame.width.saturating_sub(sx).max(1));
                let sh = (p.src_h.round().max(1.0) as u32).min(frame.height.saturating_sub(sy).max(1));
                if !crop_and_convert_to_rgba(frame.bytes, frame.stride, frame.layout, sx, sy, sw, sh, rgba) {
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
                Some((CellRect::new(dx, dy, dw, dh), sw, sh))
            }) {
                let bg = if painter.is_dark_color_scheme() {
                    STAGE_BG_DARK
                } else {
                    STAGE_BG_LIGHT
                };
                if dst_rect != stage {
                    painter.fill_rect(stage, bg);
                }
                let pb = PixelBuffer::new(rgba, out_w, out_h);
                presented = painter.paint_raster_keyed(dst_rect, stable_key, &pb);
            }
        }

        if !presented {
            paint_video_poster(
                painter,
                stage,
                playing,
                session_id,
                row.poster_uri(),
                row.initial_src(),
            );
        }

        if show_bar {
            let bar = CellRect::new(inner.x, inner.bottom() - 1, inner.width, 1);
            let src_label = uri_basename(row.initial_src());
            paint_video_controls(painter, bar, playing, session_id, src_label);
        }
        true
    }
}

/// Registers [`VideoTuiSystem`] (with a fresh [`VideoTuiFrameHub`]) into `registry`.
pub fn register_into(registry: &mut TuiTableRegistry) {
    registry.register(VideoTuiSystem::new());
}

/// Registers [`VideoTuiSystem`] (with a fresh [`VideoTuiFrameHub`]) and [`VideoTuiMeasureHook`] on
/// `backend`.
pub fn register_on<L: StoreLayoutEngine>(backend: &mut TuiBackend<L>) {
    register_on_with_hub(backend, Arc::new(VideoTuiFrameHub::new()));
}

/// Registers [`VideoTuiSystem`] bound to `hub` and [`VideoTuiMeasureHook`] on `backend`.
pub fn register_on_with_hub<L: StoreLayoutEngine>(
    backend: &mut TuiBackend<L>,
    hub: Arc<VideoTuiFrameHub>,
) {
    let metrics = backend.metrics();
    backend.register_table_system(VideoTuiSystem::with_hub(hub));
    backend.register_measure_hook(
        VideoPlayer::slot(),
        Arc::new(VideoTuiMeasureHook::new(metrics)),
    );
}
