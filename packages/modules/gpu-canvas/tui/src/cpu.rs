//! Pure-CPU `tiny-skia` rasterizer for [`GpuScene2D`] when `wgpu` is disabled or no hardware GPU
//! adapter is available.

use nativeview_gpu_canvas::{cpu_rgba_lease, GpuScene2D, GpuSurfaceFrameHub};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

#[inline]
fn f32_rgba_to_ts(c: [f32; 4], opacity_scale: f32) -> Color {
    let r = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = ((c[3] * opacity_scale).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgba8(r, g, b, a)
}

fn quad_rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let cr = r.clamp(0.0, 0.5 * w.min(h));
    let mut pb = PathBuilder::new();
    if cr <= 0.25 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let x1 = x + w;
    let y1 = y + h;
    pb.move_to(x + cr, y);
    pb.line_to(x1 - cr, y);
    pb.quad_to(x1, y, x1, y + cr);
    pb.line_to(x1, y1 - cr);
    pb.quad_to(x1, y1, x1 - cr, y1);
    pb.line_to(x + cr, y1);
    pb.quad_to(x, y1, x, y1 - cr);
    pb.line_to(x, y + cr);
    pb.quad_to(x, y, x + cr, y);
    pb.close();
    pb.finish()
}

/// Rasterizes `scene`'s edges, rounded rectangles, and circles onto a `width × height` straight
/// RGBA8 buffer in `out_rgba` using `tiny-skia`.
pub fn rasterize_scene_cpu(
    scene: &GpuScene2D,
    width: u32,
    height: u32,
    out_rgba: &mut Vec<u8>,
) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let Some(mut pixmap) = Pixmap::new(width, height) else {
        return false;
    };
    let mut cam = *scene.camera();
    cam.set_viewport(width as f32, height as f32);
    let zoom = cam.zoom.max(1e-4);

    pixmap.fill(f32_rgba_to_ts(scene.clear_color().0, 1.0));

    // 1. Quadratic Bézier edges.
    for edge in scene.edges() {
        let sw = (edge.width * zoom).max(0.75);
        if sw < edge.lod_min_px || edge.opacity <= 0.0 {
            continue;
        }
        let p0 = cam.world_to_screen(edge.p0);
        let p1 = cam.world_to_screen(edge.p1);
        let p2 = cam.world_to_screen(edge.p2);
        let mut pb = PathBuilder::new();
        pb.move_to(p0[0], p0[1]);
        pb.quad_to(p1[0], p1[1], p2[0], p2[1]);
        if let Some(path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(f32_rgba_to_ts(edge.color, edge.opacity));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: sw,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }

    // 2. Rounded rectangles.
    for rr in scene.rects() {
        let tl = cam.world_to_screen(rr.origin);
        let sw = rr.size[0] * zoom;
        let sh = rr.size[1] * zoom;
        if let Some(path) = quad_rrect(tl[0], tl[1], sw, sh, rr.corner_radius * zoom) {
            if rr.fill[3] > 0.0 {
                let mut paint = Paint::default();
                paint.set_color(f32_rgba_to_ts(rr.fill, 1.0));
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if rr.stroke_width > 0.0 && rr.stroke[3] > 0.0 {
                let mut paint = Paint::default();
                paint.set_color(f32_rgba_to_ts(rr.stroke, 1.0));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: (rr.stroke_width * zoom).max(0.75),
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        }
    }

    // 3. Circles.
    for c in scene.circles() {
        let center = cam.world_to_screen(c.center);
        let r = (c.radius * zoom).max(0.5);
        if let Some(path) = PathBuilder::from_circle(center[0], center[1], r) {
            if c.fill[3] > 0.0 {
                let mut paint = Paint::default();
                paint.set_color(f32_rgba_to_ts(c.fill, 1.0));
                paint.anti_alias = true;
                pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
            if c.stroke_width > 0.0 && c.stroke[3] > 0.0 {
                let mut paint = Paint::default();
                paint.set_color(f32_rgba_to_ts(c.stroke, 1.0));
                paint.anti_alias = true;
                let stroke = Stroke {
                    width: (c.stroke_width * zoom).max(0.75),
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        }
    }

    out_rgba.clear();
    let byte_len = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    out_rgba.reserve(byte_len.saturating_sub(out_rgba.capacity()));
    for p in pixmap.pixels() {
        let s = p.demultiply();
        out_rgba.extend_from_slice(&[s.red(), s.green(), s.blue(), s.alpha()]);
    }
    true
}

/// Rasterizes `scene` via [`rasterize_scene_cpu`] and publishes the resulting RGBA8 frame onto
/// `hub` for `surface_id`.
pub fn publish_scene_cpu(
    hub: &GpuSurfaceFrameHub,
    surface_id: u32,
    scene: &GpuScene2D,
    width: u32,
    height: u32,
    frame_seq: u64,
) -> bool {
    if surface_id == 0 {
        return false;
    }
    let mut rgba = Vec::new();
    if !rasterize_scene_cpu(scene, width, height, &mut rgba) {
        return false;
    }
    let Ok(lease) = cpu_rgba_lease(surface_id, width, height, frame_seq, rgba) else {
        return false;
    };
    hub.publish_surface(surface_id, lease)
}
