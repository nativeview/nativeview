//! Dual fast-path CSS serialization and self-contained SVG `data:image/svg+xml` encoding for
//! [`nativeview_tables::tables::MaskImageView::Cutout`].
//!
//! - **Fast Path 1 (Pure CSS, zero-JS, SSR-safe)**: Every `Circle` (with px radius) and `Ellipse`
//!   cutout emits a crisp `radial-gradient(...)` layer (`transparent` inside the hole, `#000`
//!   outside), composed via De Morgan's Law (`mask-composite: intersect; -webkit-mask-composite:
//!   source-in`) when `shapes.len() >= 2`.
//! - **Fast Path 2 (Arbitrary `BoxShape` cutouts)**: Pure-percentage shapes emit a normalized
//!   `viewBox='0 0 100 100' preserveAspectRatio='none'` `data:image/svg+xml` evenodd mask in SSR;
//!   pixel-dependent shapes (e.g. stadium pill `Inset`, squircles, `%`-radius circles on non-square
//!   boxes) upgrade via `BoxShapeOverlayManager` to pixel-exact `viewBox='0 0 W H'` evenodd
//!   `data:image/svg+xml` layers composed via De Morgan's Law (zero document-global `<mask id>`,
//!   obeying `[INV:web-multi-surface-isolation]`).

use nativeview_abi::num::write_f32;
use nativeview_tables::tables::CutoutShapesView;
#[cfg(any(target_arch = "wasm32", test))]
use nativeview_tables::tables::MaskImageView;
use nativeview_tables::{BoxShapeView, CornerSpec, DimCoord};

use crate::css::box_shape::{write_css_coord, write_path_data_view};
use crate::css::canonical_f32;

/// Returns `true` when `shape` is represented with exact pixel accuracy by Fast Path 1 pure CSS
/// `radial-gradient(...)` (requiring zero WASM `ResizeObserver` hydration).
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn cutout_shape_is_pure_css_exact(shape: BoxShapeView<'_>) -> bool {
    match shape {
        BoxShapeView::None => true,
        BoxShapeView::Circle { radius, .. } => radius.pct.abs() <= 1e-5,
        BoxShapeView::Ellipse { .. } => true,
        _ => false,
    }
}

/// Returns `true` when `mask` is a `MaskImageView::Cutout` containing at least one shape that
/// requires pixel-exact `wasm32` `ResizeObserver` `data:image/svg+xml` evaluation.
#[cfg(any(target_arch = "wasm32", test))]
#[inline]
pub(crate) fn cutout_needs_wasm_mask(mask: &MaskImageView<'_>) -> bool {
    match *mask {
        MaskImageView::Cutout { shapes, .. } => {
            shapes.iter().any(|s| !cutout_shape_is_pure_css_exact(s))
        }
        _ => false,
    }
}

/// Returns `true` when `shape` has zero pixel-dependent components so a `0..100` normalized SVG
/// `viewBox="0 0 100 100" preserveAspectRatio="none"` path is exact in SSR without knowing `(W, H)`.
fn is_pure_percent_shape(shape: BoxShapeView<'_>) -> bool {
    let coord_pure_pct = |c: DimCoord| c.px.abs() <= 1e-4;
    let corners_pure_pct = |cs: [CornerSpec; 4]| cs.iter().all(|c| coord_pure_pct(c.radius));
    match shape {
        BoxShapeView::None => true,
        BoxShapeView::Rect { corners } => corners_pure_pct(corners),
        BoxShapeView::Inset { top, right, bottom, left, corners } => {
            coord_pure_pct(top)
                && coord_pure_pct(right)
                && coord_pure_pct(bottom)
                && coord_pure_pct(left)
                && corners_pure_pct(corners)
        }
        BoxShapeView::RoundedPolygon(verts) => {
            verts.len() >= 3
                && (0..verts.len()).all(|i| {
                    verts.get(i).is_some_and(|v| {
                        coord_pure_pct(v.x) && coord_pure_pct(v.y) && v.radius.abs() <= 1e-4
                    })
                })
        }
        BoxShapeView::Path(cmds) => {
            if cmds.is_empty() {
                return false;
            }
            let mut ok = true;
            cmds.for_each(|cmd| match cmd {
                nativeview_tables::ShapeCmd::MoveTo(x, y)
                | nativeview_tables::ShapeCmd::LineTo(x, y) => {
                    ok &= coord_pure_pct(x) && coord_pure_pct(y);
                }
                nativeview_tables::ShapeCmd::QuadTo { cx, cy, x, y } => {
                    ok &= coord_pure_pct(cx)
                        && coord_pure_pct(cy)
                        && coord_pure_pct(x)
                        && coord_pure_pct(y);
                }
                nativeview_tables::ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    ok &= coord_pure_pct(c1x)
                        && coord_pure_pct(c1y)
                        && coord_pure_pct(c2x)
                        && coord_pure_pct(c2y)
                        && coord_pure_pct(x)
                        && coord_pure_pct(y);
                }
                nativeview_tables::ShapeCmd::Close => {}
            });
            ok
        }
        BoxShapeView::Capsule | BoxShapeView::Circle { .. } | BoxShapeView::Ellipse { .. } => false,
    }
}

/// Writes a self-contained `url("data:image/svg+xml,...")` evenodd cutout layer for path data `d`
/// inside `[-pad, w + pad] × [-pad, h + pad]` (opaque `#000` everywhere in the padded box except
/// inside `d`).
///
/// When `pad > 0`, extending the SVG `viewBox` and outer matte past `[0, w] × [0, h]` preserves
/// outer rings, outlines, and drop shadows under `clip_to_box: false` while still composing
/// arbitrary overlapping `k >= 2` holes via De Morgan `mask-composite: intersect` /
/// `-webkit-mask-composite: source-in` with zero xor double-inversion bugs.
///
/// Emits zero `<mask id>` / fragment references, satisfying `[INV:web-multi-surface-isolation]`
/// and working identically across Chrome, Safari, and Firefox.
pub(crate) fn write_vector_cutout_data_uri(
    d: &str,
    w: f32,
    h: f32,
    pad: f32,
    stretch: bool,
    out: &mut String,
) {
    let w = canonical_f32(w);
    let h = canonical_f32(h);
    let p = if pad.is_finite() && pad > 0.0 { canonical_f32(pad) } else { 0.0 };
    let vx = canonical_f32(-p);
    let vy = canonical_f32(-p);
    let vw = canonical_f32(w + 2.0 * p);
    let vh = canonical_f32(h + 2.0 * p);
    let x1 = canonical_f32(w + p);
    let y1 = canonical_f32(h + p);
    out.push_str("url(\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='");
    write_f32(out, vx);
    out.push(' ');
    write_f32(out, vy);
    out.push(' ');
    write_f32(out, vw);
    out.push(' ');
    write_f32(out, vh);
    out.push('\'');
    if stretch {
        out.push_str(" preserveAspectRatio='none'");
    }
    out.push_str("%3E%3Cpath fill-rule='evenodd' fill='%23000' d='M");
    write_f32(out, vx);
    out.push(' ');
    write_f32(out, vy);
    out.push('H');
    write_f32(out, x1);
    out.push('V');
    write_f32(out, y1);
    out.push('H');
    write_f32(out, vx);
    out.push_str("Z ");
    out.push_str(d);
    out.push_str("'/%3E%3C/svg%3E\")");
}

/// Writes a non-negative `<length-percentage>` for CSS `radial-gradient(ellipse <rx> <ry> ...)`.
fn write_non_neg_coord(c: DimCoord, out: &mut String) {
    let may_neg = (c.px.is_finite() && c.px < 0.0) || (c.pct.is_finite() && c.pct < 0.0);
    if may_neg {
        out.push_str("max(0px,");
        write_css_coord(c, out);
        out.push(')');
    } else {
        write_css_coord(c, out);
    }
}

/// Pixel padding around `[0, w] × [0, h]` for unclipped (`!clip_to_box`) Fast Path 1 CSS
/// `radial-gradient` layers, matching Fast Path 2's 128px padded non-repeating matte so outer
/// rings/shadows stay unclipped without `mask-repeat: repeat` tiling ghost holes.
const UNCLIPPED_GRAD_PAD_PX: f32 = 128.0;

/// Maps an element-box center coordinate `c = pct * W + px` into the padded gradient box of extent
/// `W_img = W + 2 * pad` placed at `mask-position: -pad`, preserving `pct * W_img + px' - pad == c`.
#[inline]
fn pad_grad_center(c: DimCoord, clip_to_box: bool) -> DimCoord {
    if clip_to_box {
        c
    } else {
        DimCoord::new(c.pct, c.px + UNCLIPPED_GRAD_PAD_PX * (1.0 - 2.0 * c.pct))
    }
}

/// Maps an element-box radius `r = pct * W + px` into the padded gradient box of extent
/// `W_img = W + 2 * pad`, preserving `pct * W_img + px' == r`.
#[inline]
fn pad_grad_extent(r: DimCoord, clip_to_box: bool) -> DimCoord {
    if clip_to_box || r.pct.abs() <= 1e-5 {
        r
    } else {
        DimCoord::new(r.pct, r.px - 2.0 * UNCLIPPED_GRAD_PAD_PX * r.pct)
    }
}

/// Writes one CSS `<mask-image>` layer for `shape` when SSR/CSS-representable.
/// Returns `Some(is_svg_url)` when a layer was written, or `None` when WASM pixel size is required.
fn write_cutout_shape_css_layer(
    shape: BoxShapeView<'_>,
    clip_to_box: bool,
    out: &mut String,
) -> Option<bool> {
    match shape {
        BoxShapeView::None => {
            out.push_str("linear-gradient(#000 0 0)");
            Some(false)
        }
        BoxShapeView::Circle { cx, cy, radius } => {
            let cx = pad_grad_center(cx, clip_to_box);
            let cy = pad_grad_center(cy, clip_to_box);
            if radius.pct.abs() <= 1e-5 {
                let r = canonical_f32(radius.px);
                if r <= 0.0 {
                    out.push_str("linear-gradient(#000 0 0)");
                } else {
                    out.push_str("radial-gradient(circle at ");
                    write_css_coord(cx, out);
                    out.push(' ');
                    write_css_coord(cy, out);
                    out.push_str(",transparent max(0px,calc(");
                    write_f32(out, r);
                    out.push_str("px - 0.25px)),#000 calc(");
                    write_f32(out, r);
                    out.push_str("px + 0.25px))");
                }
            } else {
                // SSR fallback (exact for square boxes such as avatars; upgraded by WASM on
                // non-square boxes for CSS Shapes `hypot(w, h) / sqrt(2)` circle radius parity).
                let rad = pad_grad_extent(radius, clip_to_box);
                out.push_str("radial-gradient(ellipse ");
                write_non_neg_coord(rad, out);
                out.push(' ');
                write_non_neg_coord(rad, out);
                out.push_str(" at ");
                write_css_coord(cx, out);
                out.push(' ');
                write_css_coord(cy, out);
                out.push_str(",transparent max(0px,calc(100% - 0.25px)),#000 calc(100% + 0.25px))");
            }
            Some(false)
        }
        BoxShapeView::Ellipse { cx, cy, rx, ry } => {
            let rx_empty = rx.is_zero() || (rx.pct <= 1e-5 && rx.px <= 0.0);
            let ry_empty = ry.is_zero() || (ry.pct <= 1e-5 && ry.px <= 0.0);
            if rx_empty || ry_empty {
                out.push_str("linear-gradient(#000 0 0)");
            } else {
                out.push_str("radial-gradient(ellipse ");
                write_non_neg_coord(pad_grad_extent(rx, clip_to_box), out);
                out.push(' ');
                write_non_neg_coord(pad_grad_extent(ry, clip_to_box), out);
                out.push_str(" at ");
                write_css_coord(pad_grad_center(cx, clip_to_box), out);
                out.push(' ');
                write_css_coord(pad_grad_center(cy, clip_to_box), out);
                out.push_str(",transparent max(0px,calc(100% - 0.25px)),#000 calc(100% + 0.25px))");
            }
            Some(false)
        }
        other if is_pure_percent_shape(other) => {
            let mut d = String::new();
            write_path_data_view(other, 0.0, 0.0, 100.0, 100.0, 0.0, &mut d);
            if d.is_empty() {
                out.push_str("linear-gradient(#000 0 0)");
                Some(false)
            } else {
                let pad = if clip_to_box { 0.0 } else { 100.0 };
                write_vector_cutout_data_uri(&d, 100.0, 100.0, pad, true, out);
                Some(true)
            }
        }
        _ => None,
    }
}

/// Serializes the CSS `<mask-image>` value of a `Cutout` mask into `out`, returning
/// `(emitted_layers, svg_layer_bitmask)`. Writes `none` if zero shapes are CSS/SSR-emittable.
pub(crate) fn write_cutout_mask_value(
    shapes: CutoutShapesView<'_>,
    clip_to_box: bool,
    out: &mut String,
) -> (usize, u64) {
    let mut count = 0usize;
    let mut svg_mask = 0u64;
    let mut layer = String::new();
    for shape in shapes.iter() {
        layer.clear();
        if let Some(is_svg) = write_cutout_shape_css_layer(shape, clip_to_box, &mut layer) {
            if count > 0 {
                out.push(',');
            }
            out.push_str(&layer);
            if is_svg && count < 64 {
                svg_mask |= 1u64 << count;
            }
            count += 1;
        }
    }
    if count == 0 {
        out.push_str("none");
    }
    (count, svg_mask)
}

fn write_per_layer_prop(
    prop: &str,
    count: usize,
    svg_mask: u64,
    svg_val: &str,
    grad_val: &str,
    out: &mut String,
) {
    out.push_str(prop);
    for i in 0..count {
        if i > 0 {
            out.push(',');
        }
        let is_svg = i < 64 && (svg_mask & (1u64 << i)) != 0;
        out.push_str(if is_svg { svg_val } else { grad_val });
    }
    out.push(';');
}

/// Emits complete `mask-image`, `-webkit-mask-image`, `mask-size`, `mask-position`, `mask-repeat`,
/// `mask-composite` / `-webkit-mask-composite`, `mask-clip`, and (on patches) `mask-mode:alpha`
/// declarations for a `Cutout` mask.
pub(crate) fn write_cutout_mask_decls(
    shapes: CutoutShapesView<'_>,
    clip_to_box: bool,
    is_patch: bool,
    out: &mut String,
) {
    let mut val = String::new();
    let (count, svg_mask) = write_cutout_mask_value(shapes, clip_to_box, &mut val);
    if count == 0 {
        if is_patch {
            out.push_str(
                "mask-image:none;-webkit-mask-image:none;mask-composite:add;-webkit-mask-composite:source-over;mask-clip:border-box;mask-mode:alpha;",
            );
        }
        return;
    }
    out.push_str("mask-image:");
    out.push_str(&val);
    out.push_str(";-webkit-mask-image:");
    out.push_str(&val);
    out.push(';');
    let has_svg = svg_mask != 0;
    let all_svg = count <= 64 && svg_mask == (if count == 64 { u64::MAX } else { (1u64 << count) - 1 });
    if has_svg {
        if clip_to_box {
            out.push_str(
                "mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;",
            );
            if is_patch {
                out.push_str("mask-position:0 0;-webkit-mask-position:0 0;");
            }
        } else if all_svg {
            out.push_str(
                "mask-size:300% 300%;-webkit-mask-size:300% 300%;mask-position:50% 50%;-webkit-mask-position:50% 50%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;",
            );
        } else {
            for prop in ["mask-size:", "-webkit-mask-size:"] {
                write_per_layer_prop(
                    prop,
                    count,
                    svg_mask,
                    "300% 300%",
                    "calc(100% + 256px) calc(100% + 256px)",
                    out,
                );
            }
            for prop in ["mask-position:", "-webkit-mask-position:"] {
                write_per_layer_prop(prop, count, svg_mask, "50% 50%", "-128px -128px", out);
            }
            out.push_str("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;");
        }
    } else if !clip_to_box {
        out.push_str(
            "mask-size:calc(100% + 256px) calc(100% + 256px);-webkit-mask-size:calc(100% + 256px) calc(100% + 256px);mask-position:-128px -128px;-webkit-mask-position:-128px -128px;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;",
        );
    } else if is_patch {
        out.push_str(
            "mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-position:0 0;-webkit-mask-position:0 0;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;",
        );
    }
    if count >= 2 {
        out.push_str("mask-composite:intersect;-webkit-mask-composite:source-in;");
    } else if is_patch {
        out.push_str("mask-composite:add;-webkit-mask-composite:source-over;");
    }
    if !clip_to_box {
        out.push_str("mask-clip:no-clip;");
    } else if is_patch {
        out.push_str("mask-clip:border-box;");
    }
    if is_patch {
        out.push_str("mask-mode:alpha;");
    }
}
