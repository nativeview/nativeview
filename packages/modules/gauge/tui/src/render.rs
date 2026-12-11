//! `tiny-skia` rasterizer for circular and linear [`GaugeStyle`] gauges.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use nativeview_abi::ColorRgba;
use nativeview_backend_tui::{contrasting_ink, apply_opacity};
use nativeview_gauge::GaugeStyle;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

/// Upper pixel edge cap for a single terminal gauge raster surface.
pub(crate) const MAX_GAUGE_EDGE: u32 = 512;

fn build_arc_path(cx: f32, cy: f32, r: f32, start_rad: f32, sweep_rad: f32) -> Option<Path> {
    if r <= 0.0 || sweep_rad.abs() <= 1e-4 {
        return None;
    }
    let total = sweep_rad.clamp(-TAU, TAU);
    let steps = ((total.abs() / FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let step = total / steps as f32;

    let mut pb = PathBuilder::new();
    let mut a0 = start_rad;
    pb.move_to(cx + r * a0.cos(), cy + r * a0.sin());

    for _ in 0..steps {
        let a1 = a0 + step;
        let k = (4.0 / 3.0) * (step * 0.25).tan();
        let (c0, s0) = (a0.cos(), a0.sin());
        let (c1, s1) = (a1.cos(), a1.sin());
        let cp1x = cx + r * (c0 - k * s0);
        let cp1y = cy + r * (s0 + k * c0);
        let cp2x = cx + r * (c1 + k * s1);
        let cp2y = cy + r * (s1 - k * c1);
        pb.cubic_to(cp1x, cp1y, cp2x, cp2y, cx + r * c1, cy + r * s1);
        a0 = a1;
    }
    pb.finish()
}

fn build_capsule_path(x: f32, y: f32, w: f32, h: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = (h * 0.5).min(w * 0.5);
    let mut pb = PathBuilder::new();
    if r <= 0.5 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let cy = y + h * 0.5;
    let lx = x + r;
    let rx = x + w - r;
    let k = (4.0 / 3.0) * (FRAC_PI_2 * 0.25).tan();
    let kr = k * r;

    pb.move_to(lx, y);
    pb.line_to(rx, y);
    // Right semicircle (top -> right -> bottom).
    pb.cubic_to(rx + kr, y, x + w, cy - kr, x + w, cy);
    pb.cubic_to(x + w, cy + kr, rx + kr, y + h, rx, y + h);
    pb.line_to(lx, y + h);
    // Left semicircle (bottom -> left -> top).
    pb.cubic_to(lx - kr, y + h, x, cy + kr, x, cy);
    pb.cubic_to(x, cy - kr, lx - kr, y, lx, y);
    pb.close();
    pb.finish()
}

pub(crate) fn rasterize_gauge(
    style: GaugeStyle,
    frac: f32,
    fg: ColorRgba,
    track: ColorRgba,
    px_w: u32,
    px_h: u32,
    is_rtl: bool,
) -> Option<Vec<u8>> {
    let mut pixmap = Pixmap::new(px_w, px_h)?;
    let w = px_w as f32;
    let h = px_h as f32;

    let mut track_paint = Paint::default();
    track_paint.set_color(Color::from_rgba8(track.r, track.g, track.b, track.a));
    track_paint.anti_alias = true;

    let mut fg_paint = Paint::default();
    fg_paint.set_color(Color::from_rgba8(fg.r, fg.g, fg.b, fg.a));
    fg_paint.anti_alias = true;

    if style.is_circular() {
        let diameter = w.min(h);
        let stroke_ratio = if style.is_capacity() { 0.18 } else { 0.14 };
        let stroke_w = (diameter * stroke_ratio).clamp(1.5, 16.0).min(diameter * 0.42);
        let radius = ((diameter - stroke_w) * 0.5).max(0.5);
        let cx = w * 0.5;
        let cy = h * 0.5;

        let stroke = Stroke {
            width: stroke_w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };

        // CircularCapacity uses a 270° open-bottom dial; Circular uses a full 360° ring from 12 o'clock.
        let (start_angle, max_sweep) = if style.is_capacity() {
            (0.75 * PI, 1.5 * PI)
        } else {
            (-FRAC_PI_2, TAU)
        };

        if let Some(track_path) = build_arc_path(cx, cy, radius, start_angle, max_sweep) {
            pixmap.stroke_path(&track_path, &track_paint, &stroke, Transform::identity(), None);
        }

        if frac > 0.0
            && let Some(fill_path) = build_arc_path(cx, cy, radius, start_angle, max_sweep * frac)
        {
            pixmap.stroke_path(&fill_path, &fg_paint, &stroke, Transform::identity(), None);
        }
    } else {
        let bar_h = (h * if style.is_capacity() { 0.72 } else { 0.56 }).clamp(2.0, h);
        let y = (h - bar_h) * 0.5;

        if let Some(track_path) = build_capsule_path(0.0, y, w, bar_h) {
            pixmap.fill_path(&track_path, &track_paint, FillRule::Winding, Transform::identity(), None);
        }

        let fill_w = if frac > 0.0 {
            (w * frac).max(1.0).min(w)
        } else {
            0.0
        };
        let fill_x = if is_rtl { w - fill_w } else { 0.0 };
        if fill_w > 0.0
            && let Some(fill_path) = build_capsule_path(fill_x, y, fill_w, bar_h)
        {
            pixmap.fill_path(&fill_path, &fg_paint, FillRule::Winding, Transform::identity(), None);
        }

        // Capacity linear bars render contrasting quartile divider notches across both filled and
        // unfilled segments so capacity readings stand out cleanly.
        if style.is_capacity() && w >= 12.0 {
            let filled_tick_c = apply_opacity(contrasting_ink(fg), 0.72);
            let empty_tick_c = apply_opacity(fg, 0.55);
            let mut filled_paint = Paint::default();
            filled_paint.set_color(Color::from_rgba8(
                filled_tick_c.r,
                filled_tick_c.g,
                filled_tick_c.b,
                filled_tick_c.a,
            ));
            let mut empty_paint = Paint::default();
            empty_paint.set_color(Color::from_rgba8(
                empty_tick_c.r,
                empty_tick_c.g,
                empty_tick_c.b,
                empty_tick_c.a,
            ));
            let tick_stroke = Stroke {
                width: (bar_h * 0.12).clamp(1.0, 2.0),
                ..Stroke::default()
            };
            for q in [0.25f32, 0.5, 0.75] {
                let x = w * q;
                let mut pb = PathBuilder::new();
                pb.move_to(x, y);
                pb.line_to(x, y + bar_h);
                if let Some(p) = pb.finish() {
                    let is_filled = if is_rtl { x >= fill_x } else { x <= fill_w };
                    let paint = if is_filled { &filled_paint } else { &empty_paint };
                    pixmap.stroke_path(&p, paint, &tick_stroke, Transform::identity(), None);
                }
            }
        }
    }

    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(rgba)
}
