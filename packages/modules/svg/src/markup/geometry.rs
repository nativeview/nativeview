//! Geometry element outline builders (`<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`,
//! `<polyline>`, `<polygon>`), affine path transforms, and stroke corner detection.

use roxmltree::Node;

use super::values::{length, non_negative_length, number_list};
use super::{MarkupLimits, SvgMarkupError};
use crate::arc::{push_arc, push_ellipse};
use crate::gradient::Affine2D;
use crate::path_parser::parse_path_with_limits;
use crate::shape::VectorPathCmd;

/// Builds local-space [`VectorPathCmd`]s for one SVG geometry element.
pub(super) fn build_geometry_path(
    n: Node<'_, '_>,
    name: &str,
    limits: &MarkupLimits,
) -> Result<Vec<VectorPathCmd>, SvgMarkupError> {
    let num0 = |attr: &str| n.attribute(attr).map_or(Ok(0.0), |v| length(attr, v));
    let size = |attr: &str| match n.attribute(attr) {
        Some(v) if v.trim() == "auto" => Ok(None),
        v => v.map(|v| non_negative_length(attr, v)).transpose(),
    };
    let size0 = |attr: &str| size(attr).map(|v| v.unwrap_or(0.0));
    let mut path = Vec::new();
    match name {
        "path" => {
            let (cmds, capped) = parse_path_with_limits(
                n.attribute("d").unwrap_or_default(),
                limits.path_bytes,
                limits.path_commands,
            );
            if capped {
                return Err(SvgMarkupError::TooLarge);
            }
            path = cmds;
        }
        "rect" => {
            let (x, y) = (num0("x")?, num0("y")?);
            let (w, h) = (size0("width")?, size0("height")?);
            if w > 0.0 && h > 0.0 {
                let (rx, ry) = match (size("rx")?, size("ry")?) {
                    (None, None) => (0.0, 0.0),
                    (Some(r), None) | (None, Some(r)) => (r, r),
                    (Some(rx), Some(ry)) => (rx, ry),
                };
                push_rect(&mut path, x, y, w, h, rx.min(w * 0.5), ry.min(h * 0.5));
            }
        }
        "circle" => {
            let r = size0("r")?;
            if r > 0.0 {
                push_ellipse(&mut path, num0("cx")?, num0("cy")?, r, r);
            }
        }
        "ellipse" => {
            let (rx, ry) = (size0("rx")?, size0("ry")?);
            if rx > 0.0 && ry > 0.0 {
                push_ellipse(&mut path, num0("cx")?, num0("cy")?, rx, ry);
            }
        }
        "line" => {
            path.push(VectorPathCmd::MoveTo(num0("x1")?, num0("y1")?));
            path.push(VectorPathCmd::LineTo(num0("x2")?, num0("y2")?));
        }
        _ => {
            let points = n
                .attribute("points")
                .map(|v| number_list("points", v))
                .transpose()?;
            for (i, &[x, y]) in points
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
            {
                path.push(if i == 0 {
                    VectorPathCmd::MoveTo(x, y)
                } else {
                    VectorPathCmd::LineTo(x, y)
                });
            }
            if name == "polygon" && !path.is_empty() {
                path.push(VectorPathCmd::Close);
            }
        }
    }
    Ok(path)
}

/// Where a stroke shows its cap and join style.
pub(super) struct StrokeJoins {
    pub(super) open_subpath: bool,
    pub(super) corner: bool,
}

pub(super) fn stroke_joins(path: &[VectorPathCmd]) -> StrokeJoins {
    let mut joins = StrokeJoins {
        open_subpath: false,
        corner: false,
    };
    let mut segments = 0u32;
    for cmd in path {
        match cmd {
            VectorPathCmd::MoveTo(..) => {
                joins.open_subpath |= segments > 0;
                segments = 0;
            }
            VectorPathCmd::Close => {
                joins.corner |= segments > 0;
                segments = 0;
            }
            _ => {
                segments += 1;
                joins.corner |= segments > 1;
            }
        }
    }
    joins.open_subpath |= segments > 0;
    joins
}

/// Every coordinate a command carries (unused slots are `0`).
pub(super) fn cmd_coords(cmd: VectorPathCmd) -> [f32; 6] {
    match cmd {
        VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) => [x, y, 0.0, 0.0, 0.0, 0.0],
        VectorPathCmd::QuadTo(a, b, x, y) => [a, b, x, y, 0.0, 0.0],
        VectorPathCmd::CubicTo(a, b, c, d, x, y) => [a, b, c, d, x, y],
        VectorPathCmd::Close => [0.0; 6],
    }
}

/// Rectangle outline, clockwise from the top edge; rounded corners are quarter arcs.
fn push_rect(out: &mut Vec<VectorPathCmd>, x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) {
    let (r, b) = (x + w, y + h);
    if rx <= 0.0 || ry <= 0.0 {
        out.extend([
            VectorPathCmd::MoveTo(x, y),
            VectorPathCmd::LineTo(r, y),
            VectorPathCmd::LineTo(r, b),
            VectorPathCmd::LineTo(x, b),
            VectorPathCmd::Close,
        ]);
        return;
    }
    let corner = |out: &mut Vec<VectorPathCmd>, from, to| {
        push_arc(out, from, (rx, ry), 0.0, false, true, to)
    };
    out.push(VectorPathCmd::MoveTo(x + rx, y));
    out.push(VectorPathCmd::LineTo(r - rx, y));
    corner(out, (r - rx, y), (r, y + ry));
    out.push(VectorPathCmd::LineTo(r, b - ry));
    corner(out, (r, b - ry), (r - rx, b));
    out.push(VectorPathCmd::LineTo(x + rx, b));
    corner(out, (x + rx, b), (x, b - ry));
    out.push(VectorPathCmd::LineTo(x, y + ry));
    corner(out, (x, y + ry), (x + rx, y));
    out.push(VectorPathCmd::Close);
}

/// Every command is affine-invariant (lines, Béziers), so transforming control points is exact.
pub(super) fn transform_path(path: &mut [VectorPathCmd], m: Affine2D) {
    for cmd in path {
        *cmd = match *cmd {
            VectorPathCmd::MoveTo(x, y) => {
                let (x, y) = m.transform_point(x, y);
                VectorPathCmd::MoveTo(x, y)
            }
            VectorPathCmd::LineTo(x, y) => {
                let (x, y) = m.transform_point(x, y);
                VectorPathCmd::LineTo(x, y)
            }
            VectorPathCmd::QuadTo(cx, cy, x, y) => {
                let ((cx, cy), (x, y)) = (m.transform_point(cx, cy), m.transform_point(x, y));
                VectorPathCmd::QuadTo(cx, cy, x, y)
            }
            VectorPathCmd::CubicTo(ax, ay, bx, by, x, y) => {
                let ((ax, ay), (bx, by), (x, y)) = (
                    m.transform_point(ax, ay),
                    m.transform_point(bx, by),
                    m.transform_point(x, y),
                );
                VectorPathCmd::CubicTo(ax, ay, bx, by, x, y)
            }
            VectorPathCmd::Close => VectorPathCmd::Close,
        };
    }
}
