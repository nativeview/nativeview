//! Browser `wasm32` mount entrypoint wiring `WebBackend` + [`CanvasWebSystem`] for
//! `web/index.html` and live headless-Chrome `wasm-bindgen-test` verification.

use nativeview_abi::ColorRgba;
use nativeview_backend_web::WebTableRegistry;
use nativeview_backend_web_runtime::{WebSurfaceController, mount_reactive_app_with};
use nativeview_canvas::{DrawList, DrawListRecorder};
use nativeview_canvas_web::CanvasWebSystem;
use nativeview_gpu_canvas::{PrimitiveKind, quad_bezier_eval};
use wasm_bindgen::prelude::*;

use crate::app::ShowcaseApp;
use crate::state::SceneController;

fn register_canvas_web(reg: &mut WebTableRegistry) {
    reg.register(CanvasWebSystem::new());
}

#[inline]
fn to_rgba(c: [f32; 4], alpha_mul: f32) -> ColorRgba {
    ColorRgba::rgba(
        (c[0] * 255.0).clamp(0.0, 255.0) as u8,
        (c[1] * 255.0).clamp(0.0, 255.0) as u8,
        (c[2] * 255.0).clamp(0.0, 255.0) as u8,
        (c[3] * alpha_mul * 255.0).clamp(0.0, 255.0) as u8,
    )
}

/// Projects the frustum-culled, LOD-filtered primitives from `ctrl`'s [`GpuScene2D`] into a
/// `nativeview-canvas` [`DrawList`] for Web Canvas2D rendering.
#[must_use]
pub fn project_scene_to_draw_list(ctrl: &SceneController) -> DrawList {
    let scene = ctrl.scene();
    let cam = scene.camera();
    let lod = scene.lod();
    let zoom = cam.zoom;

    let mut rec = DrawListRecorder::new();
    rec.clear(to_rgba(scene.clear_color().0, 1.0));

    let mut edge_pts: Vec<(f32, f32)> = Vec::with_capacity(11);

    // 1. Frustum-culled quadratic Bezier edges
    for pref in ctrl.visible_refs() {
        if pref.kind != PrimitiveKind::Edge {
            continue;
        }
        let Some(e) = scene.edges().get(pref.index as usize) else {
            continue;
        };
        let eff_op = lod.edge_opacity(e.opacity, e.width, e.lod_min_px, zoom);
        if eff_op <= 0.005 {
            continue;
        }
        let col = to_rgba(e.color, eff_op);
        let stroke_w = (e.width * zoom).max(0.8);
        edge_pts.clear();
        const STEPS: usize = 8;
        for step in 0..=STEPS {
            let t = (step as f32) / (STEPS as f32);
            let wp = quad_bezier_eval(e.p0, e.p1, e.p2, t);
            let sp = cam.world_to_screen(wp);
            edge_pts.push((sp[0], sp[1]));
        }
        rec.stroke_polyline(&edge_pts, stroke_w, col);
    }

    // 2. Frustum-culled rounded rectangles
    for pref in ctrl.visible_refs() {
        if pref.kind != PrimitiveKind::RoundedRect {
            continue;
        }
        let Some(r) = scene.rects().get(pref.index as usize) else {
            continue;
        };
        let top_left = cam.world_to_screen(r.origin);
        let w = r.size[0] * zoom;
        let h = r.size[1] * zoom;
        let rad = (r.corner_radius * zoom).min(0.5 * w.min(h));
        if w < 1.0 || h < 1.0 {
            continue;
        }
        if r.fill[3] > 0.004 {
            rec.fill_rounded_rect(top_left[0], top_left[1], w, h, rad, to_rgba(r.fill, 1.0));
        }
        if r.stroke_width > 0.0 && r.stroke[3] > 0.004 {
            let sw = (r.stroke_width * zoom).max(1.0);
            let x0 = top_left[0];
            let y0 = top_left[1];
            let x1 = x0 + w;
            let y1 = y0 + h;
            let border = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
            rec.stroke_polyline(&border, sw, to_rgba(r.stroke, 1.0));
        }
    }

    // 3. Frustum-culled circles
    for pref in ctrl.visible_refs() {
        if pref.kind != PrimitiveKind::Circle {
            continue;
        }
        let Some(c) = scene.circles().get(pref.index as usize) else {
            continue;
        };
        let sp = cam.world_to_screen(c.center);
        let rad_px = (c.radius * zoom).max(0.75);
        let sw_px = c.stroke_width * zoom;
        if sw_px > 0.25 && c.stroke[3] > 0.004 {
            rec.fill_circle(sp[0], sp[1], rad_px + 0.5 * sw_px, to_rgba(c.stroke, 1.0));
        }
        rec.fill_circle(sp[0], sp[1], rad_px, to_rgba(c.fill, 1.0));
    }

    // 4. Spatial pick reticle highlight
    if let Some(picked) = ctrl.picked() {
        let sp = cam.world_to_screen(picked.world_pos);
        let amber = ColorRgba::rgb(251, 191, 36);
        rec.stroke_line(sp[0] - 18.0, sp[1], sp[0] - 7.0, sp[1], 2.0, amber);
        rec.stroke_line(sp[0] + 7.0, sp[1], sp[0] + 18.0, sp[1], 2.0, amber);
        rec.stroke_line(sp[0], sp[1] - 18.0, sp[0], sp[1] - 7.0, 2.0, amber);
        rec.stroke_line(sp[0], sp[1] + 7.0, sp[0], sp[1] + 18.0, 2.0, amber);
    }

    rec.finish()
}

/// Live handle keeping a mounted browser GPU canvas showcase surface alive until dropped.
#[wasm_bindgen]
pub struct WebGpuCanvasShowcaseHandle {
    controller: WebSurfaceController,
}

impl Drop for WebGpuCanvasShowcaseHandle {
    fn drop(&mut self) {
        self.controller.unmount();
    }
}

#[wasm_bindgen]
impl WebGpuCanvasShowcaseHandle {
    /// Flushes queued DOM events synchronously (useful in headless browser tests).
    pub fn flush(&self) {
        let _ = self.controller.pump_events();
    }

    /// Renders the current surface HTML snapshot from `WebBackend`.
    pub fn render_html(&self) -> String {
        self.controller.render_html()
    }
}

/// Mounts [`ShowcaseApp`] into `#<container_id>` using `WebBackend` + [`CanvasWebSystem`].
#[wasm_bindgen]
pub fn start_gpu_canvas_showcase(
    container_id: &str,
) -> Result<WebGpuCanvasShowcaseHandle, JsValue> {
    let controller =
        mount_reactive_app_with(ShowcaseApp::new, container_id, register_canvas_web)?;
    Ok(WebGpuCanvasShowcaseHandle { controller })
}
