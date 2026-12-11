//! Pure-CPU `tiny-skia` rasterizer for [`GpuScene2D`] when `wgpu` is disabled or no hardware GPU
//! adapter is available.

use nativeview_gpu_canvas::atlas::GlyphAtlas;
use nativeview_gpu_canvas::camera::Camera2D;
use nativeview_gpu_canvas::labels::{place_labels, GlyphQuadInstance};
use nativeview_gpu_canvas::{cpu_rgba_lease, GpuScene2D, GpuSurfaceFrameHub};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PremultipliedColorU8,
    Rect, Stroke, Transform,
};

#[inline]
fn f32_rgba_to_ts(c: [f32; 4], opacity_scale: f32) -> Color {
    let r = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = ((c[3] * opacity_scale).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgba8(r, g, b, a)
}

fn cubic_rrect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let cr = r.clamp(0.0, 0.5 * w.min(h));
    let mut pb = PathBuilder::new();
    if cr <= 0.25 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = cr * 0.552_284_8;
    let (x1, y1) = (x + w, y + h);
    let corners = [
        ([x1 - cr, y], [x1 - cr + k, y], [x1, y + cr - k], [x1, y + cr]),
        ([x1, y1 - cr], [x1, y1 - cr + k], [x1 - cr + k, y1], [x1 - cr, y1]),
        ([x + cr, y1], [x + cr - k, y1], [x, y1 - cr + k], [x, y1 - cr]),
        ([x, y + cr], [x, y + cr - k], [x + cr - k, y], [x + cr, y]),
    ];
    pb.move_to(x + cr, y);
    for (line, c1, c2, end) in corners {
        pb.line_to(line[0], line[1]);
        pb.cubic_to(c1[0], c1[1], c2[0], c2[1], end[0], end[1]);
    }
    pb.close();
    pb.finish()
}

#[inline]
fn sample_atlas_r8(pixels: &[u8], w: u32, h: u32, fx: f32, fy: f32) -> f32 {
    let max_x = (w.saturating_sub(1)) as i32;
    let max_y = (h.saturating_sub(1)) as i32;
    let x0 = (fx.floor() as i32).clamp(0, max_x);
    let y0 = (fy.floor() as i32).clamp(0, max_y);
    let x1 = (x0 + 1).clamp(0, max_x);
    let y1 = (y0 + 1).clamp(0, max_y);
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);
    let stride = w as usize;
    let p00 = f32::from(pixels[(y0 as usize) * stride + (x0 as usize)]);
    let p10 = f32::from(pixels[(y0 as usize) * stride + (x1 as usize)]);
    let p01 = f32::from(pixels[(y1 as usize) * stride + (x0 as usize)]);
    let p11 = f32::from(pixels[(y1 as usize) * stride + (x1 as usize)]);
    let top = p00 + (p10 - p00) * tx;
    let bot = p01 + (p11 - p01) * tx;
    (top + (bot - top) * ty) * (1.0 / 255.0)
}

fn rasterize_glyph_quads(
    cam: &Camera2D,
    atlas: &GlyphAtlas,
    quads: &[GlyphQuadInstance],
    pixmap: &mut Pixmap,
) {
    if quads.is_empty() {
        return;
    }
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let aw = atlas.width();
    let ah = atlas.height();
    let apx = atlas.pixels();
    if aw == 0 || ah == 0 || apx.is_empty() {
        return;
    }
    let pixels = pixmap.pixels_mut();
    let aw_f = aw as f32;
    let ah_f = ah as f32;

    for q in quads {
        if q.px_size[0] <= 0.0 || q.px_size[1] <= 0.0 || q.color[3] <= 0.0 {
            continue;
        }
        let anchor = cam.world_to_screen(q.world_anchor);
        let x0 = anchor[0] + q.px_offset[0];
        let y0 = anchor[1] + q.px_offset[1];
        let ix0 = (x0.floor() as i32).max(0);
        let iy0 = (y0.floor() as i32).max(0);
        let ix1 = ((x0 + q.px_size[0]).ceil() as i32).min(pw);
        let iy1 = ((y0 + q.px_size[1]).ceil() as i32).min(ph);
        if ix1 <= ix0 || iy1 <= iy0 {
            continue;
        }
        let inv_w = 1.0 / q.px_size[0];
        let inv_h = 1.0 / q.px_size[1];
        let is_sdf = q.sdf_params[0] > 0.5;
        let aa = if is_sdf {
            (0.25 / q.sdf_params[1].max(0.25)).clamp(0.01, 0.45)
        } else {
            0.0
        };
        let (cr, cg, cb, ca) = (
            q.color[0].clamp(0.0, 1.0),
            q.color[1].clamp(0.0, 1.0),
            q.color[2].clamp(0.0, 1.0),
            q.color[3].clamp(0.0, 1.0),
        );

        for py in iy0..iy1 {
            let v_t = ((py as f32 + 0.5) - y0) * inv_h;
            if !(0.0..=1.0).contains(&v_t) {
                continue;
            }
            let v = q.uv_min[1] + (q.uv_max[1] - q.uv_min[1]) * v_t;
            let row_off = (py as usize) * (pw as usize);
            for px in ix0..ix1 {
                let u_t = ((px as f32 + 0.5) - x0) * inv_w;
                if !(0.0..=1.0).contains(&u_t) {
                    continue;
                }
                let u = q.uv_min[0] + (q.uv_max[0] - q.uv_min[0]) * u_t;
                let sample = sample_atlas_r8(apx, aw, ah, u * aw_f - 0.5, v * ah_f - 0.5);
                let cov = if is_sdf {
                    let t = ((sample - (0.5 - aa)) / (2.0 * aa)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                } else {
                    sample
                };
                let alpha = ca * cov;
                if alpha <= 0.001 {
                    continue;
                }
                let idx = row_off + (px as usize);
                let dst = pixels[idx];
                let inv_a = 1.0 - alpha;
                let out_a = (alpha + (f32::from(dst.alpha()) / 255.0) * inv_a).clamp(0.0, 1.0);
                let oa = (out_a * 255.0).round() as u8;
                let or = ((cr * alpha + (f32::from(dst.red()) / 255.0) * inv_a)
                    .clamp(0.0, 1.0)
                    * 255.0)
                    .round() as u8;
                let og = ((cg * alpha + (f32::from(dst.green()) / 255.0) * inv_a)
                    .clamp(0.0, 1.0)
                    * 255.0)
                    .round() as u8;
                let ob = ((cb * alpha + (f32::from(dst.blue()) / 255.0) * inv_a)
                    .clamp(0.0, 1.0)
                    * 255.0)
                    .round() as u8;
                if let Some(pm) =
                    PremultipliedColorU8::from_rgba(or.min(oa), og.min(oa), ob.min(oa), oa)
                {
                    pixels[idx] = pm;
                }
            }
        }
    }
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

    // 1. Quadratic Bézier edges (LOD cull matches `EDGES_WGSL` before stroke clamping).
    for edge in scene.edges() {
        let raw_sw = edge.width * zoom;
        if edge.width <= 0.0 || edge.opacity <= 0.0 || raw_sw < edge.lod_min_px {
            continue;
        }
        let sw = raw_sw.max(0.75);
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
        if let Some(path) = cubic_rrect(tl[0], tl[1], sw, sh, rr.corner_radius * zoom) {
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

    // 3. Circles (LOD cull matches `CIRCLES_WGSL`).
    for c in scene.circles() {
        let diam_px = 2.0 * c.radius * zoom;
        if c.radius <= 0.0 || diam_px < c.lod_min_px {
            continue;
        }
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

    // 4. SDF / bitmap glyph labels (matches `LABELS_WGSL`).
    if !scene.glyph_quads().is_empty() {
        rasterize_glyph_quads(&cam, scene.atlas(), scene.glyph_quads(), &mut pixmap);
    } else if !scene.labels().is_empty() {
        let mut local_atlas = scene.atlas().clone();
        let mut placed = Vec::new();
        let mut quads = Vec::new();
        place_labels(
            scene.labels(),
            &cam,
            scene.lod(),
            scene.label_config(),
            &mut local_atlas,
            &mut placed,
            &mut quads,
        );
        rasterize_glyph_quads(&cam, &local_atlas, &quads, &mut pixmap);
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
