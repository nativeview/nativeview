//! Limits and content-size ratio transfer of a box with an aspect ratio.

use nativeview_tables::tables::Layout as NvLayout;
use taffy::geometry::Size;
use taffy::style::{AvailableSpace, BoxSizing, CalcHandle, Dimension, LengthPercentageAuto};
use taffy::tree::LayoutInput;
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use taffy::{CoreStyle, LayoutPartialTree};

use super::super::responsive::sync::NodeStyleFlags;
use super::super::view::{LayoutView, ix};

/// What the percentages of a box's own size and padding resolve against. `NONE` on an axis whose
/// parent size is only speculative.
#[inline]
pub(in crate::taffy_store) fn container_basis(inputs: LayoutInput, parent_indefinite: Size<bool>) -> Size<Option<f32>> {
    Size {
        width: inputs.parent_size.width.filter(|_| !parent_indefinite.width),
        height: inputs.parent_size.height.filter(|_| !parent_indefinite.height),
    }
}

/// The content-box part of `known`, which Taffy hands over as border-box sizes. On a known axis
/// `available` is that size without padding and border (`compute_leaf_layout`).
pub(in crate::taffy_store) fn known_content_size(known: Size<Option<f32>>, available: Size<AvailableSpace>) -> Size<Option<f32>> {
    let axis = |known: Option<f32>, available: AvailableSpace| match (known, available) {
        (Some(_), AvailableSpace::Definite(content)) => Some(content.max(0.0)),
        _ => known,
    };
    Size {
        width: axis(known.width, available.width),
        height: axis(known.height, available.height),
    }
}

/// The smallest size of a box with an aspect ratio, as Taffy needs it (the exact dual of
/// [`max_size`] for DioxusLabs/taffy#1418): when one axis has an explicit size (`px` or `%`)
/// and the other axis has `min_*`, Taffy transfers `min_*` onto the explicit-size axis unless
/// it carries a `0` floor. Only applied on an axis when `can_zero_*` confirms CSS Flexbox §4.5
/// automatic minimum size cannot be non-zero on that axis (`P1-1`).
pub(super) fn min_size(
    size: Size<Dimension>,
    min: Size<LengthPercentageAuto>,
    can_zero_w: bool,
    can_zero_h: bool,
) -> Size<LengthPercentageAuto> {
    match (min.width.is_auto(), min.height.is_auto()) {
        (true, false) if can_zero_w => Size { width: near_zero(size.width), ..min },
        (false, true) if can_zero_h => Size { height: near_zero(size.height), ..min },
        _ => min,
    }
}

fn near_zero(size: Dimension) -> LengthPercentageAuto {
    if size.is_auto() || size.is_sizing_keyword() {
        LengthPercentageAuto::auto()
    } else if size.into_option().is_some() {
        LengthPercentageAuto::length(0.0)
    } else {
        LengthPercentageAuto::percent(0.0)
    }
}

/// Clamps a single explicit axis of `size` against `(min, max)` and the `border-box`
/// padding+border floor BEFORE Taffy transfers it through `aspect-ratio` (CSS Sizing 4 §5.1).
/// Resolves `%` and `calc(...)` whenever `parent_basis` is definite, and falls back to same-unit
/// `px`/`%` static clamping otherwise; leaves `size` untouched when bounds do not alter it.
#[allow(clippy::too_many_arguments)]
pub(super) fn clamped_size(
    size: Size<Dimension>,
    min: Size<LengthPercentageAuto>,
    max: Size<LengthPercentageAuto>,
    pb_resolved: Size<Option<f32>>,
    parent_basis: Size<Option<f32>>,
    is_border_box: bool,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> Size<Dimension> {
    let lpa_pct = |x: LengthPercentageAuto| {
        (x.into_raw().tag() == taffy::CompactLength::PERCENT_TAG).then(|| x.into_raw().value())
    };
    let clamp_axis = |dim: Dimension,
                      lo: LengthPercentageAuto,
                      hi: LengthPercentageAuto,
                      pb: Option<f32>,
                      basis: Option<f32>| {
        if let Some(v) = dim.maybe_resolve(basis, calc).filter(|x| x.is_finite()) {
            let lo_v = if lo.is_auto() { None } else { lo.maybe_resolve(basis, calc).filter(|x| x.is_finite()) };
            let hi_v = if hi.is_auto() { None } else { hi.maybe_resolve(basis, calc).filter(|x| x.is_finite()) };
            if (!lo.is_auto() && lo_v.is_none()) || (!hi.is_auto() && hi_v.is_none()) {
                return dim;
            }
            let mut c = v.maybe_clamp(lo_v, hi_v).max(0.0);
            if is_border_box {
                let Some(floor) = pb else { return dim };
                c = c.max(floor);
            }
            if (c - v).abs() > 1e-5 {
                return Dimension::length(c);
            }
            return dim;
        }
        if dim.into_raw().tag() == taffy::CompactLength::PERCENT_TAG {
            let lo_p = if lo.is_auto() { None } else { lpa_pct(lo) };
            let hi_p = if hi.is_auto() { None } else { lpa_pct(hi) };
            if (!lo.is_auto() && lo_p.is_none()) || (!hi.is_auto() && hi_p.is_none()) {
                return dim;
            }
            let orig = dim.into_raw().value();
            let c = orig.maybe_clamp(lo_p, hi_p).max(0.0);
            if (c - orig).abs() > 1e-6 {
                return Dimension::percent(c);
            }
        }
        dim
    };
    match (size.width.is_auto(), size.height.is_auto()) {
        (false, true) => Size {
            width: clamp_axis(size.width, min.width, max.width, pb_resolved.width, parent_basis.width),
            height: size.height,
        },
        (true, false) => Size {
            width: size.width,
            height: clamp_axis(size.height, min.height, max.height, pb_resolved.height, parent_basis.height),
        },
        _ => size,
    }
}

/// The largest size of a box with an aspect ratio, as Taffy needs it.
///
/// A limit of one axis holds for the other one as well if that one has no size of its own (CSS Sizing 4, "automatic sizes").
/// Taffy also applies it where a size is set (DioxusLabs/taffy#1418): a box with `width: 100%` gets narrower as soon as its
/// `max-height` is reached. It leaves an axis alone that has a limit already, so this gives it one that no box reaches.
pub(super) fn max_size(
    size: Size<Dimension>,
    mut max: Size<LengthPercentageAuto>,
    pb_resolved: Size<Option<f32>>,
    parent_basis: Size<Option<f32>>,
    is_border_box: bool,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> Size<LengthPercentageAuto> {
    if is_border_box {
        let floor_axis = |m: LengthPercentageAuto, pb: Option<f32>, basis: Option<f32>| {
            if !m.is_auto()
                && let (Some(v), Some(floor)) = (m.maybe_resolve(basis, calc).filter(|x| x.is_finite()), pb)
                && v < floor
            {
                return LengthPercentageAuto::length(floor);
            }
            m
        };
        max.width = floor_axis(max.width, pb_resolved.width, parent_basis.width);
        max.height = floor_axis(max.height, pb_resolved.height, parent_basis.height);
    }
    match (max.width.is_auto(), max.height.is_auto()) {
        (true, false) => Size { width: far_from(size.width), ..max },
        (false, true) => Size { height: far_from(size.height), ..max },
        _ => max,
    }
}

/// A limit that no box of this size reaches, or none for a size that follows from the other axis.
fn far_from(size: Dimension) -> LengthPercentageAuto {
    if size.is_auto() || size.is_sizing_keyword() {
        LengthPercentageAuto::auto()
    } else if size.into_option().is_some() {
        LengthPercentageAuto::length(f32::MAX)
    } else {
        // A share of something that has no size yet is no size either. Then this is no limit, and the other one holds.
        LengthPercentageAuto::percent(1.0e6)
    }
}

/// Whether `dim` / `min` / `max` independently fix an axis to a definite pixel length without
/// consulting the parent size (used to distinguish real explicit sizes from Taffy's speculative
/// cross-axis stretch in `compute/flexbox.rs::determine_flex_base_size`).
#[inline]
fn definite_from_style(dim: Dimension, min: LengthPercentageAuto, max: LengthPercentageAuto) -> bool {
    dim.into_option().is_some()
        || matches!(
            (min.maybe_resolve(None, |_, _| 0.0), max.maybe_resolve(None, |_, _| 0.0)),
            (Some(lo), Some(hi)) if hi <= lo
        )
}

/// Strips speculative cross-axis `known_dimensions` populated by Taffy's
/// `determine_flex_base_size` when the enclosing flex container's own cross axis is indefinite
/// (`view.parent_cross_indefinite`), leaving genuine definite style sizes untouched.
///
/// Shared by [`content_size`] and [`LayoutView::measure_leaf_hook`] so replaced elements
/// (`Image`, `Svg`, `Video`) and ratio-sized empty leaves obey the exact same definiteness rules.
#[inline]
pub(in crate::taffy_store) fn sanitize_known_dimensions(
    view: &LayoutView<'_>,
    n: taffy::NodeId,
    known: Size<Option<f32>>,
    _parent_size: Size<Option<f32>>,
) -> Size<Option<f32>> {
    let strip_w = known.width.is_some() && view.parent_cross_indefinite.width;
    let strip_h = known.height.is_some() && view.parent_cross_indefinite.height;
    if !strip_w && !strip_h {
        return known;
    }
    let style = view.style(n);
    let (sz, min_sz, max_sz) = (style.size(), style.min_size(), style.max_size());
    Size {
        width: if strip_w && !definite_from_style(sz.width, min_sz.width, max_sz.width) {
            None
        } else {
            known.width
        },
        height: if strip_h && !definite_from_style(sz.height, min_sz.height, max_sz.height) {
            None
        } else {
            known.height
        },
    }
}

/// Taffy 0.17 drops `aspect_ratio` when sizing a leaf under `SizingMode::ContentSize` (flex
/// item hypothetical cross size from `flex-basis` / `flex-grow`, DioxusLabs/taffy#804), so an
/// empty leaf collapses to 0. Transfer the single known (or definite `min_size`) axis through the
/// ratio, clamp the transferred axis against resolved `(min_size, max_size)`, and report the
/// content box Taffy adds padding + border back onto.
///
/// `known` is a border-box size. Like Taffy's own `InherentSize` path (`compute/leaf.rs`:
/// ratio applied to the style size, then the `box-sizing` adjustment added), the ratio relates
/// the `box-sizing` box: border-box transfers first and subtracts padding + border after;
/// content-box subtracts first and transfers the content size.
///
/// Guards against Taffy's speculative cross-axis stretch (`view.parent_cross_indefinite`) so an
/// indefinite flex container never expands to the viewport, while still honoring definite
/// `min_size` transfers (CSS Sizing 4 §5.1).
pub(in crate::taffy_store) fn content_size(
    view: &LayoutView<'_>,
    n: taffy::NodeId,
    known: Size<Option<f32>>,
    parent_size: Size<Option<f32>>,
) -> Option<Size<f32>> {
    if known.width.is_some() && known.height.is_some() {
        return None;
    }
    let i = ix(n);
    let is_responsive = view.responsive_node_count > 0
        && view
            .style_flags
            .get(i)
            .is_some_and(|f| f.contains(NodeStyleFlags::LAYOUT_RULES));
    if !is_responsive {
        let id = view.id_of(n);
        let has_ratio = view
            .store
            .try_row::<NvLayout>(id)
            .and_then(|l| l.aspect_ratio())
            .is_some_and(|r| r.is_finite() && r > 0.0);
        if !has_ratio {
            return None;
        }
    }
    let style = view.style(n);
    let ratio = style.aspect_ratio()?;
    let (sz, min_sz, max_sz) = (style.size(), style.min_size(), style.max_size());
    let calc = |val, basis| view.resolve_calc_value(val, basis);
    let eff_parent_w = if view.parent_cross_indefinite.width { None } else { parent_size.width };
    let eff_parent_h = if view.parent_cross_indefinite.height { None } else { parent_size.height };
    let min_w = min_sz.width.maybe_resolve(eff_parent_w, calc);
    let max_w = max_sz.width.maybe_resolve(eff_parent_w, calc);
    let min_h = min_sz.height.maybe_resolve(eff_parent_h, calc);
    let max_h = max_sz.height.maybe_resolve(eff_parent_h, calc);
    let known_w = if known.width.is_some()
        && view.parent_cross_indefinite.width
        && !definite_from_style(sz.width, min_sz.width, max_sz.width)
    {
        None
    } else {
        known.width
    };
    let known_h = if known.height.is_some()
        && view.parent_cross_indefinite.height
        && !definite_from_style(sz.height, min_sz.height, max_sz.height)
    {
        None
    } else {
        known.height
    };
    let finite = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
    let pb = (style.padding().resolve_or_zero(parent_size.width, calc)
        + style.border().resolve_or_zero(parent_size.width, calc))
    .sum_axes();
    let (width, height) = match (known_w, known_h) {
        // Exactly one axis is known: transfer it through `ratio` and clamp the transferred axis
        // against `(min, max)` without letting a `min_*` on the other axis suppress the transfer.
        (Some(w), None) => match style.box_sizing() {
            BoxSizing::BorderBox => {
                let w = finite(w);
                let h = (w / ratio).maybe_clamp(min_h, max_h);
                (w - pb.width, h - pb.height)
            }
            BoxSizing::ContentBox => {
                let cw = (finite(w) - pb.width).max(0.0);
                let ch = (cw / ratio).maybe_clamp(min_h, max_h);
                (cw, ch)
            }
        },
        (None, Some(h)) => match style.box_sizing() {
            BoxSizing::BorderBox => {
                let h = finite(h);
                let w = (h * ratio).maybe_clamp(min_w, max_w);
                (w - pb.width, h - pb.height)
            }
            BoxSizing::ContentBox => {
                let ch = (finite(h) - pb.height).max(0.0);
                let cw = (ch * ratio).maybe_clamp(min_w, max_w);
                (cw, ch)
            }
        },
        // Neither axis is known (or speculative stretch was stripped): transfer definite `min_*`
        // (including dual `min_width` + `min_height` and border-box `pb` floor, CSS Sizing 4 §5.1).
        (None, None) => match (min_w, min_h) {
            (Some(mw), None) => match style.box_sizing() {
                BoxSizing::BorderBox => {
                    let mw = finite(mw).max(pb.width);
                    let h = (mw / ratio).maybe_clamp(None, max_h).max(pb.height);
                    (mw - pb.width, h - pb.height)
                }
                BoxSizing::ContentBox => {
                    let cw = finite(mw);
                    (cw, (cw / ratio).maybe_clamp(None, max_h))
                }
            },
            (None, Some(mh)) => match style.box_sizing() {
                BoxSizing::BorderBox => {
                    let mh = finite(mh).max(pb.height);
                    let w = (mh * ratio).maybe_clamp(None, max_w).max(pb.width);
                    (w - pb.width, mh - pb.height)
                }
                BoxSizing::ContentBox => {
                    let ch = finite(mh);
                    ((ch * ratio).maybe_clamp(None, max_w), ch)
                }
            },
            (Some(mw), Some(mh)) => match style.box_sizing() {
                BoxSizing::BorderBox => {
                    let (mw, mh) = (finite(mw).max(pb.width), finite(mh).max(pb.height));
                    let w = mw.max((mh * ratio).maybe_clamp(None, max_w));
                    let h = mh.max((mw / ratio).maybe_clamp(None, max_h));
                    (w - pb.width, h - pb.height)
                }
                BoxSizing::ContentBox => {
                    let (mw, mh) = (finite(mw), finite(mh));
                    let cw = mw.max((mh * ratio).maybe_clamp(None, max_w));
                    let ch = mh.max((mw / ratio).maybe_clamp(None, max_h));
                    (cw, ch)
                }
            },
            (None, None) => return None,
        },
        (Some(_), Some(_)) => return None,
    };
    // An extreme ratio overflows the transfer (`w / 1e-38`): no usable size, not a 0 one.
    // Finite negatives (padding + border above the transferred size) clamp to an empty box.
    (width.is_finite() && height.is_finite()).then(|| Size {
        width: width.max(0.0),
        height: height.max(0.0),
    })
}

/// Transfers definite `min_width`/`min_height` through a replaced element's effective aspect ratio
/// when neither axis is known (CSS Sizing 4 §5.1, matching Chrome for replaced leaves under
/// `SizingMode::ContentSize`).
#[inline]
pub(in crate::taffy_store) fn apply_min_ratio_to_replaced(
    view: &LayoutView<'_>,
    n: taffy::NodeId,
    mut width: f32,
    mut height: f32,
    known: Size<Option<f32>>,
    parent_size: Size<Option<f32>>,
    explicit_ratio: Option<f32>,
) -> (f32, f32) {
    if known.width.is_some() || known.height.is_some() {
        return (width, height);
    }
    let Some(ratio) = explicit_ratio
        .filter(|r| r.is_finite() && *r > 0.0)
        .or_else(|| (width > 0.0 && height > 0.0).then_some(width / height))
    else {
        return (width, height);
    };
    let style = view.style(n);
    let calc = |val, basis| view.resolve_calc_value(val, basis);
    let eff_pw = if view.parent_cross_indefinite.width { None } else { parent_size.width };
    let eff_ph = if view.parent_cross_indefinite.height { None } else { parent_size.height };
    let border_box_explicit = explicit_ratio.is_some_and(|r| r.is_finite() && r > 0.0)
        && style.box_sizing() == BoxSizing::BorderBox;
    let pb = if style.box_sizing() == BoxSizing::BorderBox {
        (style.padding().resolve_or_zero(parent_size.width, calc)
            + style.border().resolve_or_zero(parent_size.width, calc))
        .sum_axes()
    } else {
        Size::ZERO
    };
    let min_w_raw = style.min_size().width.maybe_resolve(eff_pw, calc);
    let max_w_raw = style.max_size().width.maybe_resolve(eff_pw, calc);
    let min_h_raw = style.min_size().height.maybe_resolve(eff_ph, calc);
    let max_h_raw = style.max_size().height.maybe_resolve(eff_ph, calc);
    if border_box_explicit {
        // Explicit `aspect-ratio` under `box-sizing: border-box` relates border-box sizes
        // (CSS Sizing 4 §5.1): transfer border-box `min_*` through `ratio`, clamp against
        // border-box `max_*`, then subtract padding + border for the content-box floor.
        if let Some(mh) = min_h_raw.filter(|v| v.is_finite() && *v > 0.0) {
            height = height.max((mh - pb.height).max(0.0));
            let tw = (mh * ratio).maybe_clamp(None, max_w_raw);
            if tw.is_finite() {
                width = width.max((tw - pb.width).max(0.0));
            }
        }
        if let Some(mw) = min_w_raw.filter(|v| v.is_finite() && *v > 0.0) {
            width = width.max((mw - pb.width).max(0.0));
            let th = (mw / ratio).maybe_clamp(None, max_h_raw);
            if th.is_finite() {
                height = height.max((th - pb.height).max(0.0));
            }
        }
    } else {
        let to_content = |v: Option<f32>, inset: f32| v.map(|x| (x - inset).max(0.0));
        let min_w = to_content(min_w_raw, pb.width);
        let max_w = to_content(max_w_raw, pb.width);
        let min_h = to_content(min_h_raw, pb.height);
        let max_h = to_content(max_h_raw, pb.height);
        if let Some(mh) = min_h.filter(|v| v.is_finite() && *v > 0.0) {
            height = height.max(mh);
            let tw = (mh * ratio).maybe_clamp(None, max_w);
            if tw.is_finite() {
                width = width.max(tw);
            }
        }
        if let Some(mw) = min_w.filter(|v| v.is_finite() && *v > 0.0) {
            width = width.max(mw);
            let th = (mw / ratio).maybe_clamp(None, max_h);
            if th.is_finite() {
                height = height.max(th);
            }
        }
    }
    (width, height)
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
    use nativeview_tables::layout_ext::{GridSingleTrack, GridTrack};
    use nativeview_tables::tables::{
        AlignItems, Display, FlexDirection, GridLayout, GridTracks, Layout, TextContent,
    };

    use crate::TaffyStoreLayout;

    type Edit = fn(&mut Transaction<'_>, NodeId);

    /// How large a box of the ratio 2 is in one of 400 × 300.
    fn size(parent: Edit, child: Edit, text: &str) -> (f32, f32) {
        let (mut store, mut layout) = (NodeStore::new(), TaffyStoreLayout::new());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (around, node) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[around]);
        tx.set_children(around, &[node]);
        tx.edit::<Layout>(around).width(px(400.0)).height(px(300.0));
        tx.edit::<Layout>(node).aspect_ratio(Some(2.0));
        parent(&mut tx, around);
        child(&mut tx, node);
        if !text.is_empty() {
            tx.edit::<TextContent>(node).text(text);
        }
        tx.commit_into(&mut changes);
        layout.sync_changes(&store, &changes);
        let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
        assert!(layout.compute_layout(&store, NodeId::ROOT, viewport));
        let rect = layout.layout_of(node).expect("a place");
        (rect.width, rect.height)
    }

    fn px(length: f32) -> Length {
        Length::points(length)
    }

    #[test]
    fn a_limit_leaves_a_size_of_the_other_axis_alone() {
        let parents: [(&str, Edit); 4] = [
            ("column", |tx, id| { tx.edit::<Layout>(id).flex_direction(FlexDirection::Column); }),
            ("row", |tx, id| { tx.edit::<Layout>(id).align_items(AlignItems::FlexStart); }),
            ("grid", |tx, id| {
                tx.edit::<Layout>(id).display(Display::Grid);
                let column = GridTracks::new(vec![GridTrack::Fr(1.0)]);
                tx.edit::<GridLayout>(id).template_columns(Some(&column));
            }),
            ("block", |tx, id| { tx.edit::<Layout>(id).display(Display::Block); }),
        ];
        let boxes: [(Edit, (f32, f32)); 5] = [
            // The width is set, and the height ends at its limit.
            (|tx, id| { tx.edit::<Layout>(id).width(Length::percent(100.0)).max_height(px(120.0)); }, (400.0, 120.0)),
            (|tx, id| { tx.edit::<Layout>(id).width(px(320.0)).max_height(px(120.0)); }, (320.0, 120.0)),
            // The other way round.
            (|tx, id| { tx.edit::<Layout>(id).height(px(100.0)).max_width(px(150.0)); }, (150.0, 100.0)),
            // A limit that is not reached changes nothing.
            (|tx, id| { tx.edit::<Layout>(id).width(px(200.0)).max_height(px(120.0)); }, (200.0, 100.0)),
            // Limits of both axes hold.
            (
                |tx, id| { tx.edit::<Layout>(id).width(px(380.0)).max_width(px(300.0)).max_height(px(120.0)); },
                (300.0, 120.0),
            ),
        ];
        for (parent, edit) in parents {
            for (at, (child, expected)) in boxes.into_iter().enumerate() {
                for text in ["", "A few words"] {
                    assert_eq!(size(edit, child, text), expected, "box {at} in a {parent}, {text:?}");
                }
            }
        }
    }

    /// Without a width of its own, a box keeps its ratio.
    #[test]
    fn a_limit_holds_for_an_axis_without_a_size() {
        let row: Edit = |tx, id| { tx.edit::<Layout>(id).align_items(AlignItems::FlexStart); };
        let limited: Edit = |tx, id| { tx.edit::<Layout>(id).flex_basis(px(300.0)).max_height(px(100.0)); };
        assert_eq!(size(row, limited, ""), (200.0, 100.0));
    }

    /// A share of a width that follows from what is in the box is no width yet. The others in there decide on it.
    #[test]
    fn a_limit_leaves_a_share_of_an_open_width_alone() {
        let parent: Edit = |tx, id| {
            tx.edit::<Layout>(id).width(Length::AUTO).height(Length::AUTO).flex_direction(FlexDirection::Column);
            let (row, beside) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[row]);
            tx.set_children(row, &[id]);
            tx.edit::<Layout>(row).align_items(AlignItems::FlexStart);
            tx.edit::<Layout>(beside).width(px(200.0)).height(px(10.0));
            tx.append_child(id, beside);
        };
        let child: Edit = |tx, id| { tx.edit::<Layout>(id).width(Length::percent(100.0)).max_height(px(60.0)); };
        assert_eq!(size(parent, child, ""), (200.0, 60.0));
    }

    /// The limit that no box reaches does not make room for columns.
    #[test]
    fn a_grid_with_a_ratio_has_as_many_columns_as_fit() {
        let (mut store, mut layout) = (NodeStore::new(), TaffyStoreLayout::new());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (around, grid) = (tx.create(), tx.create());
        let cells: Vec<NodeId> = (0..5).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &[around]);
        tx.set_children(around, &[grid]);
        tx.set_children(grid, &cells);
        tx.edit::<Layout>(around).width(px(400.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(grid).display(Display::Grid).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).max_height(px(120.0));
        let columns = GridTracks::new(vec![GridTrack::repeat_auto_fill([GridSingleTrack::px(100.0)])]);
        tx.edit::<GridLayout>(grid).template_columns(Some(&columns));
        for cell in &cells {
            tx.edit::<Layout>(*cell).height(px(20.0));
        }
        tx.commit_into(&mut changes);
        layout.sync_changes(&store, &changes);
        let viewport = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
        assert!(layout.compute_layout(&store, NodeId::ROOT, viewport));
        let place = |node: NodeId| layout.layout_of(node).map(|rect| (rect.x, rect.width)).expect("a place");
        assert_eq!(place(grid).1, 400.0);
        assert_eq!([0, 1, 2, 3, 4].map(|at| place(cells[at])), [0.0, 100.0, 200.0, 300.0, 0.0].map(|x| (x, 100.0)));
    }
}
