//! Inline `<svg>` child emitters for owned [`VectorShape`] slices and [`SvgItem`] trees.

use nativeview_abi::ColorRgba;

use crate::gradient::StrokeDash;
use crate::shape::{SvgItem, VectorShape};

use super::{
    resolve_mode, write_clip_def, write_filter_def, write_full_path_into, write_gradient_def,
    write_id, write_layer_open,
};

/// Writes inline `<svg>` children for owned [`VectorShape`]s.
pub(crate) fn write_shapes_svg_children_into(
    shapes: &[VectorShape],
    has_defs: bool,
    tint_mode: Option<Option<ColorRgba>>,
    id_prefix: &str,
    out: &mut String,
) {
    if has_defs {
        out.push_str("<defs>");
        let mut grad_idx = 0usize;
        for shape in shapes {
            if let Some(ref g) = shape.fill_gradient {
                write_gradient_def(id_prefix, grad_idx, g, out);
                grad_idx += 1;
            }
            if let Some(ref g) = shape.stroke_gradient {
                write_gradient_def(id_prefix, grad_idx, g, out);
                grad_idx += 1;
            }
        }
        out.push_str("</defs>");
    }
    let mut grad_idx = 0usize;
    for shape in shapes {
        let fg = shape.fill_gradient.as_ref().map(|_| {
            let id = grad_idx;
            grad_idx += 1;
            id
        });
        let sg = shape.stroke_gradient.as_ref().map(|_| {
            let id = grad_idx;
            grad_idx += 1;
            id
        });
        let (dash_pairs, dash_off) = match shape.stroke_dash.as_ref() {
            Some(StrokeDash { pairs, offset }) => (pairs.as_ref(), Some(*offset)),
            None => (&[][..], None),
        };
        write_full_path_into(
            shape.path.iter().copied(),
            resolve_mode(shape.fill, tint_mode),
            fg,
            resolve_mode(shape.stroke, tint_mode),
            sg,
            shape.stroke_width,
            shape.stroke_cap,
            shape.stroke_join,
            shape.fill_rule,
            dash_pairs,
            dash_off,
            id_prefix,
            out,
        );
    }
}

fn write_items_defs(
    items: &[SvgItem],
    view_box: (f32, f32, f32, f32),
    prefix: &str,
    grad_idx: &mut usize,
    clip_idx: &mut usize,
    filter_idx: &mut usize,
    out: &mut String,
) {
    for item in items {
        match item {
            SvgItem::Shape(shape) => {
                if let Some(ref g) = shape.fill_gradient {
                    write_gradient_def(prefix, *grad_idx, g, out);
                    *grad_idx += 1;
                }
                if let Some(ref g) = shape.stroke_gradient {
                    write_gradient_def(prefix, *grad_idx, g, out);
                    *grad_idx += 1;
                }
            }
            SvgItem::Clip {
                path,
                fill_rule,
                children,
            } => {
                write_clip_def(prefix, *clip_idx, path.iter().copied(), *fill_rule, out);
                *clip_idx += 1;
                write_items_defs(children, view_box, prefix, grad_idx, clip_idx, filter_idx, out);
            }
            SvgItem::Layer { effect, children } => {
                if effect.needs_filter_def() {
                    write_filter_def(prefix, *filter_idx, *effect, view_box, out);
                    *filter_idx += 1;
                }
                write_items_defs(children, view_box, prefix, grad_idx, clip_idx, filter_idx, out);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn write_items_body(
    items: &[SvgItem],
    tint_mode: Option<Option<ColorRgba>>,
    prefix: &str,
    grad_idx: &mut usize,
    clip_idx: &mut usize,
    filter_idx: &mut usize,
    out: &mut String,
) {
    for item in items {
        match item {
            SvgItem::Shape(shape) => {
                let fg = shape.fill_gradient.as_ref().map(|_| {
                    let id = *grad_idx;
                    *grad_idx += 1;
                    id
                });
                let sg = shape.stroke_gradient.as_ref().map(|_| {
                    let id = *grad_idx;
                    *grad_idx += 1;
                    id
                });
                let (dash_pairs, dash_off) = match shape.stroke_dash.as_ref() {
                    Some(StrokeDash { pairs, offset }) => (pairs.as_ref(), Some(*offset)),
                    None => (&[][..], None),
                };
                write_full_path_into(
                    shape.path.iter().copied(),
                    resolve_mode(shape.fill, tint_mode),
                    fg,
                    resolve_mode(shape.stroke, tint_mode),
                    sg,
                    shape.stroke_width,
                    shape.stroke_cap,
                    shape.stroke_join,
                    shape.fill_rule,
                    dash_pairs,
                    dash_off,
                    prefix,
                    out,
                );
            }
            SvgItem::Clip { children, .. } => {
                out.push_str("<g clip-path=\"url(#");
                write_id(prefix, 'c', *clip_idx, out);
                out.push_str(")\">");
                *clip_idx += 1;
                write_items_body(
                    children, tint_mode, prefix, grad_idx, clip_idx, filter_idx, out,
                );
                out.push_str("</g>");
            }
            SvgItem::Layer { effect, children } => {
                write_layer_open(prefix, *effect, filter_idx, out);
                write_items_body(
                    children, tint_mode, prefix, grad_idx, clip_idx, filter_idx, out,
                );
                out.push_str("</g>");
            }
        }
    }
}

/// Writes inline `<svg>` children for an owned [`SvgItem`] scene tree.
pub(crate) fn write_items_svg_children_into(
    items: &[SvgItem],
    view_box: (f32, f32, f32, f32),
    has_defs: bool,
    tint_mode: Option<Option<ColorRgba>>,
    id_prefix: &str,
    out: &mut String,
) {
    if has_defs {
        out.push_str("<defs>");
        let (mut g, mut c, mut f) = (0, 0, 0);
        write_items_defs(items, view_box, id_prefix, &mut g, &mut c, &mut f, out);
        out.push_str("</defs>");
    }
    let (mut g, mut c, mut f) = (0, 0, 0);
    write_items_body(items, tint_mode, id_prefix, &mut g, &mut c, &mut f, out);
}
