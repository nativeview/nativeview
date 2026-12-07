//! Vector scene painters driving [`CanvasPainter`] and [`DrawListRecorder`] across every
//! canonical `nv.canvas` primitive (`clear`, `fill_rect`, `fill_rounded_rect`, `fill_circle`,
//! `stroke_line`, `stroke_polyline`, `clip_rect`/`restore_clip`, and `paint_sparkline`).

use nativeview_abi::ColorRgba;
use nativeview_canvas::parity::paint_canonical_parity_96x96;
use nativeview_canvas::{
    paint_sparkline, CanvasPaintSize, CanvasPainter, DrawList, DrawListRecorder,
};

use crate::state::{PaletteColors, SceneParams, ShowcaseScene};

/// Logical width of the showcase canvas viewport.
pub const CANVAS_WIDTH: f32 = 640.0;
/// Logical height of the showcase canvas viewport.
pub const CANVAS_HEIGHT: f32 = 280.0;

/// Compact summary metrics for an encoded flat-word [`DrawList`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneMetrics {
    pub op_count: u32,
    pub word_len: usize,
    pub byte_len: usize,
}

impl SceneMetrics {
    #[must_use]
    pub fn of(draw_list: &DrawList) -> Self {
        Self {
            op_count: draw_list.op_count(),
            word_len: draw_list.words().len(),
            byte_len: draw_list.byte_len(),
        }
    }
}

/// Scales a coordinate around the canvas center by `zoom`.
#[inline]
fn scaled_xy(x: f32, y: f32, size: CanvasPaintSize, zoom: f32) -> (f32, f32) {
    let cx = size.width * 0.5;
    let cy = size.height * 0.5;
    (cx + (x - cx) * zoom, cy + (y - cy) * zoom)
}

fn paint_grid<P: CanvasPainter>(p: &mut P, size: CanvasPaintSize, color: ColorRgba) {
    let step = 40.0f32;
    let mut x = step;
    while x < size.width {
        p.stroke_line(x, 8.0, x, size.height - 8.0, 1.0, color);
        x += step;
    }
    let mut y = step;
    while y < size.height {
        p.stroke_line(8.0, y, size.width - 8.0, y, 1.0, color);
        y += step;
    }
}

fn paint_primitives_scene<P: CanvasPainter>(
    p: &mut P,
    size: CanvasPaintSize,
    c: PaletteColors,
    params: &SceneParams,
) {
    let zoom = params.zoom_scale();
    let shift = ((params.phase_step % 8) as f32) * 10.0;

    p.clear(c.backdrop);
    paint_grid(p, size, c.grid);

    if params.clip_enabled {
        let inset_x = size.width * 0.14;
        let inset_y = size.height * 0.14;
        p.clip_rect(
            inset_x,
            inset_y,
            size.width - inset_x * 2.0,
            size.height - inset_y * 2.0,
        );
    }

    // Solid rect + translucent overlap rect.
    let (rx, ry) = scaled_xy(36.0, 34.0, size, zoom);
    p.fill_rect(rx, ry, 130.0 * zoom, 78.0 * zoom, c.surface);
    p.fill_rect(
        rx + 20.0 * zoom,
        ry + 18.0 * zoom,
        130.0 * zoom,
        56.0 * zoom,
        c.wash,
    );

    // Rounded card + nested accent bar.
    let (card_x, card_y) = scaled_xy(210.0, 30.0, size, zoom);
    p.fill_rounded_rect(
        card_x,
        card_y,
        190.0 * zoom,
        104.0 * zoom,
        14.0 * zoom,
        c.secondary,
    );
    p.fill_rounded_rect(
        card_x + 14.0 * zoom,
        card_y + 16.0 * zoom,
        (96.0 + shift * 0.6) * zoom,
        24.0 * zoom,
        8.0 * zoom,
        c.accent,
    );

    // Concentric circles pulsing with `phase_step`.
    let (cx, cy) = scaled_xy(510.0, 96.0, size, zoom);
    p.fill_circle(cx, cy, (46.0 + (shift % 20.0) * 0.4) * zoom, c.wash);
    p.fill_circle(cx, cy, 30.0 * zoom, c.primary);
    p.fill_circle(cx + 12.0 * zoom, cy - 10.0 * zoom, 10.0 * zoom, c.accent);

    // Multi-segment polyline + single-point round dot markers.
    let mut wave = [(0.0f32, 0.0f32); 8];
    for (idx, slot) in wave.iter_mut().enumerate() {
        let t = idx as f32;
        let phase = (t * 0.85) + (params.phase_step as f32) * 0.65;
        let base_x = 42.0 + t * 78.0;
        let base_y = 205.0 + phase.sin() * 34.0;
        *slot = scaled_xy(base_x, base_y, size, zoom);
    }
    p.stroke_polyline(&wave, 3.0 * zoom, c.primary);
    for pt in wave {
        // 1-point polyline round-dot primitive.
        p.stroke_polyline(&[pt], 7.0 * zoom, c.accent);
    }

    // Crisp diagonal reference line.
    let (lx0, ly0) = scaled_xy(36.0, 250.0, size, zoom);
    let (lx1, ly1) = scaled_xy(604.0, 250.0, size, zoom);
    p.stroke_line(lx0, ly0, lx1, ly1, 2.0 * zoom, c.secondary);

    if params.clip_enabled {
        p.restore_clip();
        // Post-restore indicator bar proving clip stack unwound cleanly.
        p.fill_rect(12.0, 12.0, 16.0, 16.0, c.accent);
    }
}

fn paint_telemetry_scene<P: CanvasPainter>(
    p: &mut P,
    size: CanvasPaintSize,
    c: PaletteColors,
    params: &SceneParams,
) {
    let mut samples = [0.0f32; 24];
    let zoom = params.zoom_scale();
    for (i, sample) in samples.iter_mut().enumerate() {
        let t = (i as f32 + params.phase_step as f32) * 0.45;
        *sample = 50.0 + t.sin() * 28.0 * zoom + (t * 0.37).cos() * 14.0;
    }

    paint_sparkline(p, &samples, size.width, size.height, c.primary, c.backdrop);

    if params.clip_enabled {
        p.clip_rect(
            size.width * 0.2,
            24.0,
            size.width * 0.6,
            size.height - 48.0,
        );
    }
    // Highlight overlay peak markers.
    for band in 0..4 {
        let bx = 64.0 + (band as f32) * 140.0 + ((params.phase_step % 5) as f32) * 8.0;
        let by = 52.0 + (band as f32) * 44.0;
        p.fill_circle(bx, by, 7.0 * zoom, c.accent);
    }
    if params.clip_enabled {
        p.restore_clip();
    }
}

fn paint_clip_stack_scene<P: CanvasPainter>(
    p: &mut P,
    size: CanvasPaintSize,
    c: PaletteColors,
    params: &SceneParams,
) {
    let zoom = params.zoom_scale();
    let offset = ((params.phase_step % 6) as f32) * 12.0;

    p.clear(c.backdrop);

    // Outer aperture (depth 1).
    let pad1 = (24.0 / zoom).clamp(10.0, 60.0);
    p.clip_rect(pad1, pad1, size.width - pad1 * 2.0, size.height - pad1 * 2.0);
    p.fill_rect(0.0, 0.0, size.width, size.height, c.surface);

    // Diagonal hatch lines clipped to outer aperture.
    for i in 0..14 {
        let x = -40.0 + (i as f32) * 52.0 + offset;
        p.stroke_line(x, 0.0, x + 120.0, size.height, 2.0, c.grid);
    }

    // Inner aperture (depth 2, tightened when `clip_enabled` is true).
    let extra = if params.clip_enabled { 46.0 } else { 22.0 };
    let pad2 = pad1 + extra;
    p.clip_rect(
        pad2,
        pad2,
        (size.width - pad2 * 2.0).max(24.0),
        (size.height - pad2 * 2.0).max(24.0),
    );
    p.fill_rounded_rect(0.0, 0.0, size.width, size.height, 20.0, c.wash);
    p.fill_circle(size.width * 0.5, size.height * 0.5, 96.0 * zoom, c.primary);
    p.fill_circle(
        size.width * 0.5 + (offset - 24.0),
        size.height * 0.5,
        46.0 * zoom,
        c.secondary,
    );
    p.restore_clip(); // unwind depth 2 -> depth 1

    // Corner badge drawn inside depth 1 but outside depth 2.
    p.fill_rounded_rect(pad1 + 10.0, pad1 + 10.0, 56.0, 22.0, 6.0, c.accent);
    p.restore_clip(); // unwind depth 1 -> depth 0

    // Frame corners drawn outside all clips to verify full restore.
    p.fill_rect(4.0, 4.0, 12.0, 12.0, c.primary);
    p.fill_rect(size.width - 16.0, size.height - 16.0, 12.0, 12.0, c.accent);
}

fn paint_parity_scene<P: CanvasPainter>(p: &mut P, size: CanvasPaintSize, params: &SceneParams) {
    // Emit the exact single-source 96x96 parity scene at top-left, then add a phase-driven
    // companion strip to the right so interactive controls remain visibly responsive.
    paint_canonical_parity_96x96(p);
    let c = params.palette.colors();
    let x0 = 112.0f32;
    let panel_w = (size.width - x0 - 16.0).max(60.0);
    if params.clip_enabled {
        p.clip_rect(x0, 16.0, panel_w, size.height - 32.0);
    }
    p.fill_rounded_rect(x0, 16.0, panel_w, size.height - 32.0, 12.0, c.surface);
    let bar_count = 6usize;
    let zoom = params.zoom_scale();
    for i in 0..bar_count {
        let bx = x0 + 20.0 + (i as f32) * ((panel_w - 40.0) / bar_count as f32);
        let phase_h = 36.0 + (((i as u32 + params.phase_step) % 6) as f32) * 26.0;
        let bh = (phase_h * zoom).clamp(18.0, size.height - 64.0);
        let by = size.height - 28.0 - bh;
        let col = if i % 2 == 0 { c.primary } else { c.secondary };
        p.fill_rounded_rect(bx, by, 34.0, bh, 6.0, col);
    }
    if params.clip_enabled {
        p.restore_clip();
    }
}

/// Paints the active [`ShowcaseScene`] into any [`CanvasPainter`].
pub fn paint_showcase<P: CanvasPainter>(p: &mut P, size: CanvasPaintSize, params: &SceneParams) {
    let colors = params.palette.colors();
    match params.scene {
        ShowcaseScene::Primitives => paint_primitives_scene(p, size, colors, params),
        ShowcaseScene::Telemetry => paint_telemetry_scene(p, size, colors, params),
        ShowcaseScene::ClipStack => paint_clip_stack_scene(p, size, colors, params),
        ShowcaseScene::Parity96 => paint_parity_scene(p, size, params),
    }
}

/// Records the active [`ShowcaseScene`] into a validated flat-word [`DrawList`].
#[must_use]
pub fn build_showcase_draw_list(size: CanvasPaintSize, params: &SceneParams) -> DrawList {
    let mut recorder = DrawListRecorder::with_capacity(48);
    paint_showcase(&mut recorder, size, params);
    recorder.finish()
}
