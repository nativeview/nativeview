//! Per-size SVG chrome rendering for `BoxShapeOverlayManager`:
//! - Pixel-fitted `clip-path: path(<rule>, ...)` for custom shapes and concentric squircles
//! - `overflow: visible` SVG `<foreignObject>` background chrome & per-side even-odd border rings
//! - `BorderStyle` (`None`, `Solid`, `Double`, `Dashed`, `Dotted`) & Wave 1A `DashPattern`
//!   centerline strokes using `resolve_dash_pattern`, `rrect_perimeter`, and `box_shape_perimeter`
//! - Fast Path 2 `Cutout` `data:image/svg+xml` masks (`super::cutout`)
//! - Safari/Firefox squircle `BoxShadow::inset()` SVG `<filter>` layers (`super::shadow`)

use nativeview_abi::num::write_f32;
use nativeview_engine::shape::{
    PathVerb, box_shape_perimeter, emit_box_shape, resolve_dash_pattern, rrect_perimeter,
};
use nativeview_store::NodeId;
use nativeview_tables::tables::{BorderStyle, CornerCurve, StrokeCap};
use nativeview_tables::{BoxShape, BoxShapeView, CornerKind, CornerSpec, DimCoord};
use wasm_bindgen::JsCast;

use crate::css::box_shape::{
    SHAPE_CHROME_ATTR, write_clip_path_path, write_clip_path_path_with_rule, write_path_data,
};

use super::chrome::{
    compute_pad_path, ensure_chrome_bg_fo, measure_padding_box, remove_flat_rects,
    remove_stripe_chrome, render_edge_stripe_chrome, render_solid_chrome_borders,
};
use super::cutout::render_cutout_at_size;
use super::shadow::render_inset_shadows;
use super::{STROKE_STYLE, ShapeEntry, VECTOR_NS};

#[inline]
fn is_concave_corner(kind: CornerKind) -> bool {
    match kind.canonical() {
        CornerKind::Scoop | CornerKind::Notch => true,
        CornerKind::Superellipse(k) => k < 0.0,
        _ => false,
    }
}

#[inline]
fn inset_corners_for_box(corners: [CornerSpec; 4], min_dim: f32, inset_px: f32) -> [CornerSpec; 4] {
    corners.map(|c| {
        let base_r = c.radius.resolve(min_dim).max(0.0);
        let r = if base_r <= 0.0 {
            0.0
        } else if is_concave_corner(c.kind) {
            (base_r + inset_px).max(0.0)
        } else {
            (base_r - inset_px).max(0.0)
        };
        CornerSpec::new(DimCoord::px(r), c.kind)
    })
}

fn centerline_perimeter(shape: &BoxShape, w: f32, h: f32, bw: f32) -> f32 {
    let cw = (w - bw).max(0.0);
    let ch = (h - bw).max(0.0);
    if cw <= 0.0 || ch <= 0.0 {
        return 0.0;
    }
    let half = 0.5 * bw;
    match shape {
        BoxShape::None => 2.0 * (cw + ch),
        BoxShape::Capsule => rrect_perimeter(cw, ch, 0.5 * cw.min(ch), CornerCurve::Circular),
        BoxShape::Rect { corners } => {
            let c0 = corners[0];
            let uniform_px = c0.radius.pct.abs() <= 1e-5
                && corners.iter().all(|c| {
                    c.kind == c0.kind
                        && c.radius.pct.abs() <= 1e-5
                        && (c.radius.px - c0.radius.px).abs() <= 1e-3
                });
            if uniform_px && matches!(c0.kind, CornerKind::Round | CornerKind::Squircle) {
                let curve = if c0.kind == CornerKind::Squircle {
                    CornerCurve::Continuous
                } else {
                    CornerCurve::Circular
                };
                return rrect_perimeter(cw, ch, (c0.radius.px - half).max(0.0), curve);
            }
            let inset_corners = inset_corners_for_box(*corners, w.min(h), half);
            box_shape_perimeter(BoxShapeView::Rect { corners: inset_corners }, cw, ch)
        }
        BoxShape::Circle { cx, cy, radius } => {
            let mut r = *radius;
            r.px -= half;
            box_shape_perimeter(BoxShapeView::Circle { cx: *cx, cy: *cy, radius: r }, w, h)
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            let (mut rx2, mut ry2) = (*rx, *ry);
            rx2.px -= half;
            ry2.px -= half;
            box_shape_perimeter(BoxShapeView::Ellipse { cx: *cx, cy: *cy, rx: rx2, ry: ry2 }, w, h)
        }
        BoxShape::Inset { top, right, bottom, left, corners } => {
            let iw_outer = (w - left.resolve(w) - right.resolve(w)).max(0.0);
            let ih_outer = (h - top.resolve(h) - bottom.resolve(h)).max(0.0);
            let iw = (iw_outer - bw).max(0.0);
            let ih = (ih_outer - bw).max(0.0);
            if iw <= 0.0 || ih <= 0.0 {
                return 0.0;
            }
            let inset_corners = inset_corners_for_box(*corners, iw_outer.min(ih_outer), half);
            box_shape_perimeter(BoxShapeView::Rect { corners: inset_corners }, iw, ih)
        }
        BoxShape::RoundedPolygon(_) | BoxShape::Path(_) => {
            measure_emitted_length(shape, w, h, half)
        }
    }
}

fn measure_emitted_length(shape: &BoxShape, w: f32, h: f32, inset_px: f32) -> f32 {
    const NODES: [f32; 5] = [0.046_910_08, 0.230_765_34, 0.5, 0.769_234_66, 0.953_089_9];
    const WEIGHTS: [f32; 5] = [0.118_463_44, 0.239_314_34, 0.284_444_44, 0.239_314_34, 0.118_463_44];
    let mut start = (0.0f32, 0.0f32);
    let mut cur = (0.0f32, 0.0f32);
    let mut has_subpath = false;
    let mut total = 0.0f32;
    emit_box_shape(shape, 0.0, 0.0, w, h, inset_px, |verb| match verb {
        PathVerb::MoveTo(x, y) => {
            start = (x, y);
            cur = (x, y);
            has_subpath = true;
        }
        PathVerb::LineTo(x, y) => {
            total += (x - cur.0).hypot(y - cur.1);
            cur = (x, y);
        }
        PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            let (ax, ay) = (c1x - cur.0, c1y - cur.1);
            let (bx, by) = (c2x - c1x, c2y - c1y);
            let (cx, cy) = (x - c2x, y - c2y);
            for i in 0..5 {
                let t = NODES[i];
                let mt = 1.0 - t;
                let dx = 3.0 * mt * mt * ax + 6.0 * mt * t * bx + 3.0 * t * t * cx;
                let dy = 3.0 * mt * mt * ay + 6.0 * mt * t * by + 3.0 * t * t * cy;
                total += WEIGHTS[i] * dx.hypot(dy);
            }
            cur = (x, y);
        }
        PathVerb::Close => {
            if has_subpath {
                total += (start.0 - cur.0).hypot(start.1 - cur.1);
                cur = start;
                has_subpath = false;
            }
        }
    });
    total
}

#[inline]
const fn stroke_cap_attr(cap: StrokeCap) -> &'static str {
    match cap {
        StrokeCap::Butt => "butt",
        StrokeCap::Round => "round",
        StrokeCap::Square => "square",
    }
}

/// Renders all active overlay layers (clip-path, cutout mask, SVG background chrome, SVG inset
/// shadows, SVG border stroke / even-odd rings) for `entry` at `(w, h)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_entry_at_size(
    doc: &web_sys::Document,
    id: NodeId,
    id_scope: Option<&str>,
    entry: &mut ShapeEntry,
    w: f32,
    h: f32,
    path_scratch: &mut String,
    pad_path_scratch: &mut String,
    ring_scratch: &mut String,
    clip_scratch: &mut String,
    style_scratch: &mut String,
) {
    // 1. Direct pixel-fitted `clip-path: path(<rule>, ...)` for explicit `Visual::clip_path` or concentric.
    if let Some(clip) = entry.direct_clip_source() {
        path_scratch.clear();
        write_path_data(clip, 0.0, 0.0, w, h, 0.0, path_scratch);
        clip_scratch.clear();
        write_clip_path_path_with_rule(path_scratch, clip.fill_rule(), clip_scratch);
        if !path_scratch.is_empty() && *clip_scratch != entry.last_clip_path {
            entry.last_clip_path.clear();
            entry.last_clip_path.push_str(clip_scratch);
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.style().set_property("clip-path", clip_scratch);
            }
        }
    }

    // 2. Fast Path 2 pixel-exact `data:image/svg+xml` cutout mask (composed with active fading edge).
    if let Some(ref cutout) = entry.cutout {
        render_cutout_at_size(
            &entry.el,
            cutout,
            entry.scroll_fade,
            w,
            h,
            path_scratch,
            clip_scratch,
            &mut entry.cached_cutout,
        );
    }

    // 3. Measure border-shape outer path and padding box; publish `--nv-bs-path` when chrome-managed.
    let pad = measure_padding_box(&entry.el, w, h, entry.border_widths);
    entry.last_pad = pad;
    path_scratch.clear();
    if let Some(border) = &entry.border {
        write_path_data(&border.shape, 0.0, 0.0, w, h, 0.0, path_scratch);
    }
    let uses_chrome = entry.uses_border_chrome();
    if uses_chrome && !path_scratch.is_empty() {
        clip_scratch.clear();
        write_clip_path_path(path_scratch, clip_scratch);
        if *clip_scratch != entry.last_shape_path {
            entry.last_shape_path.clear();
            entry.last_shape_path.push_str(clip_scratch);
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.style().set_property("--nv-bs-path", clip_scratch);
            }
        }
    }

    let has_border = entry.has_border();
    let has_stripe = entry.edge_stripe.is_some();
    let wants_shadow = entry.border.is_some() && !entry.inset_shadows.is_empty();
    let need_chrome = !path_scratch.is_empty() && (uses_chrome || has_border || wants_shadow || has_stripe);
    if !need_chrome {
        remove_chrome(entry);
        return;
    }

    let explicit_custom_shape = entry.border_needs_clip && entry.explicit_clip && !entry.concentric_owned;
    if explicit_custom_shape {
        compute_pad_path(entry, w, h, pad, path_scratch, pad_path_scratch);
    }
    let Some(chrome) = ensure_chrome_vector(
        doc, entry, w, h, pad, uses_chrome, explicit_custom_shape,
        path_scratch, pad_path_scratch, style_scratch,
    ) else { return };

    // 4. Border rendering (W1 solid / per-side ring + `<foreignObject>` chrome vs WT DashPattern/Double).
    let custom_stroke_style = entry.dash_pattern.is_some()
        || matches!(entry.border_style, BorderStyle::Double | BorderStyle::Dashed | BorderStyle::Dotted);
    if !custom_stroke_style && (uses_chrome || explicit_custom_shape) {
        render_solid_chrome_borders(
            doc, &chrome, entry, w, h, pad, uses_chrome,
            path_scratch, pad_path_scratch, ring_scratch, style_scratch,
        );
    } else {
        remove_flat_rects(entry);
        if uses_chrome {
            ensure_chrome_bg_fo(doc, &chrome, entry);
        } else if let Some(fo) = entry.chrome_bg_fo.take() {
            fo.remove();
        }
        if let Some(pp) = entry.pad_path_el.take() {
            pp.remove();
        }
        if has_border && let Some(border) = entry.border.as_ref() {
            let bw = if entry.border_width > 0.0 {
                entry.border_width
            } else {
                entry.border_widths.iter().copied().fold(0.0f32, f32::max)
            };
            let style = entry.border_style;
            let shape = border.shape.clone();
            render_border_paths(doc, &chrome, entry, &shape, w, h, bw, style, ring_scratch, style_scratch);
        } else {
            remove_border_paths(entry);
        }
    }

    // 5. Curved SVG `<filter>` inset shadows (inserted behind border paths, above `<foreignObject>`).
    let border_front: Option<web_sys::Node> = entry
        .path_el
        .as_deref()
        .or(entry.flat_rect_els[0].as_deref())
        .cloned();
    if wants_shadow && let Some(border) = entry.border.as_ref() {
        let shape = border.shape.clone();
        render_inset_shadows(
            doc,
            &chrome,
            border_front.as_ref(),
            id,
            id_scope,
            &shape,
            w,
            h,
            if entry.border_style == BorderStyle::None { 0.0 } else { entry.border_width },
            &entry.inset_shadows,
            &mut entry.shadow_dom,
            ring_scratch,
            style_scratch,
        );
    } else {
        entry.shadow_dom.remove();
    }

    // 6. Accent EdgeStripe clipped to the padding-box contour (above `<foreignObject>`, behind shadows & borders).
    if has_stripe && let Some(border) = entry.border.as_ref() {
        let shape = border.shape.clone();
        let stripe_before: Option<web_sys::Node> = entry
            .shadow_dom
            .defs_el
            .as_deref()
            .cloned()
            .or(border_front);
        render_edge_stripe_chrome(
            doc,
            &chrome,
            stripe_before.as_ref(),
            id,
            id_scope,
            &shape,
            w,
            h,
            pad,
            entry,
            ring_scratch,
            style_scratch,
        );
    } else {
        remove_stripe_chrome(entry);
    }
}

#[allow(clippy::too_many_arguments)]
fn ensure_chrome_vector(
    doc: &web_sys::Document,
    entry: &mut ShapeEntry,
    w: f32,
    h: f32,
    pad: (f32, f32, f32, f32),
    uses_chrome: bool,
    explicit_custom_shape: bool,
    path_scratch: &str,
    pad_path_scratch: &str,
    style_scratch: &mut String,
) -> Option<web_sys::Element> {
    let chrome = match &entry.chrome_el {
        Some(c) => c.clone(),
        None => {
            let c = doc.create_element_ns(Some(VECTOR_NS), "svg").ok()?;
            let _ = c.set_attribute(SHAPE_CHROME_ATTR, "1");
            let _ = c.set_attribute("aria-hidden", "true");
            let _ = entry.el.append_child(&c);
            entry.chrome_el = Some(c.clone());
            c
        }
    };
    if chrome.parent_element().as_ref() != Some(&entry.el) {
        let _ = entry.el.append_child(&chrome);
    }
    let (left_off, top_off) = if uses_chrome || explicit_custom_shape {
        (pad.0, pad.1)
    } else {
        let css_bw = if entry.border_style == BorderStyle::None { 0.0 } else { entry.border_width };
        (css_bw, css_bw)
    };
    style_scratch.clear();
    style_scratch.push_str("position:absolute;left:");
    if left_off > 0.0 { style_scratch.push('-'); }
    write_f32(style_scratch, left_off);
    style_scratch.push_str("px;top:");
    if top_off > 0.0 { style_scratch.push('-'); }
    write_f32(style_scratch, top_off);
    style_scratch.push_str("px;width:");
    write_f32(style_scratch, w);
    style_scratch.push_str("px;height:");
    write_f32(style_scratch, h);
    style_scratch.push_str("px;pointer-events:none;overflow:visible");
    if uses_chrome {
        style_scratch.push_str(";z-index:var(--nv-bs-ov-z,auto);clip-path:");
        write_clip_path_path(path_scratch, style_scratch);
    } else if explicit_custom_shape {
        style_scratch.push_str(";--nv-bs-ep:var(--nv-bs-vis) ");
        write_clip_path_path(path_scratch, style_scratch);
        style_scratch.push_str(";clip-path:var(--nv-bs-ep,");
        write_clip_path_path(pad_path_scratch, style_scratch);
        style_scratch.push(')');
    }
    crate::events::wasm_helpers::set_style_text(&chrome, style_scratch);

    style_scratch.clear();
    style_scratch.push_str("0 0 ");
    write_f32(style_scratch, w);
    style_scratch.push(' ');
    write_f32(style_scratch, h);
    let _ = chrome.set_attribute("viewBox", style_scratch);
    Some(chrome)
}

#[allow(clippy::too_many_arguments)]
fn render_border_paths(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    entry: &mut ShapeEntry,
    shape: &BoxShape,
    w: f32,
    h: f32,
    bw: f32,
    style: BorderStyle,
    path_scratch: &mut String,
    buf: &mut String,
) {
    let ensure_path = |slot: &mut Option<web_sys::Element>| -> Option<web_sys::Element> {
        if let Some(p) = slot.as_ref() {
            return Some(p.clone());
        }
        let p = doc.create_element_ns(Some(VECTOR_NS), "path").ok()?;
        let _ = p.set_attribute("fill", "none");
        crate::events::wasm_helpers::set_style_text(&p, STROKE_STYLE);
        let _ = p.set_attribute("stroke-linejoin", "round");
        let _ = chrome.append_child(&p);
        *slot = Some(p.clone());
        Some(p)
    };

    match style {
        BorderStyle::None => remove_border_paths(entry),
        BorderStyle::Solid => {
            if let Some(p2) = entry.path_el_2.take() { p2.remove(); }
            path_scratch.clear();
            let (inset, stroke_w) = if entry.border_needs_clip && !entry.explicit_clip {
                (0.0, bw * 2.0)
            } else {
                (0.5 * bw, bw)
            };
            write_path_data(shape, 0.0, 0.0, w, h, inset, path_scratch);
            if path_scratch.is_empty() {
                remove_border_paths(entry);
                return;
            }
            if let Some(p) = ensure_path(&mut entry.path_el) {
                let _ = p.set_attribute("d", path_scratch);
                set_stroke_width(&p, stroke_w, buf);
                let _ = p.remove_attribute("stroke-dasharray");
                let _ = p.remove_attribute("stroke-linecap");
            }
        }
        BorderStyle::Double if bw >= 1.5 => {
            let band = (bw / 3.0).max(1.0);
            path_scratch.clear();
            write_path_data(shape, 0.0, 0.0, w, h, band * 0.5, path_scratch);
            if let Some(p1) = ensure_path(&mut entry.path_el) {
                let _ = p1.set_attribute("d", path_scratch);
                set_stroke_width(&p1, band, buf);
                let _ = p1.remove_attribute("stroke-dasharray");
                let _ = p1.remove_attribute("stroke-linecap");
            }
            path_scratch.clear();
            write_path_data(shape, 0.0, 0.0, w, h, bw - band * 0.5, path_scratch);
            if !path_scratch.is_empty() && let Some(p2) = ensure_path(&mut entry.path_el_2) {
                let _ = p2.set_attribute("d", path_scratch);
                set_stroke_width(&p2, band, buf);
                let _ = p2.remove_attribute("stroke-dasharray");
                let _ = p2.remove_attribute("stroke-linecap");
            } else if let Some(p2) = entry.path_el_2.take() {
                p2.remove();
            }
        }
        BorderStyle::Double => {
            if let Some(p2) = entry.path_el_2.take() { p2.remove(); }
            path_scratch.clear();
            write_path_data(shape, 0.0, 0.0, w, h, 0.5 * bw, path_scratch);
            if let Some(p) = ensure_path(&mut entry.path_el) {
                let _ = p.set_attribute("d", path_scratch);
                set_stroke_width(&p, bw, buf);
                let _ = p.remove_attribute("stroke-dasharray");
                let _ = p.remove_attribute("stroke-linecap");
            }
        }
        BorderStyle::Dashed | BorderStyle::Dotted => {
            if let Some(p2) = entry.path_el_2.take() { p2.remove(); }
            path_scratch.clear();
            write_path_data(shape, 0.0, 0.0, w, h, 0.5 * bw, path_scratch);
            if path_scratch.is_empty() {
                remove_border_paths(entry);
                return;
            }
            let perimeter = centerline_perimeter(shape, w, h, bw);
            let resolved = resolve_dash_pattern(style, bw, perimeter, entry.dash_pattern);
            if let Some(p) = ensure_path(&mut entry.path_el) {
                let _ = p.set_attribute("d", path_scratch);
                set_stroke_width(&p, bw, buf);
                if let Some(dash) = resolved {
                    let (on, off) = if dash.on < 1e-3 && dash.cap != StrokeCap::Butt {
                        let eps = 0.01f32.min(dash.off * 0.5);
                        (eps, (dash.on + dash.off - eps).max(0.01))
                    } else {
                        (dash.on, dash.off)
                    };
                    buf.clear();
                    write_f32(buf, on);
                    buf.push(' ');
                    write_f32(buf, off);
                    let _ = p.set_attribute("stroke-dasharray", buf);
                    let _ = p.set_attribute("stroke-linecap", stroke_cap_attr(dash.cap));
                } else {
                    let _ = p.remove_attribute("stroke-dasharray");
                    let _ = p.remove_attribute("stroke-linecap");
                }
            }
        }
    }
}

#[inline]
fn set_stroke_width(p: &web_sys::Element, sw: f32, buf: &mut String) {
    buf.clear();
    write_f32(buf, sw);
    let _ = p.set_attribute("stroke-width", buf);
}

fn remove_border_paths(entry: &mut ShapeEntry) {
    if let Some(p) = entry.path_el.take() { p.remove(); }
    if let Some(p2) = entry.path_el_2.take() { p2.remove(); }
    if let Some(pp) = entry.pad_path_el.take() { pp.remove(); }
    remove_flat_rects(entry);
}

pub(super) fn remove_chrome(entry: &mut ShapeEntry) {
    entry.shadow_dom.remove();
    remove_stripe_chrome(entry);
    remove_border_paths(entry);
    if let Some(fo) = entry.chrome_bg_fo.take() { fo.remove(); }
    if let Some(c) = entry.chrome_el.take() { c.remove(); }
}
