//! Vector artwork of the stage: Lucide control icons baked at compile time, and the viewfinder's
//! optical overlay (rule-of-thirds grid, frame marks, six-blade aperture, focus reticle) drawn on
//! a `4:3` view box that matches the viewfinder, so it scales without distortion.

use nativeview_abi::ColorRgba;
use nativeview_svg::{SvgPicture, VectorPathCmd, VectorShape};
use nativeview_svg_macros::svg_picture;

use crate::bento::primitives::{circle_cmds, line_cmds, regular_polygon_cmds};

pub const CAMERA: SvgPicture = svg_picture!("assets/camera_stage/camera.svg");
pub const SWITCH: SvgPicture = svg_picture!("assets/camera_stage/switch-camera.svg");
pub const TORCH_ON: SvgPicture = svg_picture!("assets/camera_stage/zap.svg");
pub const TORCH_OFF: SvgPicture = svg_picture!("assets/camera_stage/zap-off.svg");
pub const STOP: SvgPicture = svg_picture!("assets/camera_stage/stop.svg");
pub const RETRY: SvgPicture = svg_picture!("assets/camera_stage/rotate-ccw.svg");

/// View box of the viewfinder overlays (`4:3`).
pub const VIEW_W: f32 = 400.0;
pub const VIEW_H: f32 = 300.0;
/// Aperture center: above the middle, clear of the call-to-action at the bottom.
const IRIS: (f32, f32) = (VIEW_W * 0.5, VIEW_H * 0.42);

/// Ink of the overlays: the viewfinder is a dark optical surface in both themes.
const fn ink(a: u8) -> ColorRgba {
    ColorRgba { r: 255, g: 255, b: 255, a }
}

/// iOS-style focus amber.
pub const FOCUS: ColorRgba = ColorRgba { r: 255, g: 214, b: 10, a: 255 };

fn stroke(cmds: Vec<VectorPathCmd>, color: ColorRgba, width: f32) -> VectorShape {
    VectorShape::stroked(cmds, color, width)
}

/// Rule-of-thirds grid plus L-shaped frame marks in the four corners.
fn frame(shapes: &mut Vec<VectorShape>, grid_alpha: u8) {
    for i in 1..3 {
        let x = VIEW_W * i as f32 / 3.0;
        let y = VIEW_H * i as f32 / 3.0;
        shapes.push(stroke(line_cmds(x, 0.0, x, VIEW_H), ink(grid_alpha), 1.0));
        shapes.push(stroke(line_cmds(0.0, y, VIEW_W, y), ink(grid_alpha), 1.0));
    }
    let (inset, len) = (14.0, 20.0);
    for (cx, cy, dx, dy) in [
        (inset, inset, 1.0, 1.0),
        (VIEW_W - inset, inset, -1.0, 1.0),
        (inset, VIEW_H - inset, 1.0, -1.0),
        (VIEW_W - inset, VIEW_H - inset, -1.0, -1.0),
    ] {
        let path = vec![
            VectorPathCmd::MoveTo(cx + dx * len, cy),
            VectorPathCmd::LineTo(cx, cy),
            VectorPathCmd::LineTo(cx, cy + dy * len),
        ];
        shapes.push(stroke(path, ink(150), 2.0));
    }
}

/// Six blades: each edge of the hexagonal opening runs on until it meets the barrel.
fn iris(shapes: &mut Vec<VectorShape>) {
    let (cx, cy) = IRIS;
    let (barrel, opening) = (48.0_f32, 19.0_f32);
    shapes.push(stroke(circle_cmds(cx, cy, barrel + 6.0), ink(40), 1.0));
    shapes.push(stroke(circle_cmds(cx, cy, barrel), ink(120), 1.6));
    let hex = regular_polygon_cmds(cx, cy, opening, 6, -90.0);
    let vertices: Vec<(f32, f32)> = hex
        .iter()
        .filter_map(|c| match *c {
            VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => Some((x - cx, y - cy)),
            _ => None,
        })
        .collect();
    for i in 0..vertices.len() {
        let (a, b) = (vertices[i], vertices[(i + 1) % vertices.len()]);
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let d = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        // `|b + d·t| = barrel`, the positive root.
        let pd = b.0 * d.0 + b.1 * d.1;
        let t = -pd + (pd * pd - (b.0 * b.0 + b.1 * b.1) + barrel * barrel).sqrt();
        shapes.push(stroke(
            line_cmds(cx + a.0, cy + a.1, cx + b.0 + d.0 * t, cy + b.1 + d.1 * t),
            ink(95),
            1.2,
        ));
    }
    shapes.push(stroke(hex, ink(210), 1.6));
}

/// Focus box with mid-side ticks around the frame center.
fn reticle(shapes: &mut Vec<VectorShape>) {
    let (cx, cy, half, tick) = (VIEW_W * 0.5, VIEW_H * 0.5, 34.0, 6.0);
    let box_cmds = vec![
        VectorPathCmd::MoveTo(cx - half, cy - half),
        VectorPathCmd::LineTo(cx + half, cy - half),
        VectorPathCmd::LineTo(cx + half, cy + half),
        VectorPathCmd::LineTo(cx - half, cy + half),
        VectorPathCmd::Close,
    ];
    shapes.push(stroke(box_cmds, FOCUS, 1.4));
    for (x0, y0, x1, y1) in [
        (cx, cy - half, cx, cy - half + tick),
        (cx, cy + half, cx, cy + half - tick),
        (cx - half, cy, cx - half + tick, cy),
        (cx + half, cy, cx + half - tick, cy),
    ] {
        shapes.push(stroke(line_cmds(x0, y0, x1, y1), FOCUS, 1.4));
    }
}

/// The demo viewfinder: grid, frame marks and the aperture.
pub fn idle_overlay() -> SvgPicture {
    let mut shapes = Vec::with_capacity(24);
    frame(&mut shapes, 34);
    iris(&mut shapes);
    SvgPicture::new((0.0, 0.0, VIEW_W, VIEW_H), shapes)
}

/// Over the live feed: a fainter grid, frame marks and the focus reticle.
pub fn live_overlay() -> SvgPicture {
    let mut shapes = Vec::with_capacity(20);
    frame(&mut shapes, 46);
    reticle(&mut shapes);
    SvgPicture::new((0.0, 0.0, VIEW_W, VIEW_H), shapes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_stay_inside_the_view_box() {
        for pic in [idle_overlay(), live_overlay()] {
            for shape in pic.shapes().iter() {
                for cmd in shape.path.iter() {
                    let pts: &[(f32, f32)] = match *cmd {
                        VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => &[(x, y)],
                        _ => &[],
                    };
                    for &(x, y) in pts {
                        assert!((0.0..=VIEW_W).contains(&x) && (0.0..=VIEW_H).contains(&y), "({x}, {y})");
                    }
                }
            }
        }
    }
}
