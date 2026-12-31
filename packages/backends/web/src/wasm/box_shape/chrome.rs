//! Host inline-style coordination, padding-box measurement, `<foreignObject>` fill chrome, and
//! solid / per-side even-odd ring border rendering for custom [`BoxShape`] nodes.

use nativeview_abi::num::write_f32;
use nativeview_store::NodeId;
use nativeview_tables::BoxShape;
use wasm_bindgen::JsCast;

use crate::css::box_shape::{
    BG_COLOR_VAR, BORDER_COLOR_VAR, write_path_data, write_path_data_mapped, write_ring_path_data,
};
use crate::document_host::scope::scope_dom_id;

use super::{ShapeEntry, VECTOR_NS};

const XHTML_NS: &str = "http://www.w3.org/1999/xhtml";

const NO_PAINT_STYLE: &str = "fill:none;stroke:none";
const STROKE_ONLY_STYLE: &str = "fill:none;stroke:var(--nv-bs-bc,transparent)";
const RING_FILL_STYLE: &str = "fill:var(--nv-bs-bc,transparent);stroke:none";
const OUTER_EXPLICIT_STROKE_STYLE: &str =
    "fill:none;stroke:var(--nv-bs-bc,transparent);display:var(--nv-bs-ov-fo,none)";
const PAD_EXPLICIT_STROKE_STYLE: &str =
    "fill:none;stroke:var(--nv-bs-bc,transparent);display:var(--nv-bs-ov-pad,block)";
const OUTER_EXPLICIT_RING_STYLE: &str =
    "fill:var(--nv-bs-bc,transparent);stroke:none;display:var(--nv-bs-ov-fo,none)";
const PAD_EXPLICIT_RING_STYLE: &str =
    "fill:var(--nv-bs-bc,transparent);stroke:none;display:var(--nv-bs-ov-pad,block)";
const CHROME_BG_FILL_STYLE: &str = "width:100%;height:100%;background:var(--nv-bs-bg,transparent)";
const CHROME_FO_STYLE: &str = "pointer-events:none;display:var(--nv-bs-ov-fo,none)";

const _: () = {
    const fn has_bytes(haystack: &[u8], needle: &[u8]) -> bool {
        let mut i = 0;
        while i + needle.len() <= haystack.len() {
            let mut j = 0;
            while j < needle.len() && haystack[i + j] == needle[j] {
                j += 1;
            }
            if j == needle.len() {
                return true;
            }
            i += 1;
        }
        false
    }
    assert!(has_bytes(STROKE_ONLY_STYLE.as_bytes(), BORDER_COLOR_VAR.as_bytes()));
    assert!(has_bytes(RING_FILL_STYLE.as_bytes(), BORDER_COLOR_VAR.as_bytes()));
    assert!(has_bytes(CHROME_BG_FILL_STYLE.as_bytes(), BG_COLOR_VAR.as_bytes()));
};

pub(super) fn apply_border_chrome_host_style(
    html_el: &web_sys::HtmlElement,
    set_relative_pos: bool,
    suppress_host_bc: bool,
) {
    let style = html_el.style();
    let _ = style.set_property("isolation", "isolate");
    if set_relative_pos {
        let _ = style.set_property("position", "relative");
    }
    let _ = style.set_property("clip-path", "var(--nv-bs-ov-clip, var(--nv-bs-path, none))");
    let _ = style.set_property("background", "var(--nv-bs-ov-bg, var(--nv-bs-bg, transparent))");
    let bc = if suppress_host_bc {
        "transparent"
    } else {
        "var(--nv-bs-ov-bc, var(--nv-bs-bc, transparent))"
    };
    let _ = style.set_property("border-color", bc);
}

pub(super) fn clear_border_chrome_host_style(
    html_el: &web_sys::HtmlElement,
    had_relative_pos: bool,
) {
    let style = html_el.style();
    for p in ["--nv-bs-path", "clip-path", "background", "border-color", "isolation"] {
        let _ = style.remove_property(p);
    }
    if had_relative_pos {
        let _ = style.remove_property("position");
    }
}

/// Synchronizes host element inline CSS custom properties when entering or leaving border-chrome
/// mode. Returns `true` if `dom_shadow` `"style"` should be invalidated, plus whether inline
/// properties were cleared (requiring a style resync).
pub(super) fn sync_host_inline_state(entry: &mut ShapeEntry) -> (bool, bool) {
    let want_chrome = entry.uses_border_chrome();
    let want_rel = want_chrome && entry.is_static_pos;
    let want_suppress_bc = entry.wants_suppress_host_bc();
    let mut dirty = false;
    let mut cleared = false;
    if want_chrome {
        if !entry.last_clip_path.is_empty() {
            entry.last_clip_path.clear();
            dirty = true;
        }
        if !entry.host_chrome_active
            || entry.set_relative_pos != want_rel
            || entry.suppress_host_bc != want_suppress_bc
        {
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                if entry.set_relative_pos && !want_rel {
                    let _ = html_el.style().remove_property("position");
                }
                apply_border_chrome_host_style(html_el, want_rel, want_suppress_bc);
            }
            entry.host_chrome_active = true;
            entry.set_relative_pos = want_rel;
            entry.suppress_host_bc = want_suppress_bc;
            dirty = true;
        }
    } else {
        if entry.host_chrome_active {
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                clear_border_chrome_host_style(html_el, entry.set_relative_pos);
            }
            entry.host_chrome_active = false;
            entry.set_relative_pos = false;
            entry.suppress_host_bc = false;
            entry.last_shape_path.clear();
            dirty = true;
            cleared = true;
        }
        if entry.direct_clip_source().is_none() && !entry.last_clip_path.is_empty() {
            entry.last_clip_path.clear();
            if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
                let _ = html_el.style().remove_property("clip-path");
            }
            dirty = true;
            cleared = true;
        }
    }
    (dirty, cleared)
}

/// Browser-snapped CSS padding box `(left, top, width, height)` inside border-box `(w, h)`.
pub(super) fn measure_padding_box(
    el: &web_sys::Element,
    w: f32,
    h: f32,
    fallback_widths: [f32; 4],
) -> (f32, f32, f32, f32) {
    let pl = (el.client_left() as f32).max(0.0);
    let pt = (el.client_top() as f32).max(0.0);
    let cw = el.client_width() as f32;
    let ch = el.client_height() as f32;
    if cw > 0.0 && ch > 0.0 && pl + cw <= w + 1.0 && pt + ch <= h + 1.0 {
        (pl, pt, cw.min((w - pl).max(0.0)), ch.min((h - pt).max(0.0)))
    } else {
        let [bt, br, bb, bl] = fallback_widths;
        (bl.max(0.0), bt.max(0.0), (w - bl - br).max(0.0), (h - bt - bb).max(0.0))
    }
}

/// Ensures the `<foreignObject>` background-fill layer sits first inside `chrome` (behind inset
/// shadows and border paths) so `overflow: visible` shapes paint background fill without clipping
/// overflowing children.
pub(super) fn ensure_chrome_bg_fo(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    entry: &mut ShapeEntry,
) {
    let fo = match &entry.chrome_bg_fo {
        Some(fo) => fo.clone(),
        None => {
            let (Ok(fo), Ok(div)) = (
                doc.create_element_ns(Some(VECTOR_NS), "foreignObject"),
                doc.create_element_ns(Some(XHTML_NS), "div"),
            ) else {
                return;
            };
            let _ = fo.set_attribute("x", "0");
            let _ = fo.set_attribute("y", "0");
            let _ = fo.set_attribute("width", "100%");
            let _ = fo.set_attribute("height", "100%");
            crate::events::wasm_helpers::set_style_text(&div, CHROME_BG_FILL_STYLE);
            let _ = fo.append_child(&div);
            let first = chrome.first_child();
            let _ = chrome.insert_before(&fo, first.as_ref());
            entry.chrome_bg_fo = Some(fo.clone());
            fo
        }
    };
    crate::events::wasm_helpers::set_style_text(&fo, CHROME_FO_STYLE);
}

fn ensure_outer_path(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    entry: &mut ShapeEntry,
) -> Option<web_sys::Element> {
    if let Some(p) = &entry.path_el {
        let _ = p.set_attribute("data-nv-shape-outer", "1");
        let _ = p.set_attribute("fill-rule", "evenodd");
        return Some(p.clone());
    }
    let p = doc.create_element_ns(Some(VECTOR_NS), "path").ok()?;
    let _ = p.set_attribute("data-nv-shape-outer", "1");
    let _ = p.set_attribute("fill-rule", "evenodd");
    let _ = p.set_attribute("stroke-linejoin", "round");
    let _ = chrome.append_child(&p);
    entry.path_el = Some(p.clone());
    Some(p)
}

/// Axis-aligned strip rectangle `(x, y, width, height)` for physical edge `phys` (`0=Top,
/// 1=Right, 2=Bottom, 3=Left`) of thickness `bw` flush inside `(ox, oy, ow, oh)`.
#[inline]
fn strip_rect_geom(phys: usize, ox: f32, oy: f32, ow: f32, oh: f32, bw: f32) -> (f32, f32, f32, f32) {
    let t = bw.max(0.0);
    match phys {
        0 => (ox, oy, ow.max(0.0), t.min(oh.max(0.0))),
        1 => (ox + (ow - t).max(0.0), oy, t.min(ow.max(0.0)), oh.max(0.0)),
        2 => (ox, oy + (oh - t).max(0.0), ow.max(0.0), t.min(oh.max(0.0))),
        _ => (ox, oy, t.min(ow.max(0.0)), oh.max(0.0)),
    }
}

fn set_rect_geom(rect: &web_sys::Element, x: f32, y: f32, w: f32, h: f32, buf: &mut String) {
    for (attr, val) in [("x", x), ("y", y), ("width", w), ("height", h)] {
        buf.clear();
        write_f32(buf, val);
        let _ = rect.set_attribute(attr, buf);
    }
}

pub(super) fn remove_flat_rects(entry: &mut ShapeEntry) {
    for slot in entry.flat_rect_els.iter_mut().chain(entry.flat_pad_rect_els.iter_mut()) {
        if let Some(el) = slot.take() {
            el.remove();
        }
    }
}

pub(super) fn remove_stripe_chrome(entry: &mut ShapeEntry) {
    if let Some(d) = entry.stripe_defs_el.take() {
        d.remove();
    }
    if let Some(g) = entry.stripe_group_el.take() {
        g.remove();
    }
}

#[allow(clippy::too_many_arguments)]
fn render_flat_clip_rects(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    entry: &mut ShapeEntry,
    w: f32,
    h: f32,
    pad: (f32, f32, f32, f32),
    uses_chrome: bool,
    buf: &mut String,
) {
    let mut count = 0usize;
    for phys in 0..4 {
        if (entry.flat_clip_mask & (1u8 << phys)) == 0 || entry.border_widths[phys] <= 0.0 || count >= 2 {
            continue;
        }
        let css_slot = entry.flat_clip_slots[phys];
        let bw = entry.border_widths[phys];
        let (x, y, rw, rh) = strip_rect_geom(phys, 0.0, 0.0, w, h, bw);
        let rect = match &entry.flat_rect_els[count] {
            Some(el) => el.clone(),
            None => {
                let Ok(el) = doc.create_element_ns(Some(VECTOR_NS), "rect") else { break };
                let _ = el.set_attribute("data-nv-shape-flat", "1");
                let _ = chrome.append_child(&el);
                entry.flat_rect_els[count] = Some(el.clone());
                el
            }
        };
        set_rect_geom(&rect, x, y, rw, rh, buf);
        buf.clear();
        buf.push_str("fill:var(--nv-fb-c");
        buf.push((b'0' + (css_slot & 3)) as char);
        buf.push_str(",transparent);stroke:none");
        if !uses_chrome {
            buf.push_str(";display:var(--nv-bs-ov-fo,none)");
        }
        crate::events::wasm_helpers::set_style_text(&rect, buf);

        if !uses_chrome {
            let (px, py, prw, prh) = strip_rect_geom(phys, pad.0, pad.1, pad.2, pad.3, bw);
            let prect = match &entry.flat_pad_rect_els[count] {
                Some(el) => el.clone(),
                None => {
                    let Ok(el) = doc.create_element_ns(Some(VECTOR_NS), "rect") else { break };
                    let _ = el.set_attribute("data-nv-shape-flat-pad", "1");
                    let _ = chrome.append_child(&el);
                    entry.flat_pad_rect_els[count] = Some(el.clone());
                    el
                }
            };
            set_rect_geom(&prect, px, py, prw, prh, buf);
            buf.clear();
            buf.push_str("fill:var(--nv-fb-c");
            buf.push((b'0' + (css_slot & 3)) as char);
            buf.push_str(",transparent);stroke:none;display:var(--nv-bs-ov-pad,block)");
            crate::events::wasm_helpers::set_style_text(&prect, buf);
        }
        count += 1;
    }
    for idx in count..2 {
        if let Some(el) = entry.flat_rect_els[idx].take() { el.remove(); }
        if let Some(el) = entry.flat_pad_rect_els[idx].take() { el.remove(); }
    }
    if uses_chrome {
        for slot in &mut entry.flat_pad_rect_els {
            if let Some(el) = slot.take() { el.remove(); }
        }
    }
}

/// Renders an [`EdgeStripe`] inside `chrome` clipped to the exact padding-box shape contour,
/// inserted before `before_node` (above `<foreignObject>` fill, behind inset shadows and borders).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_edge_stripe_chrome(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    before_node: Option<&web_sys::Node>,
    id: NodeId,
    id_scope: Option<&str>,
    shape: &BoxShape,
    w: f32,
    h: f32,
    pad: (f32, f32, f32, f32),
    entry: &mut ShapeEntry,
    path_scratch: &mut String,
    buf: &mut String,
) {
    remove_stripe_chrome(entry);
    let Some(st) = entry.edge_stripe.filter(|s| s.is_visible()) else { return };
    path_scratch.clear();
    let w0 = entry.border_widths[0];
    let uniform = entry.border_widths.iter().all(|&bw| (bw - w0).abs() <= 1e-4);
    if uniform {
        write_path_data(shape, 0.0, 0.0, w, h, w0, path_scratch);
    } else {
        write_path_data_mapped(shape, w, h, pad.0, pad.1, pad.2, pad.3, path_scratch);
    }
    if path_scratch.is_empty() { return; }
    let (Ok(defs), Ok(cp), Ok(cp_path), Ok(group), Ok(rect)) = (
        doc.create_element_ns(Some(VECTOR_NS), "defs"),
        doc.create_element_ns(Some(VECTOR_NS), "clipPath"),
        doc.create_element_ns(Some(VECTOR_NS), "path"),
        doc.create_element_ns(Some(VECTOR_NS), "g"),
        doc.create_element_ns(Some(VECTOR_NS), "rect"),
    ) else { return };
    let raw_clip_id = format!("nv-bs-es-{}", id.raw());
    let clip_id = scope_dom_id(id_scope, &raw_clip_id);
    let _ = cp.set_attribute("id", &clip_id);
    let _ = cp_path.set_attribute("clip-rule", "evenodd");
    let _ = cp_path.set_attribute("d", path_scratch);
    let _ = cp.append_child(&cp_path);
    let _ = defs.append_child(&cp);

    let _ = group.set_attribute("data-nv-shape-stripe", "1");
    buf.clear();
    buf.push_str("url(#");
    buf.push_str(&clip_id);
    buf.push(')');
    let _ = group.set_attribute("clip-path", buf);
    let (rx, ry, rw, rh) = strip_rect_geom(st.side as usize, pad.0, pad.1, pad.2, pad.3, st.width);
    set_rect_geom(&rect, rx, ry, rw, rh, buf);
    crate::events::wasm_helpers::set_style_text(&rect, "fill:var(--nv-es-c,transparent);stroke:none");
    let _ = group.append_child(&rect);

    let _ = chrome.insert_before(&defs, before_node);
    let _ = chrome.insert_before(&group, before_node);
    entry.stripe_defs_el = Some(defs);
    entry.stripe_group_el = Some(group);
}

/// Renders W1's solid / per-side even-odd ring border paths (both `uses_border_chrome` and
/// `explicit_clip` outer+padding-box modes), and axis-aligned outer-clipped `<rect>` strips for
/// flat-clipped isolated solid sides.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_solid_chrome_borders(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    entry: &mut ShapeEntry,
    w: f32,
    h: f32,
    pad: (f32, f32, f32, f32),
    uses_chrome: bool,
    path_scratch: &str,
    pad_path_scratch: &str,
    ring_scratch: &mut String,
    style_scratch: &mut String,
) {
    if let Some(p2) = entry.path_el_2.take() {
        p2.remove();
    }
    if entry.flat_clip_mask != 0 {
        render_flat_clip_rects(doc, chrome, entry, w, h, pad, uses_chrome, style_scratch);
        if !entry.has_non_flat_border() {
            if let Some(p) = entry.path_el.take() { p.remove(); }
            if let Some(pp) = entry.pad_path_el.take() { pp.remove(); }
            if uses_chrome {
                ensure_chrome_bg_fo(doc, chrome, entry);
            } else if let Some(fo) = entry.chrome_bg_fo.take() {
                fo.remove();
            }
            return;
        }
    } else {
        remove_flat_rects(entry);
    }

    let Some(path) = ensure_outer_path(doc, chrome, entry) else { return };
    let _ = path.remove_attribute("fill");
    let _ = path.remove_attribute("stroke-dasharray");
    let _ = path.remove_attribute("stroke-linecap");

    let ring_widths = core::array::from_fn(|i| {
        if (entry.flat_clip_mask & (1u8 << i)) != 0 { 0.0 } else { entry.border_widths[i] }
    });
    let has_border = ring_widths.iter().any(|&bw| bw > 0.0);
    let uniform_bw = entry.uniform_border_width();
    style_scratch.clear();
    if let Some(u) = uniform_bw {
        write_f32(style_scratch, u * 2.0);
    } else {
        style_scratch.push('0');
    }

    if uses_chrome {
        if let Some(pp) = entry.pad_path_el.take() {
            pp.remove();
        }
        if uniform_bw.is_some() {
            crate::events::wasm_helpers::set_style_text(&path, STROKE_ONLY_STYLE);
            let _ = path.set_attribute("d", path_scratch);
            let _ = path.set_attribute("stroke-width", style_scratch);
        } else if has_border && let Some(border) = &entry.border {
            write_ring_path_data(&border.shape, w, h, 0.0, 0.0, w, h, ring_widths, ring_scratch);
            crate::events::wasm_helpers::set_style_text(&path, RING_FILL_STYLE);
            let _ = path.set_attribute("d", ring_scratch);
            let _ = path.set_attribute("stroke-width", "0");
        } else {
            crate::events::wasm_helpers::set_style_text(&path, NO_PAINT_STYLE);
            let _ = path.set_attribute("d", path_scratch);
            let _ = path.set_attribute("stroke-width", "0");
        }
        ensure_chrome_bg_fo(doc, chrome, entry);
    } else {
        if let Some(fo) = entry.chrome_bg_fo.take() {
            fo.remove();
        }
        let (pad_l, pad_t, pad_w, pad_h) = pad;
        let pad_path = match &entry.pad_path_el {
            Some(pp) => pp.clone(),
            None => {
                let Ok(pp) = doc.create_element_ns(Some(VECTOR_NS), "path") else { return };
                let _ = pp.set_attribute("data-nv-shape-pad", "1");
                let _ = pp.set_attribute("fill-rule", "evenodd");
                let _ = pp.set_attribute("stroke-linejoin", "round");
                let _ = chrome.append_child(&pp);
                entry.pad_path_el = Some(pp.clone());
                pp
            }
        };
        if uniform_bw.is_some() {
            crate::events::wasm_helpers::set_style_text(&path, OUTER_EXPLICIT_STROKE_STYLE);
            let _ = path.set_attribute("d", path_scratch);
            let _ = path.set_attribute("stroke-width", style_scratch);
            crate::events::wasm_helpers::set_style_text(&pad_path, PAD_EXPLICIT_STROKE_STYLE);
            let _ = pad_path.set_attribute("d", pad_path_scratch);
            let _ = pad_path.set_attribute("stroke-width", style_scratch);
        } else if let Some(border) = &entry.border {
            write_ring_path_data(&border.shape, w, h, 0.0, 0.0, w, h, ring_widths, ring_scratch);
            crate::events::wasm_helpers::set_style_text(&path, OUTER_EXPLICIT_RING_STYLE);
            let _ = path.set_attribute("d", ring_scratch);
            let _ = path.set_attribute("stroke-width", "0");
            write_ring_path_data(&border.shape, w, h, pad_l, pad_t, pad_w, pad_h, ring_widths, ring_scratch);
            crate::events::wasm_helpers::set_style_text(&pad_path, PAD_EXPLICIT_RING_STYLE);
            let _ = pad_path.set_attribute("d", ring_scratch);
            let _ = pad_path.set_attribute("stroke-width", "0");
        }
    }
}

pub(super) fn compute_pad_path(
    entry: &ShapeEntry,
    w: f32,
    h: f32,
    pad: (f32, f32, f32, f32),
    fallback_outer: &str,
    out: &mut String,
) {
    out.clear();
    if let Some(border) = &entry.border {
        write_path_data_mapped(&border.shape, w, h, pad.0, pad.1, pad.2, pad.3, out);
    }
    if out.is_empty() {
        out.push_str(fallback_outer);
    }
}
