//! Fast Path 2 (`wasm32` `ResizeObserver`) pixel-exact `data:image/svg+xml` evenodd mask
//! rendering for [`nativeview_tables::tables::MaskImageView::Cutout`] shapes that cannot be
//! expressed purely in CSS `radial-gradient(...)` (e.g. stadium pill `Inset` cutouts, squircles,
//! polygons, paths, and `%`-radius circles on non-square boxes).
//!
//! Multiple cutout shapes compose via De Morgan's Law (`mask-composite: intersect;
//! -webkit-mask-composite: source-in`) with one self-contained `data:image/svg+xml` evenodd layer
//! per shape — zero `<mask id>` fragment references, obeying `[INV:web-multi-surface-isolation]`.

use nativeview_store::ResourceId;
use nativeview_tables::tables::MaskImageView;
use nativeview_tables::BoxShape;
use wasm_bindgen::JsCast;

use crate::css::box_shape::write_path_data;
use crate::css::values::mask_cutout::{cutout_needs_wasm_mask, write_vector_cutout_data_uri};

/// Generous pixel padding around `[0, w] × [0, h]` for unclipped (`clip_to_box: false`) Fast Path 2
/// SVG cutout layers so outer focus rings, outlines, and drop shadows remain visible while off-box
/// holes still punch cleanly through them.
const UNCLIPPED_CUTOUT_PAD_PX: f32 = 128.0;
const UNCLIPPED_CUTOUT_POS: &str = "-128px -128px";
const UNCLIPPED_CUTOUT_SIZE: &str = "calc(100% + 256px) calc(100% + 256px)";

/// Tracked WASM-rendered `MaskImageView::Cutout` payload for one live node.
pub(super) struct TrackedCutout {
    pub(super) res: ResourceId,
    pub(super) clip_to_box: bool,
    pub(super) shapes: Vec<BoxShape>,
}

/// Cached last-written inline mask state so `reapply_cached_inline` restores it after
/// `sync_full_element` rewrites `style`, without any DOM readback (`[INV:web-no-dom-readback]`).
#[derive(Default)]
pub(super) struct CachedCutoutMask {
    pub(super) image: String,
    pub(super) multi_layer: bool,
    pub(super) clip_to_box: bool,
}

impl CachedCutoutMask {
    #[inline]
    pub(super) fn is_active(&self) -> bool {
        !self.image.is_empty()
    }
}

/// Updates `prev` from `mask_res` / `mask_view`, setting `changed` when the cutout changed.
pub(super) fn track_cutout(
    res: ResourceId,
    mask_view: Option<MaskImageView<'_>>,
    prev: Option<TrackedCutout>,
    changed: &mut bool,
) -> Option<TrackedCutout> {
    let needed = mask_view.filter(cutout_needs_wasm_mask);
    match (needed, prev) {
        (Some(_), Some(p)) if p.res == res && !res.is_none() => Some(p),
        (Some(MaskImageView::Cutout { clip_to_box, shapes, .. }), _) => {
            *changed = true;
            Some(TrackedCutout { res, clip_to_box, shapes: shapes.to_vec() })
        }
        (_, None) => None,
        (_, Some(_)) => {
            *changed = true;
            None
        }
    }
}

/// Computes and writes the pixel-exact `data:image/svg+xml` cutout `mask-image` properties onto
/// `el` for box dimensions `(w, h)`.
pub(super) fn render_cutout_at_size(
    el: &web_sys::Element,
    cutout: &TrackedCutout,
    w: f32,
    h: f32,
    path_scratch: &mut String,
    mask_scratch: &mut String,
    cached: &mut CachedCutoutMask,
) {
    mask_scratch.clear();
    let pad = if cutout.clip_to_box { 0.0 } else { UNCLIPPED_CUTOUT_PAD_PX };
    let mut layer_count = 0usize;
    for shape in &cutout.shapes {
        path_scratch.clear();
        write_path_data(shape, 0.0, 0.0, w, h, 0.0, path_scratch);
        if path_scratch.is_empty() {
            continue;
        }
        if layer_count > 0 {
            mask_scratch.push(',');
        }
        write_vector_cutout_data_uri(path_scratch, w, h, pad, !cutout.clip_to_box, mask_scratch);
        layer_count += 1;
    }

    if layer_count == 0 {
        if cached.is_active() {
            clear_cutout_inline(el, cached);
        }
        return;
    }

    let multi = layer_count >= 2;
    if cached.image == *mask_scratch
        && cached.multi_layer == multi
        && cached.clip_to_box == cutout.clip_to_box
    {
        return;
    }
    cached.image.clear();
    cached.image.push_str(mask_scratch);
    cached.multi_layer = multi;
    cached.clip_to_box = cutout.clip_to_box;
    apply_cutout_inline(el, cached);
}

/// Applies the cached cutout mask properties to `el`'s inline style.
pub(super) fn apply_cutout_inline(el: &web_sys::Element, cached: &CachedCutoutMask) {
    if !cached.is_active() {
        return;
    }
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    let _ = style.set_property("mask-image", &cached.image);
    let _ = style.set_property("-webkit-mask-image", &cached.image);
    let (size, pos) = if cached.clip_to_box {
        ("100% 100%", "0 0")
    } else {
        (UNCLIPPED_CUTOUT_SIZE, UNCLIPPED_CUTOUT_POS)
    };
    let _ = style.set_property("mask-size", size);
    let _ = style.set_property("-webkit-mask-size", size);
    let _ = style.set_property("mask-position", pos);
    let _ = style.set_property("-webkit-mask-position", pos);
    let _ = style.set_property("mask-repeat", "no-repeat");
    let _ = style.set_property("-webkit-mask-repeat", "no-repeat");
    if cached.multi_layer {
        let _ = style.set_property("mask-composite", "intersect");
        let _ = style.set_property("-webkit-mask-composite", "source-in");
    } else {
        let _ = style.set_property("mask-composite", "add");
        let _ = style.set_property("-webkit-mask-composite", "source-over");
    }
    let _ = style.set_property("mask-clip", if cached.clip_to_box { "border-box" } else { "no-clip" });
    let _ = style.set_property("mask-mode", "alpha");
}

/// Removes all inline cutout mask properties previously written by this module.
pub(super) fn clear_cutout_inline(el: &web_sys::Element, cached: &mut CachedCutoutMask) {
    if !cached.is_active() {
        return;
    }
    cached.image.clear();
    cached.multi_layer = false;
    cached.clip_to_box = false;
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    for prop in [
        "mask-image",
        "-webkit-mask-image",
        "mask-size",
        "-webkit-mask-size",
        "mask-position",
        "-webkit-mask-position",
        "mask-repeat",
        "-webkit-mask-repeat",
        "mask-composite",
        "-webkit-mask-composite",
        "mask-clip",
        "mask-mode",
    ] {
        let _ = style.remove_property(prop);
    }
}
