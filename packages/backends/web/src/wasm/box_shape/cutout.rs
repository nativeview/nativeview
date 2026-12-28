//! Fast Path 2 (`wasm32` `ResizeObserver`) pixel-exact `data:image/svg+xml` evenodd mask
//! rendering for [`nativeview_tables::tables::MaskImageView::Cutout`] shapes that cannot be
//! expressed purely in CSS `radial-gradient(...)` (e.g. stadium pill `Inset` cutouts, squircles,
//! polygons, paths, and `%`-radius circles on non-square boxes).
//!
//! Multiple cutout shapes compose via De Morgan's Law (`mask-composite: intersect;
//! -webkit-mask-composite: source-in`) with one self-contained `data:image/svg+xml` evenodd layer
//! per shape — zero `<mask id>` fragment references, obeying `[INV:web-multi-surface-isolation]`.
//! When combined with `Scroll::fading_edge_length`, the SVG cutout layers compose directly with
//! the fading-edge layers (`intersect` / `source-in`) instead of overwriting them.

use nativeview_store::ResourceId;
use nativeview_tables::tables::{MaskImageView, ScrollAxes};
use nativeview_tables::BoxShape;
use wasm_bindgen::JsCast;

use crate::css::box_shape::write_path_data;
use crate::css::paint::fading_edge::{fade_mask_tails, write_fade_layers};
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
#[derive(Default, PartialEq)]
pub(super) struct CachedCutoutMask {
    pub(super) image: String,
    pub(super) size: String,
    pub(super) position: String,
    pub(super) clip: String,
    pub(super) composite: String,
    pub(super) webkit_composite: String,
    pub(super) fe_px: Option<f32>,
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
/// `el` for box dimensions `(w, h)`, composing with active `scroll_fade` layers when present.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_cutout_at_size(
    el: &web_sys::Element,
    cutout: &TrackedCutout,
    scroll_fade: Option<(ScrollAxes, f32, bool)>,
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

    let base_clip = if cutout.clip_to_box { "border-box" } else { "no-clip" };
    let (base_size, base_pos) = if cutout.clip_to_box {
        ("100% 100%", "0 0")
    } else {
        (UNCLIPPED_CUTOUT_SIZE, UNCLIPPED_CUTOUT_POS)
    };

    let mut next = CachedCutoutMask::default();
    if let Some((axes, len_dp, clear_scrollbars)) = scroll_fade
        && let Some(tails) = fade_mask_tails(axes, clear_scrollbars)
    {
        let (fade_clip, fade_pos, fade_size, fade_comp) =
            (tails.clip, tails.pos, tails.size, tails.comp);
        next.image.push_str(mask_scratch);
        next.image.push(',');
        let _ = write_fade_layers(axes, clear_scrollbars, &mut next.image);
        for _ in 0..layer_count {
            next.clip.push_str(base_clip);
            next.clip.push(',');
            next.pos_or_size_push(base_pos, base_size);
        }
        next.clip.push_str(fade_clip);
        next.position.push_str(fade_pos);
        next.size.push_str(fade_size);
        for i in 0..layer_count {
            if i > 0 {
                next.composite.push(',');
                next.webkit_composite.push(',');
            }
            next.composite.push_str("intersect");
            next.webkit_composite.push_str("source-in");
        }
        if let Some((sc, wc)) = fade_comp {
            next.composite.push(',');
            next.composite.push_str(sc);
            next.webkit_composite.push(',');
            next.webkit_composite.push_str(wc);
        }
        next.fe_px = Some(len_dp);
    } else {
        next.image.push_str(mask_scratch);
        next.clip.push_str(base_clip);
        next.position.push_str(base_pos);
        next.size.push_str(base_size);
        if layer_count >= 2 {
            next.composite.push_str("intersect");
            next.webkit_composite.push_str("source-in");
        } else {
            next.composite.push_str("add");
            next.webkit_composite.push_str("source-over");
        }
    }

    if *cached == next {
        return;
    }
    *cached = next;
    apply_cutout_inline(el, cached);
}

impl CachedCutoutMask {
    #[inline]
    fn pos_or_size_push(&mut self, pos: &str, size: &str) {
        self.position.push_str(pos);
        self.position.push(',');
        self.size.push_str(size);
        self.size.push(',');
    }
}

/// Applies the cached cutout mask properties to `el`'s inline style.
pub(super) fn apply_cutout_inline(el: &web_sys::Element, cached: &CachedCutoutMask) {
    if !cached.is_active() {
        return;
    }
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    if let Some(len_dp) = cached.fe_px {
        let mut fe = String::with_capacity(12);
        crate::css::write_px(len_dp, &mut fe);
        let _ = style.set_property("--nv-fe", &fe);
    }
    let _ = style.set_property("mask-image", &cached.image);
    let _ = style.set_property("-webkit-mask-image", &cached.image);
    let _ = style.set_property("mask-size", &cached.size);
    let _ = style.set_property("-webkit-mask-size", &cached.size);
    let _ = style.set_property("mask-position", &cached.position);
    let _ = style.set_property("-webkit-mask-position", &cached.position);
    let _ = style.set_property("mask-repeat", "no-repeat");
    let _ = style.set_property("-webkit-mask-repeat", "no-repeat");
    let _ = style.set_property("mask-composite", &cached.composite);
    let _ = style.set_property("-webkit-mask-composite", &cached.webkit_composite);
    let _ = style.set_property("mask-clip", &cached.clip);
    let _ = style.set_property("-webkit-mask-clip", &cached.clip);
    let _ = style.set_property("mask-mode", "alpha");
}

/// Removes all inline cutout mask properties previously written by this module.
pub(super) fn clear_cutout_inline(el: &web_sys::Element, cached: &mut CachedCutoutMask) {
    if !cached.is_active() {
        return;
    }
    let had_fe = cached.fe_px.is_some();
    *cached = CachedCutoutMask::default();
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else { return };
    let style = html_el.style();
    if had_fe {
        let _ = style.remove_property("--nv-fe");
    }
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
        "-webkit-mask-clip",
        "mask-mode",
    ] {
        let _ = style.remove_property(prop);
    }
}
