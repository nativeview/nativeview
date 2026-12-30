//! SVG text decoration stroke emission (`Solid`, `Double`, `Dotted`, `Dashed`, `Wavy`).

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::{CornerCurve, TextDecorationStyle};
use nativeview_text::TextDecorStroke;

use super::super::writer::{write_fill_attrs, write_num, write_rrect_element_open, write_stroke_attrs};

pub(super) fn emit_offset_rect(
    body: &mut String,
    origin: LayoutRect,
    local: LayoutRect,
    color: ColorRgba,
) {
    if color.a == 0 || !origin.x.is_finite() || !origin.y.is_finite() || !local.is_finite_non_empty() {
        return;
    }
    let dst = LayoutRect {
        x: origin.x + local.x,
        y: origin.y + local.y,
        width: local.width,
        height: local.height,
    };
    write_rrect_element_open(body, dst, 0.0, CornerCurve::Circular);
    write_fill_attrs(body, color);
    body.push_str("/>");
}

pub(super) fn emit_decor_stroke(body: &mut String, origin: LayoutRect, s: TextDecorStroke) {
    if s.color.a == 0 || !origin.x.is_finite() || !origin.y.is_finite() || !s.rect.is_finite_non_empty() {
        return;
    }
    let (x, y) = (origin.x + s.rect.x, origin.y + s.rect.y);
    if !x.is_finite() || !y.is_finite() { return; }
    let w = s.rect.width;
    let h = s.rect.height.max(1.0);
    match s.style {
        TextDecorationStyle::Solid => emit_offset_rect(body, origin, s.rect, s.color),
        TextDecorationStyle::Double => {
            let gap = (h * 1.4).max(1.5);
            let bar = (h * 0.75).max(1.0);
            emit_offset_rect(
                body,
                origin,
                LayoutRect { x: s.rect.x, y: s.rect.y - gap * 0.5, width: w, height: bar },
                s.color,
            );
            emit_offset_rect(
                body,
                origin,
                LayoutRect { x: s.rect.x, y: s.rect.y + gap * 0.5, width: w, height: bar },
                s.color,
            );
        }
        TextDecorationStyle::Dotted | TextDecorationStyle::Dashed => {
            let cy = y + h * 0.5;
            body.push_str("<line x1=\"");
            write_num(body, if s.style == TextDecorationStyle::Dotted { x + h * 0.5 } else { x });
            body.push_str("\" y1=\"");
            write_num(body, cy);
            body.push_str("\" x2=\"");
            write_num(body, x + w);
            body.push_str("\" y2=\"");
            write_num(body, cy);
            body.push('"');
            write_stroke_attrs(body, s.color);
            body.push_str(" stroke-width=\"");
            write_num(body, h);
            if s.style == TextDecorationStyle::Dotted {
                body.push_str("\" stroke-linecap=\"round\" stroke-dasharray=\"0.01 ");
                write_num(body, (h * 2.4).max(2.5));
            } else {
                body.push_str("\" stroke-dasharray=\"");
                write_num(body, (h * 3.5).max(3.5));
                body.push(' ');
                write_num(body, (h * 2.2).max(2.2));
            }
            body.push_str("\"/>");
        }
        TextDecorationStyle::Wavy => {
            // Restrict iteration to representable coordinates. At large origins adding a
            // single wave step to an f32 can round back to the same value forever.
            let limit = super::super::writer::MAX_COORD_ABS;
            let end = (x + w).min(limit);
            let x = x.max(-limit);
            if !(x.is_finite() && end.is_finite() && x < end) { return; }
            let cy = y + h * 0.5;
            let amp = (h * 1.1).max(1.3);
            let step = (h * 2.6).max(3.2);
            body.push_str("<path d=\"M");
            write_num(body, x);
            body.push(' ');
            write_num(body, cy);
            let mut cx = x;
            let mut dir = -1.0f32;
            while cx < end {
                let nx = (cx + step).min(end);
                let frac = (nx - cx) / step;
                let mid = (cx + nx) * 0.5;
                body.push('Q');
                write_num(body, mid);
                body.push(' ');
                write_num(body, cy + dir * amp * frac);
                body.push(' ');
                write_num(body, nx);
                body.push(' ');
                write_num(body, cy);
                cx = nx;
                dir = -dir;
            }
            body.push_str("\" fill=\"none\"");
            write_stroke_attrs(body, s.color);
            body.push_str(" stroke-width=\"");
            write_num(body, h);
            body.push_str("\" stroke-linecap=\"round\"/>");
        }
    }
}
