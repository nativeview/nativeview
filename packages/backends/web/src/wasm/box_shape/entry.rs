//! `ShapeEntry` state and shape-tracking helpers for [`super::BoxShapeOverlayManager`].

use nativeview_store::{NodeId, NodeStore, ResourceId};
use nativeview_tables::tables::{
    BorderCornerJoin, BorderStyle, BoxBorders, BoxShadow, CornerShapeKind, DashPattern,
    ResolvedEdgeStripe, ScrollAxes, Visual, VisualRef,
};
use nativeview_tables::{BoxShape, BoxShapeView, CornerSpec};
use wasm_bindgen::JsCast;

use crate::css::borders::{has_rounded_or_shaped_corners, resolve_node_borders_for_css};
use crate::css::box_shape::{
    active_box_shape, needs_wasm_box_shape_overlay, needs_wasm_clip_path_overlay,
    node_border_shape_for, scalar_squircle_for, web_corner_curves,
};

use super::chrome::clear_border_chrome_host_style;
use super::cutout::{CachedCutoutMask, TrackedCutout, clear_cutout_inline};
use super::render::remove_chrome;
use super::shadow::ShadowChromeDom;

/// One overlay-rendered shape and the `nv.res.box_shape` resource it was materialized from.
pub(super) struct TrackedShape {
    pub(super) res: ResourceId,
    pub(super) shape: BoxShape,
}

pub(super) struct ShapeEntry {
    pub(super) el: web_sys::Element,
    pub(super) border: Option<TrackedShape>,
    pub(super) clip: Option<TrackedShape>,
    pub(super) cutout: Option<TrackedCutout>,
    pub(super) border_width: f32,
    /// Active per-side border widths `[top, right, bottom, left]` (`0.0` for `0px` / `BorderStyle::None`).
    pub(super) border_widths: [f32; 4],
    /// Physical bitmask (`[Top=0, Right=1, Bottom=2, Left=3]`) of flat-clipped solid border sides.
    pub(super) flat_clip_mask: u8,
    /// Maps physical edge `phys` -> CSS slot `0..4` (`--nv-fb-c<slot>`), swapping 1<->3 in RTL.
    pub(super) flat_clip_slots: [u8; 4],
    /// Resolved physical accent edge stripe painted inside the padding-box contour, if visible.
    pub(super) edge_stripe: Option<ResolvedEdgeStripe>,
    pub(super) box_borders_res: ResourceId,
    pub(super) is_rtl: bool,
    pub(super) border_style: BorderStyle,
    pub(super) dash_pattern: Option<DashPattern>,
    pub(super) border_needs_clip: bool,
    pub(super) concentric_owned: bool,
    pub(super) explicit_clip: bool,
    pub(super) is_static_pos: bool,
    pub(super) host_chrome_active: bool,
    pub(super) set_relative_pos: bool,
    pub(super) suppress_host_bc: bool,
    pub(super) inset_shadows: Vec<BoxShadow>,
    pub(super) chrome_el: Option<web_sys::Element>,
    pub(super) chrome_bg_fo: Option<web_sys::Element>,
    pub(super) stripe_defs_el: Option<web_sys::Element>,
    pub(super) stripe_group_el: Option<web_sys::Element>,
    pub(super) path_el: Option<web_sys::Element>,
    pub(super) path_el_2: Option<web_sys::Element>,
    pub(super) pad_path_el: Option<web_sys::Element>,
    pub(super) flat_rect_els: [Option<web_sys::Element>; 2],
    pub(super) flat_pad_rect_els: [Option<web_sys::Element>; 2],
    pub(super) shadow_dom: ShadowChromeDom,
    pub(super) last_w: f32,
    pub(super) last_h: f32,
    pub(super) last_pad: (f32, f32, f32, f32),
    pub(super) last_shape_path: String,
    pub(super) last_clip_path: String,
    pub(super) scroll_fade: Option<(ScrollAxes, f32, bool)>,
    pub(super) cached_cutout: CachedCutoutMask,
}

impl ShapeEntry {
    /// `true` when the border shape coordinates host clip/fill/border via `--nv-bs-ov-*` + `<svg>`
    /// chrome (non-concentric `CustomHybrid` border shape without an explicit `Visual::clip_path`).
    #[inline]
    pub(super) fn uses_border_chrome(&self) -> bool {
        self.border.is_some()
            && self.border_needs_clip
            && !self.explicit_clip
            && !self.concentric_owned
    }

    /// Shape that requires a direct inline `clip-path: path(...)` on the host element:
    /// explicit `Visual::clip_path`, or a `concentric_owned` squircle without explicit clip.
    #[inline]
    pub(super) fn direct_clip_source(&self) -> Option<&BoxShape> {
        match (&self.clip, &self.border) {
            (Some(c), _) => Some(&c.shape),
            (None, Some(b))
                if self.concentric_owned && self.border_needs_clip && !self.explicit_clip =>
            {
                Some(&b.shape)
            }
            _ => None,
        }
    }

    #[inline]
    pub(super) fn has_border(&self) -> bool {
        self.border_widths.iter().any(|&w| w > 0.0)
            || (self.border_width > 0.0 && self.border_style != BorderStyle::None)
    }

    #[inline]
    pub(super) fn has_non_flat_border(&self) -> bool {
        (0..4).any(|i| self.border_widths[i] > 0.0 && (self.flat_clip_mask & (1u8 << i)) == 0)
    }

    #[inline]
    pub(super) fn wants_suppress_host_bc(&self) -> bool {
        self.flat_clip_mask != 0 && !self.has_non_flat_border()
    }

    #[inline]
    pub(super) fn uniform_border_width(&self) -> Option<f32> {
        if self.flat_clip_mask != 0 {
            return None;
        }
        let w0 = self.border_widths[0];
        (w0 > 0.0 && self.border_widths.iter().all(|&w| (w - w0).abs() <= 1e-4)).then_some(w0)
    }
}

/// Resolves physical flat-clipped border mask, CSS variable slot mapping, and visible physical
/// `EdgeStripe` for `id` using the shared `ResolvedBoxBorders` predicate.
pub(super) fn resolve_entry_flat_and_stripe(
    store: &NodeStore,
    id: NodeId,
    vis: VisualRef<'_>,
    bb: Option<&BoxBorders>,
    is_rtl: bool,
    border_view: Option<BoxShapeView<'_>>,
) -> (u8, [u8; 4], Option<ResolvedEdgeStripe>) {
    let resolved_phys = resolve_node_borders_for_css(store, id, vis, bb, is_rtl);
    let logical_inline = bb.is_some_and(|b| b.logical_inline);
    let mut flat_mask = 0u8;
    let mut flat_slots = [0u8, 1, 2, 3];
    if vis.border_corner_join() == BorderCornerJoin::FlatClip
        && has_rounded_or_shaped_corners(
            vis,
            border_view.or_else(|| node_border_shape_for(store, Some(id), vis)),
        )
        && resolved_phys.has_any_flat_clipped_side()
    {
        for phys in 0..4 {
            if resolved_phys.is_flat_clipped_side(phys) {
                flat_mask |= 1u8 << phys;
            }
        }
        if logical_inline && is_rtl {
            flat_slots = [0, 3, 2, 1];
        }
    }
    let stripe = resolved_phys.stripe.filter(|s| s.is_visible());
    (flat_mask, flat_slots, stripe)
}

pub(super) fn overlay_shape(view: Option<BoxShapeView<'_>>, clip: bool) -> Option<BoxShapeView<'_>> {
    let view = view?;
    let sup = |cap| crate::web_caps().has(cap);
    let needed = if clip {
        needs_wasm_clip_path_overlay(view, sup)
    } else {
        needs_wasm_box_shape_overlay(view, sup)
    };
    needed.then_some(view)
}

/// Resolves the border `BoxShape` for a node with custom `DashPattern` even when its shape is a
/// native-CSS rounded rect or square (no `CustomHybrid` `border_shape`).
pub(super) fn dash_border_shape(store: &NodeStore, id: NodeId, vis: VisualRef<'_>) -> BoxShape {
    if let Some(view) = node_border_shape_for(store, Some(id), vis) {
        return web_corner_curves(view.to_owned());
    }
    let r = if vis.corner_shape() == CornerShapeKind::Square
        || !vis.border_radius().is_finite()
        || vis.border_radius() <= 0.0
    {
        0.0
    } else {
        vis.border_radius()
    };
    BoxShape::Rect { corners: [CornerSpec::round(r); 4] }
}

pub(super) fn track_shape(
    res: ResourceId,
    view: Option<BoxShapeView<'_>>,
    prev: Option<TrackedShape>,
    changed: &mut bool,
) -> Option<TrackedShape> {
    let next = match (view, prev) {
        (Some(_), Some(p)) if p.res == res && !res.is_none() => return Some(p),
        (Some(v), prev) => {
            let shape = web_corner_curves(v.to_owned());
            if prev.is_some_and(|p| p.res == res && p.shape == shape) {
                return Some(TrackedShape { res, shape });
            }
            Some(TrackedShape { res, shape })
        }
        (None, None) => return None,
        (None, Some(_)) => None,
    };
    *changed = true;
    next
}

pub(super) fn track_owned_shape(
    shape: Option<BoxShape>,
    prev: Option<TrackedShape>,
    changed: &mut bool,
) -> Option<TrackedShape> {
    match (shape, prev) {
        (Some(s), Some(p)) if p.res.is_none() && p.shape == s => Some(p),
        (Some(s), _) => {
            *changed = true;
            Some(TrackedShape { res: ResourceId::NONE, shape: s })
        }
        (None, None) => None,
        (None, Some(_)) => {
            *changed = true;
            None
        }
    }
}

#[inline]
pub(super) fn has_overlay_row(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store.try_row::<Visual>(id).is_some_and(|v| {
            !v.border_shape().is_none()
                || !v.clip_path().is_none()
                || scalar_squircle_for(store, Some(id), v).is_some()
                || !v.mask_image().is_none()
                || !v.box_borders().is_none()
                || active_box_shape(store, v.clip_path()).is_some()
        })
}

pub(super) fn teardown_entry_dom(entry: &mut ShapeEntry) {
    remove_chrome(entry);
    if let Some(html_el) = entry.el.dyn_ref::<web_sys::HtmlElement>() {
        if entry.host_chrome_active {
            clear_border_chrome_host_style(html_el, entry.set_relative_pos);
        } else if !entry.last_clip_path.is_empty() {
            let _ = html_el.style().remove_property("clip-path");
        }
    }
    clear_cutout_inline(&entry.el, &mut entry.cached_cutout);
}
