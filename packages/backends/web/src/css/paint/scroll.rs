//! Scroll container and scroll fading-edge CSS emission (base and patch) extracted from
//! [`super`] to keep paint modules focused and well under the file-size ceiling.

use nativeview_abi::num::write_u64;
use nativeview_store::{prop_written, NodeId, NodeStore, ResourceId, Word};
use nativeview_tables::tables::{
    MaskImageRes, MaskImageView, MaskMode, Overflow, OverflowAnchor, OverscrollBehavior, Scroll,
    ScrollAxes, ScrollRef, ScrollSnapAxis, ScrollSnapStrictness, Scrollbars, Visual,
};

use crate::css::patch::Patched;
use crate::css::{write_decl, Keyword};

use super::fading_edge::{fade_mask_tails, write_fade_layers};

pub(super) fn write_scroll_fading_edge_css(
    axes: ScrollAxes,
    len_dp: f32,
    clear_scrollbars: bool,
    is_patch: bool,
    out: &mut String,
) {
    if !len_dp.is_finite() || len_dp <= 0.0 || axes == ScrollAxes::None {
        return;
    }
    out.push_str("--nv-fe:");
    crate::css::write_px(len_dp, out);
    out.push(';');
    for prop in ["mask-image:", "-webkit-mask-image:"] {
        out.push_str(prop);
        let _ = write_fade_layers(axes, clear_scrollbars, out);
        out.push(';');
    }
    // Exempt classic scrollbar gutters (`border-box \ padding-box`) plus thin overlay strips
    // (`--nv-sb-inline` / `--nv-sb-block`, `0px` when idle / classic / `Scrollbars::Never`).
    // Patches clearing `clear_scrollbars` (e.g. `md:scrollbar-none`) explicitly reset clip/pos/size/
    // composite so stale multi-layer scrollbar-exemption declarations from the base rule cannot linger.
    let extra = match (axes, clear_scrollbars, is_patch) {
        (ScrollAxes::Vertical | ScrollAxes::Horizontal, false, true) => "mask-clip:padding-box;-webkit-mask-clip:padding-box;mask-position:0 0;-webkit-mask-position:0 0;mask-size:100% 100%;-webkit-mask-size:100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add;-webkit-mask-composite:source-over;",
        (ScrollAxes::Both, false, true) => "mask-clip:padding-box,padding-box;-webkit-mask-clip:padding-box,padding-box;mask-position:0 0,0 0;-webkit-mask-position:0 0,0 0;mask-size:100% 100%,100% 100%;-webkit-mask-size:100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:intersect;-webkit-mask-composite:source-in;",
        (ScrollAxes::Both, false, false) => "mask-composite:intersect;-webkit-mask-composite:source-in;",
        (ScrollAxes::Vertical, true, _) => "mask-clip:padding-box,padding-box,border-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box;mask-position:0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0;-webkit-mask-position:0 0,calc((1 - var(--nv-rtl,0)) * 100%) 0,0 0,0 0;mask-size:100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%;-webkit-mask-size:100% 100%,var(--nv-sb-inline,0px) 100%,100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract;-webkit-mask-composite:source-over,source-over,source-out;",
        (ScrollAxes::Horizontal, true, _) => "mask-clip:padding-box,padding-box,border-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box;mask-position:0 0,0 100%,0 0,0 0;-webkit-mask-position:0 0,0 100%,0 0,0 0;mask-size:100% 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%;-webkit-mask-size:100% 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract;-webkit-mask-composite:source-over,source-over,source-out;",
        (ScrollAxes::Both, true, _) => "mask-clip:padding-box,padding-box,border-box,padding-box,padding-box,padding-box;-webkit-mask-clip:padding-box,padding-box,border-box,padding-box,padding-box,padding-box;mask-position:calc((1 - var(--nv-rtl,0)) * 100%) 0,0 100%,0 0,0 0,0 0,0 0;-webkit-mask-position:calc((1 - var(--nv-rtl,0)) * 100%) 0,0 100%,0 0,0 0,0 0,0 0;mask-size:var(--nv-sb-inline,0px) 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%,100% 100%,100% 100%;-webkit-mask-size:var(--nv-sb-inline,0px) 100%,100% var(--nv-sb-block,0px),100% 100%,100% 100%,100% 100%,100% 100%;mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;mask-composite:add,add,subtract,subtract,intersect;-webkit-mask-composite:source-over,source-over,source-out,source-out,source-in;",
        _ => "",
    };
    out.push_str(extra);
}

/// Composes `Visual::mask_image` layers (`M_0..M_{m-1}`) with scroll fading-edge layers
/// (`F_0..F_{k-1}`) via `intersect` / `source-in`, preserving scrollbar gutter exemptions and
/// per-layer `mask-mode` (`luminance` on `M`, `alpha` on `F`).
fn write_composed_visual_and_fading_edge_css(
    mask: &MaskImageView<'_>,
    axes: ScrollAxes,
    len_dp: f32,
    clear_scrollbars: bool,
    is_patch: bool,
    out: &mut String,
) {
    let mut mask_val = String::new();
    let (m, svg_mask, clip, cutout_unclipped, is_luminance) = match *mask {
        MaskImageView::Cutout { clip_to_box, shapes, .. } => {
            let (count, sm) =
                crate::css::values::mask_cutout::write_cutout_mask_value(shapes, clip_to_box, &mut mask_val);
            if count == 0 {
                write_scroll_fading_edge_css(axes, len_dp, clear_scrollbars, is_patch, out);
                return;
            }
            (count, sm, if clip_to_box { "border-box" } else { "no-clip" }, !clip_to_box, false)
        }
        _ => {
            crate::css::values::write_mask_value(mask, &mut mask_val);
            (1usize, 0u64, "border-box", false, mask.mode() == MaskMode::Luminance)
        }
    };
    let Some(tails) = fade_mask_tails(axes, clear_scrollbars) else {
        return;
    };
    let (fade_clip, fade_pos, fade_size, fade_comp) =
        (tails.clip, tails.pos, tails.size, tails.comp);
    out.push_str("--nv-fe:");
    crate::css::write_px(len_dp, out);
    out.push(';');
    let mut fade_k = 0usize;
    for prop in ["mask-image:", "-webkit-mask-image:"] {
        out.push_str(prop);
        out.push_str(&mask_val);
        out.push(',');
        fade_k = write_fade_layers(axes, clear_scrollbars, out);
        out.push(';');
    }
    for prop in ["mask-clip:", "-webkit-mask-clip:"] {
        out.push_str(prop);
        for _ in 0..m {
            out.push_str(clip);
            out.push(',');
        }
        out.push_str(fade_clip);
        out.push(';');
    }
    for prop in ["mask-position:", "-webkit-mask-position:"] {
        out.push_str(prop);
        for i in 0..m {
            let is_svg = i < 64 && (svg_mask & (1u64 << i)) != 0;
            out.push_str(if cutout_unclipped {
                if is_svg { "50% 50%" } else { "-128px -128px" }
            } else {
                "0 0"
            });
            out.push(',');
        }
        out.push_str(fade_pos);
        out.push(';');
    }
    for prop in ["mask-size:", "-webkit-mask-size:"] {
        out.push_str(prop);
        for i in 0..m {
            let is_svg = i < 64 && (svg_mask & (1u64 << i)) != 0;
            out.push_str(if cutout_unclipped {
                if is_svg { "300% 300%" } else { "calc(100% + 256px) calc(100% + 256px)" }
            } else {
                "100% 100%"
            });
            out.push(',');
        }
        out.push_str(fade_size);
        out.push(';');
    }
    out.push_str("mask-repeat:no-repeat;-webkit-mask-repeat:no-repeat;");
    for (prop, op, tail) in [
        ("mask-composite:", "intersect", fade_comp.map(|(s, _)| s)),
        ("-webkit-mask-composite:", "source-in", fade_comp.map(|(_, w)| w)),
    ] {
        out.push_str(prop);
        for i in 0..m {
            if i > 0 {
                out.push(',');
            }
            out.push_str(op);
        }
        if let Some(t) = tail {
            out.push(',');
            out.push_str(t);
        }
        out.push(';');
    }
    if is_luminance {
        out.push_str("mask-mode:");
        for i in 0..m {
            if i > 0 {
                out.push(',');
            }
            out.push_str("luminance");
        }
        for _ in 0..fade_k {
            out.push_str(",alpha");
        }
        out.push(';');
    } else if is_patch {
        out.push_str("mask-mode:alpha;");
    }
}

fn write_mask_or_fading_edge_css(
    store: Option<&NodeStore>,
    visual_mask: Option<ResourceId>,
    axes: ScrollAxes,
    len_dp: f32,
    clear_scrollbars: bool,
    is_patch: bool,
    out: &mut String,
) {
    if let (Some(store), Some(rid)) = (store, visual_mask.filter(|r| !r.is_none()))
        && let Some(mask) = store.resource::<MaskImageRes>(rid)
    {
        write_composed_visual_and_fading_edge_css(
            &mask,
            axes,
            len_dp,
            clear_scrollbars,
            is_patch,
            out,
        );
    } else {
        write_scroll_fading_edge_css(axes, len_dp, clear_scrollbars, is_patch, out);
    }
}

/// `scroll-snap-type` of an explicit snap axis, else of `paging` (the scrolled axes), else `none`.
fn write_scroll_snap_type_css(
    axis: ScrollSnapAxis,
    strictness: ScrollSnapStrictness,
    paging: Option<ScrollAxes>,
    out: &mut String,
) {
    let (axis, strictness) = match (axis, paging) {
        (ScrollSnapAxis::None, Some(axes)) => (
            match axes {
                ScrollAxes::Horizontal => ScrollSnapAxis::X,
                ScrollAxes::Vertical => ScrollSnapAxis::Y,
                ScrollAxes::Both => ScrollSnapAxis::Both,
                ScrollAxes::None => ScrollSnapAxis::None,
            },
            ScrollSnapStrictness::Mandatory,
        ),
        _ => (axis, strictness),
    };
    out.push_str(match axis {
        ScrollSnapAxis::None => {
            out.push_str("scroll-snap-type:none;");
            return;
        }
        ScrollSnapAxis::X => "scroll-snap-type:x ",
        ScrollSnapAxis::Y => "scroll-snap-type:y ",
        ScrollSnapAxis::Both => "scroll-snap-type:both ",
    });
    out.push_str(match strictness {
        ScrollSnapStrictness::Proximity => "proximity;",
        ScrollSnapStrictness::Mandatory => "mandatory;",
    });
}

fn write_scroll_padding_css(top: u16, right: u16, bottom: u16, left: u16, out: &mut String) {
    if top == 0 && right == 0 && bottom == 0 && left == 0 {
        return;
    }
    if top == right && right == bottom && bottom == left {
        out.push_str("scroll-padding:");
        write_u64(out, u64::from(top));
        out.push_str("px;");
        return;
    }
    for (prop, val) in [
        ("scroll-padding-top:", top),
        ("scroll-padding-right:", right),
        ("scroll-padding-bottom:", bottom),
        ("scroll-padding-left:", left),
    ] {
        if val > 0 {
            out.push_str(prop);
            write_u64(out, u64::from(val));
            out.push_str("px;");
        }
    }
}

/// The `overflow` of a scroll container.
pub(in crate::css) fn write_scroll_overflow_css(axes: ScrollAxes, always_bars: bool, out: &mut String) {
    out.push_str(match (axes, always_bars) {
        (ScrollAxes::Vertical, false) => "overflow-y:auto;overflow-x:clip;",
        (ScrollAxes::Vertical, true) => "overflow-y:scroll;overflow-x:clip;",
        (ScrollAxes::Horizontal, false) => "overflow-x:auto;overflow-y:clip;",
        (ScrollAxes::Horizontal, true) => "overflow-x:scroll;overflow-y:clip;",
        (ScrollAxes::Both, false) => "overflow:auto;",
        (ScrollAxes::Both, true) => "overflow:scroll;",
        (ScrollAxes::None, _) => "overflow:hidden;",
    });
}

/// Keeping the visible content in place needs the anchoring of the browser.
fn write_overflow_anchor_css(maintain: bool, anchor: OverflowAnchor, out: &mut String) {
    write_decl("overflow-anchor:", if maintain { "auto" } else { anchor.keyword() }, out);
}

pub(super) fn write_scroll_node_css(
    store: &NodeStore,
    sc: ScrollRef<'_>,
    visual_mask: Option<ResourceId>,
    out: &mut String,
) {
    write_scroll_overflow_css(sc.axes(), sc.scrollbars() == Scrollbars::Always, out);
    let pages = sc.paging() && sc.axes() != ScrollAxes::None;
    if sc.scroll_snap_axis() != ScrollSnapAxis::None || pages {
        write_scroll_snap_type_css(
            sc.scroll_snap_axis(),
            sc.scroll_snap_strictness(),
            pages.then_some(sc.axes()),
            out,
        );
    }
    write_scroll_padding_css(
        sc.scroll_padding_top(),
        sc.scroll_padding_right(),
        sc.scroll_padding_bottom(),
        sc.scroll_padding_left(),
        out,
    );
    if sc.scrollbars() == Scrollbars::Never {
        out.push_str("scrollbar-width:none;");
    }
    for (property, mode) in [
        ("overscroll-behavior-x:", sc.overscroll_behavior_x()),
        ("overscroll-behavior-y:", sc.overscroll_behavior_y()),
    ] {
        if mode != OverscrollBehavior::Auto {
            write_decl(property, mode.keyword(), out);
        }
    }
    if sc.maintain_visible_content_position() || sc.overflow_anchor() != OverflowAnchor::Auto {
        write_overflow_anchor_css(sc.maintain_visible_content_position(), sc.overflow_anchor(), out);
    }
    let len = sc.fading_edge_length();
    if len.is_finite() && len > 0.0 && sc.axes() != ScrollAxes::None {
        write_mask_or_fading_edge_css(
            Some(store),
            visual_mask,
            sc.axes(),
            len,
            sc.scrollbars() != Scrollbars::Never,
            false,
            out,
        );
    }
}

fn resolve_patch_scroll_axes(
    store: Option<&NodeStore>,
    node_id: Option<NodeId>,
    patch_vis: Option<(&[Word], &[u32])>,
) -> ScrollAxes {
    let base_axes = store
        .zip(node_id)
        .and_then(|(s, id)| s.try_row::<Scroll>(id))
        .map(|sc| sc.axes())
        .filter(|&a| a != ScrollAxes::None);
    let base_vis = store.zip(node_id).and_then(|(s, id)| s.try_row::<Visual>(id));
    let mut sx = base_axes.is_some_and(|a| matches!(a, ScrollAxes::Horizontal | ScrollAxes::Both))
        || base_vis.is_some_and(|v| matches!(v.overflow_x(), Overflow::Auto | Overflow::Scroll));
    let mut sy = base_axes.is_some_and(|a| matches!(a, ScrollAxes::Vertical | ScrollAxes::Both))
        || base_vis.is_some_and(|v| matches!(v.overflow_y(), Overflow::Auto | Overflow::Scroll));
    if let Some((vw, vm)) = patch_vis {
        if prop_written(vm, Visual::OVERFLOW_X) {
            sx = matches!(Visual::OVERFLOW_X.get(vw), Overflow::Auto | Overflow::Scroll);
        }
        if prop_written(vm, Visual::OVERFLOW_Y) {
            sy = matches!(Visual::OVERFLOW_Y.get(vw), Overflow::Auto | Overflow::Scroll);
        }
    }
    match (sx, sy) {
        (true, true) => ScrollAxes::Both,
        (true, false) => ScrollAxes::Horizontal,
        (false, true) => ScrollAxes::Vertical,
        (false, false) => if store.is_none() || node_id.is_none() { ScrollAxes::Both } else { ScrollAxes::None },
    }
}

/// Emits patched `Scroll` CSS declarations. Returns `true` when it already emitted the composed
/// `mask-image` declarations (so `write_patch_mask_css` should skip emitting a duplicate mask).
#[allow(clippy::too_many_arguments)]
pub(in crate::css) fn write_patch_scroll_css(
    scw: &[Word],
    scm: &[u32],
    has_sc: bool,
    patch_vis: Option<(&[Word], &[u32])>,
    store: Option<&NodeStore>,
    node_id: Option<NodeId>,
    patch_mask_id: Option<ResourceId>,
    out: &mut String,
) -> bool {
    if !has_sc || !nativeview_tables::usage::scroll_used() {
        return false;
    }
    for (prop_name, field) in [
        ("scroll-padding-top:", Scroll::SCROLL_PADDING_TOP),
        ("scroll-padding-right:", Scroll::SCROLL_PADDING_RIGHT),
        ("scroll-padding-bottom:", Scroll::SCROLL_PADDING_BOTTOM),
        ("scroll-padding-left:", Scroll::SCROLL_PADDING_LEFT),
    ] {
        if prop_written(scm, field) {
            out.push_str(prop_name);
            let v = field.get(scw);
            write_u64(out, u64::from(v));
            if v > 0 {
                out.push_str("px");
            }
            out.push(';');
        }
    }
    let resolved_axes = if prop_written(scm, Scroll::AXES) {
        Scroll::AXES.get(scw)
    } else {
        resolve_patch_scroll_axes(store, node_id, patch_vis)
    };
    let scroll = Patched::<Scroll>::over(scw, scm, store, node_id);
    if scroll.written(Scroll::SCROLL_SNAP_AXIS).is_some()
        || scroll.written(Scroll::SCROLL_SNAP_STRICTNESS).is_some()
        || scroll.written(Scroll::PAGING).is_some()
    {
        write_scroll_snap_type_css(
            scroll.effective(Scroll::SCROLL_SNAP_AXIS),
            scroll.effective(Scroll::SCROLL_SNAP_STRICTNESS),
            scroll.effective(Scroll::PAGING).then_some(resolved_axes),
            out,
        );
    }
    for (property, field) in [
        ("overscroll-behavior-x:", Scroll::OVERSCROLL_BEHAVIOR_X),
        ("overscroll-behavior-y:", Scroll::OVERSCROLL_BEHAVIOR_Y),
    ] {
        if let Some(mode) = scroll.written(field) {
            write_decl(property, mode.keyword(), out);
        }
    }
    if scroll.written(Scroll::OVERFLOW_ANCHOR).is_some()
        || scroll.written(Scroll::MAINTAIN_VISIBLE_CONTENT_POSITION).is_some()
    {
        write_overflow_anchor_css(
            scroll.effective(Scroll::MAINTAIN_VISIBLE_CONTENT_POSITION),
            scroll.effective(Scroll::OVERFLOW_ANCHOR),
            out,
        );
    }
    let bars_written = prop_written(scm, Scroll::SCROLLBARS);
    if bars_written {
        if scroll.base(Scroll::SCROLLBARS) == Some(Scrollbars::Always)
            && Scroll::SCROLLBARS.get(scw) != Scrollbars::Always
        {
            write_scroll_overflow_css(resolved_axes, false, out);
        }
        match Scroll::SCROLLBARS.get(scw) {
            Scrollbars::Never => out.push_str("scrollbar-width:none;"),
            Scrollbars::Auto => out.push_str("scrollbar-width:auto;"),
            Scrollbars::Always => match resolved_axes {
                ScrollAxes::Vertical => out.push_str("overflow-y:scroll;scrollbar-width:auto;"),
                ScrollAxes::Horizontal => out.push_str("overflow-x:scroll;scrollbar-width:auto;"),
                ScrollAxes::Both => out.push_str("overflow:scroll;scrollbar-width:auto;"),
                ScrollAxes::None => out.push_str("scrollbar-width:auto;"),
            },
        }
    }
    let effective_mask = patch_mask_id.or_else(|| {
        nativeview_tables::usage::mask_image_used()
            .then(|| store.zip(node_id).and_then(|(s, id)| s.try_row::<Visual>(id)).map(|v| v.mask_image()))
            .flatten()
            .filter(|rid| !rid.is_none())
    });
    if !prop_written(scm, Scroll::FADING_EDGE_LENGTH) {
        // Conditional `md:scrollbar-none` / `md:scrollbar-auto` on a node with a base fading edge
        // must re-emit the fading-edge mask so scrollbar-exemption layers are added or cleared.
        if bars_written
            && resolved_axes != ScrollAxes::None
            && let Some(base_sc) = store.zip(node_id).and_then(|(s, id)| s.try_row::<Scroll>(id))
            && base_sc.fading_edge_length().is_finite()
            && base_sc.fading_edge_length() > 0.0
        {
            write_mask_or_fading_edge_css(
                store,
                effective_mask,
                resolved_axes,
                base_sc.fading_edge_length(),
                Scroll::SCROLLBARS.get(scw) != Scrollbars::Never,
                true,
                out,
            );
            return true;
        }
        return false;
    }
    let raw = Scroll::FADING_EDGE_LENGTH.get(scw);
    let len = if raw.is_finite() { raw.max(0.0) } else { 0.0 };
    if len > 0.0 {
        let effective_bars = if bars_written {
            Scroll::SCROLLBARS.get(scw)
        } else {
            store
                .zip(node_id)
                .and_then(|(s, id)| s.try_row::<Scroll>(id))
                .map_or(Scrollbars::Auto, |sc| sc.scrollbars())
        };
        write_mask_or_fading_edge_css(
            store,
            effective_mask,
            resolved_axes,
            len,
            effective_bars != Scrollbars::Never,
            true,
            out,
        );
    } else {
        out.push_str("--nv-fe:0px;");
        if let (Some(store), Some(rid)) = (store, effective_mask.filter(|r| !r.is_none())) {
            crate::css::values::write_mask_res_decls(store, rid, true, out);
        } else {
            out.push_str("mask-image:none;-webkit-mask-image:none;");
        }
    }
    true
}

/// Emits a patched `Visual::MASK_IMAGE`, composing it with any active base `Scroll` fading edge
/// unless `write_patch_scroll_css` already emitted both together.
pub(in crate::css) fn write_patch_mask_css(
    store: &NodeStore,
    node_id: Option<NodeId>,
    mask_id: ResourceId,
    scroll_wrote_mask: bool,
    out: &mut String,
) {
    if scroll_wrote_mask {
        return;
    }
    let base_fade = nativeview_tables::usage::scroll_used()
        .then(|| node_id.and_then(|id| store.try_row::<Scroll>(id)))
        .flatten()
        .filter(|sc| {
            sc.axes() != ScrollAxes::None
                && sc.fading_edge_length().is_finite()
                && sc.fading_edge_length() > 0.0
        });
    if let Some(sc) = base_fade {
        write_mask_or_fading_edge_css(
            Some(store),
            (!mask_id.is_none()).then_some(mask_id),
            sc.axes(),
            sc.fading_edge_length(),
            sc.scrollbars() != Scrollbars::Never,
            true,
            out,
        );
    } else {
        crate::css::values::write_mask_res_decls(store, mask_id, true, out);
    }
}
