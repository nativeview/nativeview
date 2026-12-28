//! Safari/Firefox curved SVG `<filter>` inset `BoxShadow` fallback for `CornerCurve::Continuous`
//! and custom `BoxShape` nodes when `!web_caps().has(WebCap::CornerShapeSquircle)`.
//!
//! Strictly obeys:
//! - `[INV:web-multi-surface-isolation]`: every `<clipPath id>` and `<filter id>` is scoped via
//!   `scope_dom_id(id_scope, ...)` + `NodeId::raw()` + shadow index.
//! - `[INV:web-no-dom-readback]`: tracks `<defs>` and `<g>` handles in Rust, never reading DOM
//!   children or attributes back.
//! - Safari SVG `<filter>` requirement: sets explicit `filterUnits="userSpaceOnUse"` with padded
//!   bounds and `color-interpolation-filters="sRGB"`.

use nativeview_abi::num::{write_f32, write_u64};
use nativeview_engine::shape::physical_blur_sigma;
use nativeview_store::{NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{BoxShadow, BoxShadows};
use nativeview_tables::BoxShape;

use crate::css::box_shape::write_path_data;
use crate::css::canonical_f32;
use crate::document_host::scope::scope_dom_id;

use super::VECTOR_NS;

/// Collects visible inset `BoxShadow`s from `store` when `rid` is set.
pub(super) fn collect_inset_shadows(store: &NodeStore, rid: ResourceId) -> Vec<BoxShadow> {
    if rid.is_none() {
        return Vec::new();
    }
    let Some(shadows) = store.resource::<BoxShadows>(rid) else {
        return Vec::new();
    };
    shadows.iter().filter(|s| s.inset && s.color.a() > 0).collect()
}

/// Owned DOM handles for the curved SVG inset-shadow layers inside a node's chrome `<svg>`.
#[derive(Default)]
pub(super) struct ShadowChromeDom {
    pub(super) defs_el: Option<web_sys::Element>,
    pub(super) group_el: Option<web_sys::Element>,
}

impl ShadowChromeDom {
    pub(super) fn remove(&mut self) {
        if let Some(d) = self.defs_el.take() {
            d.remove();
        }
        if let Some(g) = self.group_el.take() {
            g.remove();
        }
    }
}

/// Rebuilds the curved inset-shadow `<defs>` and `<g>` inside `chrome` (inserted before
/// `before_node`, i.e. behind border stroke paths).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_inset_shadows(
    doc: &web_sys::Document,
    chrome: &web_sys::Element,
    before_node: Option<&web_sys::Node>,
    id: NodeId,
    id_scope: Option<&str>,
    shape: &BoxShape,
    w: f32,
    h: f32,
    border_width: f32,
    shadows: &[BoxShadow],
    dom: &mut ShadowChromeDom,
    path_scratch: &mut String,
    buf: &mut String,
) {
    dom.remove();
    if shadows.is_empty() {
        return;
    }
    path_scratch.clear();
    write_path_data(shape, 0.0, 0.0, w, h, border_width, path_scratch);
    if path_scratch.is_empty() {
        return;
    }

    let (Ok(defs), Ok(group)) = (
        doc.create_element_ns(Some(VECTOR_NS), "defs"),
        doc.create_element_ns(Some(VECTOR_NS), "g"),
    ) else {
        return;
    };

    let raw_clip_id = format!("nv-bs-sc-{}", id.raw());
    let clip_id = scope_dom_id(id_scope, &raw_clip_id);
    if let (Ok(cp), Ok(cp_path)) = (
        doc.create_element_ns(Some(VECTOR_NS), "clipPath"),
        doc.create_element_ns(Some(VECTOR_NS), "path"),
    ) {
        let _ = cp.set_attribute("id", &clip_id);
        let _ = cp_path.set_attribute("clip-rule", "evenodd");
        let _ = cp_path.set_attribute("d", path_scratch);
        let _ = cp.append_child(&cp_path);
        let _ = defs.append_child(&cp);
    }

    buf.clear();
    buf.push_str("url(#");
    buf.push_str(&clip_id);
    buf.push(')');
    let _ = group.set_attribute("clip-path", buf);

    let mut hole_scratch = String::new();
    // CSS paints shadows back-to-front (last declared shadow on bottom, first on top).
    for (idx, s) in shadows.iter().enumerate().rev() {
        let sigma = physical_blur_sigma(s.blur_radius, 1.0);
        let blur_pad = sigma.map_or(0.0, |sg| (sg * 3.5).ceil());
        let ox = canonical_f32(s.offset_x);
        let oy = canonical_f32(s.offset_y);
        let spread = canonical_f32(s.spread_radius);
        let pad = (blur_pad + ox.abs() + oy.abs() + spread.abs() + 8.0).ceil();

        let filter_attr = if let Some(sg) = sigma {
            let raw_fid = format!("nv-bs-sf-{}-{idx}", id.raw());
            let fid = scope_dom_id(id_scope, &raw_fid);
            if let (Ok(flt), Ok(blur_el)) = (
                doc.create_element_ns(Some(VECTOR_NS), "filter"),
                doc.create_element_ns(Some(VECTOR_NS), "feGaussianBlur"),
            ) {
                let _ = flt.set_attribute("id", &fid);
                let _ = flt.set_attribute("filterUnits", "userSpaceOnUse");
                let _ = flt.set_attribute("color-interpolation-filters", "sRGB");
                set_num_attr(&flt, "x", -pad, buf);
                set_num_attr(&flt, "y", -pad, buf);
                set_num_attr(&flt, "width", w + pad * 2.0, buf);
                set_num_attr(&flt, "height", h + pad * 2.0, buf);
                set_num_attr(&blur_el, "stdDeviation", sg, buf);
                let _ = flt.append_child(&blur_el);
                let _ = defs.append_child(&flt);
                Some(fid.into_owned())
            } else {
                None
            }
        } else {
            None
        };

        hole_scratch.clear();
        write_path_data(shape, ox, oy, w, h, border_width + spread, &mut hole_scratch);

        path_scratch.clear();
        path_scratch.push('M');
        write_f32(path_scratch, -pad);
        path_scratch.push(' ');
        write_f32(path_scratch, -pad);
        path_scratch.push('H');
        write_f32(path_scratch, w + pad);
        path_scratch.push('V');
        write_f32(path_scratch, h + pad);
        path_scratch.push('H');
        write_f32(path_scratch, -pad);
        path_scratch.push('Z');
        if !hole_scratch.is_empty() {
            path_scratch.push(' ');
            path_scratch.push_str(&hole_scratch);
        }

        let Ok(layer) = doc.create_element_ns(Some(VECTOR_NS), "path") else { continue };
        let _ = layer.set_attribute("fill-rule", "evenodd");
        let _ = layer.set_attribute("d", path_scratch);
        buf.clear();
        buf.push_str("rgb(");
        write_u64(buf, u64::from(s.color.r()));
        buf.push(',');
        write_u64(buf, u64::from(s.color.g()));
        buf.push(',');
        write_u64(buf, u64::from(s.color.b()));
        buf.push(')');
        let _ = layer.set_attribute("fill", buf);
        if s.color.a() < 255 {
            set_num_attr(&layer, "fill-opacity", f32::from(s.color.a()) / 255.0, buf);
        }
        if let Some(fid) = filter_attr {
            buf.clear();
            buf.push_str("url(#");
            buf.push_str(&fid);
            buf.push(')');
            let _ = layer.set_attribute("filter", buf);
        }
        let _ = group.append_child(&layer);
    }

    let _ = chrome.insert_before(&defs, before_node);
    let _ = chrome.insert_before(&group, before_node);
    dom.defs_el = Some(defs);
    dom.group_el = Some(group);
}

#[inline]
fn set_num_attr(el: &web_sys::Element, name: &str, v: f32, buf: &mut String) {
    buf.clear();
    write_f32(buf, canonical_f32(v));
    let _ = el.set_attribute(name, buf);
}
