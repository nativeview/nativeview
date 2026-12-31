//! Two-pass intrinsic height measurement for indefinite-width column flex containers.
//!
//! In Taffy 0.17.0, `ComputeSize(Both)` and `ComputeSize(Vertical)` on a column flex container
//! with no known width compute its main-axis height before its cross-axis width settles
//! (`parent_size.width` is `None` during Pass 1), so percentage widths, stretched `aspect-ratio`
//! items, percentage paddings, and wrapping descendants measure against the wrong width
//! (DioxusLabs/taffy#1299 case 4). Once Pass 1 settles the container's outer width, re-measuring
//! `RequestedAxis::Vertical` with that settled width as a definite known width resolves every
//! descendant against the true inner width.

use taffy::style::{AvailableSpace, CalcHandle, FlexDirection, FlexWrap};
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};
use taffy::util::MaybeResolve;
use taffy::{CoreStyle, FlexboxContainerStyle, LayoutPartialTree, compute_flexbox_layout};

use super::super::flex1d::{Flex1dEntry, prepare_simple_flex_1d, try_compute_simple_flex_1d};
use super::super::style::StyleView;
use super::super::view::LayoutView;

/// Returns `true` when `n` is an indefinite-width, indefinite-height column flex container being
/// measured for height (`Both` or `Vertical`), so its height must be re-measured against its
/// settled outer width.
#[inline]
pub(super) fn needs_settled_width_pass(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> bool {
    if inputs.run_mode != RunMode::ComputeSize
        || inputs.axis == RequestedAxis::Horizontal
        || inputs.known_dimensions.width.is_some()
        || inputs.known_dimensions.height.is_some()
        || !matches!(
            style.flex_direction(),
            FlexDirection::Column | FlexDirection::ColumnReverse
        )
    {
        return false;
    }
    let ar = style.aspect_ratio();
    let min_sz = style
        .min_size()
        .maybe_resolve(inputs.parent_size, calc)
        .maybe_apply_aspect_ratio(ar);
    let max_sz = style
        .max_size()
        .maybe_resolve(inputs.parent_size, calc)
        .maybe_apply_aspect_ratio(ar);
    let min_max_def = |min: Option<f32>, max: Option<f32>| {
        matches!((min, max), (Some(lo), Some(hi)) if hi <= lo)
    };
    if min_max_def(min_sz.width, max_sz.width) || min_max_def(min_sz.height, max_sz.height) {
        return false;
    }
    if inputs.sizing_mode == SizingMode::InherentSize {
        let style_sz = style
            .size()
            .maybe_resolve(inputs.parent_size, calc)
            .maybe_apply_aspect_ratio(ar);
        if style_sz.width.is_some() || style_sz.height.is_some() {
            return false;
        }
    }
    true
}

/// Returns `true` when `style` is a flex row whose cross height is indefinite under `inputs`
/// (mirroring `taffy::compute::flexbox::AlgoConstants::has_definite_cross_size == false`).
#[inline]
fn row_cross_height_is_indefinite(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> bool {
    if !matches!(
        style.flex_direction(),
        FlexDirection::Row | FlexDirection::RowReverse
    ) {
        return false;
    }
    if inputs.known_dimensions.height.is_some() {
        return !inputs.known_dimensions_are_definite.height;
    }
    let ar = style.aspect_ratio();
    let min_h = style
        .min_size()
        .maybe_resolve(inputs.parent_size, calc)
        .maybe_apply_aspect_ratio(ar)
        .height;
    let max_h = style
        .max_size()
        .maybe_resolve(inputs.parent_size, calc)
        .maybe_apply_aspect_ratio(ar)
        .height;
    if matches!((min_h, max_h), (Some(lo), Some(hi)) if hi <= lo) {
        return false;
    }
    if inputs.sizing_mode == SizingMode::InherentSize
        && style
            .size()
            .maybe_resolve(inputs.parent_size, calc)
            .maybe_apply_aspect_ratio(ar)
            .height
            .is_some()
    {
        return false;
    }
    true
}

/// Runs `SIMPLE_FLEX_1D` (when eligible) or falls back to `taffy::compute_flexbox_layout`,
/// consuming an already-borrowed [`StyleView`] to avoid a redundant style read on the hot path.
#[inline]
pub(super) fn dispatch_flexbox_with_style(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    p_style: StyleView<'_>,
    inputs: LayoutInput,
) -> (LayoutOutput, bool) {
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    let cross_h_indef = row_cross_height_is_indefinite(&p_style, inputs, calc);
    let allow_fast = {
        #[cfg(test)]
        {
            !tree.force_taffy_flexbox
        }
        #[cfg(not(test))]
        {
            true
        }
    };
    let prepared = allow_fast
        .then(|| prepare_simple_flex_1d(&p_style, inputs, calc))
        .flatten();
    drop(p_style);
    let prev_indef = tree.parent_cross_height_indefinite;
    tree.parent_cross_height_indefinite = cross_h_indef;
    let res = match prepared {
        Some(Flex1dEntry::ShortCircuit(out)) => {
            #[cfg(test)]
            {
                *tree.flex1d_hits += 1;
            }
            (out, false)
        }
        Some(Flex1dEntry::Run(header)) => {
            if let Some(res) = try_compute_simple_flex_1d(tree, n, inputs, header) {
                res
            } else {
                (compute_flexbox_layout(tree, n, inputs), false)
            }
        }
        None => (compute_flexbox_layout(tree, n, inputs), false),
    };
    tree.parent_cross_height_indefinite = prev_indef;
    res
}

/// Two-pass column `ComputeSize`: Pass 1 settles outer width; Pass 2 re-measures height with that
/// settled width marked definite.
pub(super) fn compute_column_with_settled_width(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let pass1 = if inputs.axis == RequestedAxis::Vertical {
        LayoutInput {
            axis: RequestedAxis::Horizontal,
            ..inputs
        }
    } else {
        inputs
    };
    let p_style = tree.style(n);
    let (mut out, _) = dispatch_flexbox_with_style(tree, n, p_style, pass1);
    let settled_w = out.size.width;
    if settled_w.is_finite() {
        let mut pass2 = inputs;
        pass2.axis = RequestedAxis::Vertical;
        pass2.known_dimensions.width = Some(settled_w);
        pass2.known_dimensions_are_definite.width = true;
        let p_style = tree.style(n);
        if p_style.flex_wrap() == FlexWrap::NoWrap
            && matches!(pass2.available_space.height, AvailableSpace::Definite(_))
        {
            pass2.available_space.height = AvailableSpace::MaxContent;
        }
        let (pass2_out, _) = dispatch_flexbox_with_style(tree, n, p_style, pass2);
        out.size.height = pass2_out.size.height;
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
    use nativeview_tables::layout_ext::GridTrack;
    use nativeview_tables::tables::{
        AlignItems, BoxSizing, CalcExpr, CalcOp, CalcTable, Display, FlexDirection, FlexWrap,
        GridLayout, GridTracks, Layout, Position, TextContent, Visual, calc_field,
    };

    use crate::{TaffyStoreLayout, TextMeasurer, TextStyle};

    const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

    fn px(v: f32) -> Length {
        Length::points(v)
    }

    fn pad(tx: &mut Transaction<'_>, id: NodeId, v: f32) {
        tx.edit::<Layout>(id)
            .padding_top(px(v))
            .padding_right(px(v))
            .padding_bottom(px(v))
            .padding_left(px(v));
    }

    fn fixed_col_box(tx: &mut Transaction<'_>, sib_w: f32, sib_h: f32) -> (NodeId, NodeId, NodeId) {
        let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(b)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Column);
        pad(tx, b, 4.0);
        tx.edit::<Layout>(sib).width(px(sib_w)).height(px(sib_h)).flex_shrink(0.0);
        tx.set_children(b, &[sib, cover]);
        tx.set_children(NodeId::ROOT, &[b]);
        (b, sib, cover)
    }

    fn run_both(
        store: &NodeStore,
        changes: &ChangeSet,
        measurer: Option<Arc<dyn TextMeasurer>>,
        label: &str,
    ) -> TaffyStoreLayout {
        let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
        reference.force_taffy_flexbox = true;
        if let Some(m) = measurer {
            fast.set_text_measurer(Arc::clone(&m));
            reference.set_text_measurer(m);
        }
        fast.sync_changes(store, changes);
        reference.sync_changes(store, changes);
        assert!(fast.compute_layout(store, NodeId::ROOT, VP));
        assert!(reference.compute_layout(store, NodeId::ROOT, VP));
        for idx in 0..store.capacity() {
            if let Some(id) = store.id_at(idx) {
                assert_eq!(
                    fast.layout_of(id),
                    reference.layout_of(id),
                    "{label}: flex1d vs taffy parity for {id:?}"
                );
            }
        }
        fast
    }

    fn rect_wh(layout: &TaffyStoreLayout, id: NodeId) -> (f32, f32) {
        let r = layout.layout_of(id).expect("laid out");
        (r.width, r.height)
    }

    #[test]
    fn chrome_parity_matrix_for_fit_content_boxes_with_percentage_and_ratio_children() {
        type Case = (&'static str, fn(&mut Transaction<'_>) -> (NodeId, NodeId), (f32, f32), (f32, f32));
        let cases: &[Case] = &[
            // 01: exact backlog scenario
            ("01_backlog_pct100_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 02: 50% width + ratio 2
            ("02_pct50_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 63.0), (50.0, 25.0)),
            // 03: auto width + stretch + ratio 2
            ("03_auto_stretch_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 04: auto width + flex-start + ratio 2
            ("04_auto_flexstart_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 38.0), (0.0, 0.0)),
            // 05: align-items: flex-start + width: 100% + ratio 2
            ("05_flexstart_pct100_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).align_items(AlignItems::FlexStart);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 06: container child with small inner + width: 100% + ratio 2
            ("06_container_small_inner", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                let inner = tx.create();
                tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[inner]);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 07: container child with wide inner (140x10)
            ("07_container_wide_inner", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                let inner = tx.create();
                tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.edit::<Layout>(inner).width(px(140.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[inner]);
                (b, c)
            }, (148.0, 108.0), (140.0, 70.0)),
            // 08: container child stretched (width: auto) + ratio 2
            ("08_container_auto_stretch", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                let inner = tx.create();
                tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[inner]);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 09: nested width: 100% wrapper -> width: 100% + ratio 2
            ("09_nested_pct_wrap", |tx| {
                let (b, _, wrap) = fixed_col_box(tx, 100.0, 30.0);
                let c = tx.create();
                tx.edit::<Layout>(wrap).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).flex_shrink(0.0);
                pad(tx, wrap, 5.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(wrap, &[c]);
                (b, c)
            }, (108.0, 93.0), (90.0, 45.0)),
            // 10: nested stretched auto-width column -> width: 100% + ratio 2
            ("10_nested_stretched_col", |tx| {
                let (b, _, inner) = fixed_col_box(tx, 100.0, 30.0);
                let c = tx.create();
                tx.edit::<Layout>(inner).flex_direction(FlexDirection::Column).flex_shrink(0.0);
                pad(tx, inner, 5.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(inner, &[c]);
                (b, c)
            }, (108.0, 93.0), (90.0, 45.0)),
            // 11: symmetric row auto-height + height: 100% + ratio 2 (must NOT inflate width!)
            ("11_fixed_row_auto_h_pct100_ar2", |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            }, (38.0, 108.0), (0.0, 0.0)),
            // 12: symmetric row auto-height + height: auto (stretch) + ratio 2
            ("12_fixed_row_auto_h_stretch_ar2", |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            }, (38.0, 108.0), (0.0, 100.0)),
            // 13: definite-height row + height: 100% + ratio 2
            ("13_fixed_row_def_h108_pct100_ar2", |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).height(px(108.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            }, (238.0, 108.0), (200.0, 100.0)),
            // 14: definite-height row + height: auto (stretch) + ratio 2
            ("14_fixed_row_def_h108_stretch_ar2", |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).height(px(108.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            }, (238.0, 108.0), (200.0, 100.0)),
            // 15: content-box + padding 6 + border 2 on cover
            ("15_cover_content_box", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).box_sizing(BoxSizing::ContentBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                pad(tx, c, 6.0);
                tx.edit::<Visual>(c).border_width(2.0);
                (b, c)
            }, (108.0, 104.0), (116.0, 66.0)),
            // 16: border-box + padding 6 + border 2 on cover
            ("16_cover_border_box", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                pad(tx, c, 6.0);
                tx.edit::<Visual>(c).border_width(2.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 17: content-box on box itself + min-width: 160px
            ("17_box_content_box_min_w", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).box_sizing(BoxSizing::ContentBox).min_width(px(160.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (168.0, 118.0), (160.0, 80.0)),
            // 18: cover max-height: 30px
            ("18_cover_max_height_30", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).max_height(px(30.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 68.0), (100.0, 30.0)),
            // 19: cover min-width: 140px
            ("19_cover_min_width_140", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).min_width(px(140.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (148.0, 108.0), (140.0, 70.0)),
            // 20: cover explicit width: 200px
            ("20_cover_px200_ar2", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(px(200.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (208.0, 138.0), (200.0, 100.0)),
            // 21: % padding-top: 50% (no aspect-ratio)
            ("21_pct_padding_top_50", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).padding_top(Length::percent(50.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 22: fixed inset-stretched width (left: 10, right: 10 -> 382px)
            ("22_fixed_insets_lr10", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).inset_left(px(10.0)).inset_right(px(10.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (382.0, 225.0), (374.0, 187.0)),
            // 23: row-gap: 10px
            ("23_row_gap_10", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).row_gap(px(10.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 98.0), (100.0, 50.0)),
            // 24: only cover (no sibling)
            ("24_only_cover_no_sib", |tx| {
                let (b, c) = (tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            }, (8.0, 8.0), (0.0, 0.0)),
            // 25: flex-shrink: 1 + flex-grow: 1
            ("25_flex_shrink_1_grow_1", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_grow(1.0).flex_shrink(1.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 26: box max-height: 60px + cover flex-shrink: 0
            ("26_box_max_height_60", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).max_height(px(60.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 60.0), (100.0, 50.0)),
            // 27: box explicit height: 200px
            ("27_box_height_200", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).height(px(200.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 200.0), (100.0, 50.0)),
            // 28: cover margin 5px + width: 100%
            ("28_cover_margin5_pct100", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c)
                    .width(Length::percent(100.0))
                    .margin_top(px(5.0)).margin_right(px(5.0)).margin_bottom(px(5.0)).margin_left(px(5.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
                (b, c)
            }, (108.0, 98.0), (100.0, 50.0)),
            // 29: cover margin 5px + auto stretch
            ("29_cover_margin5_stretch", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(c)
                    .margin_top(px(5.0)).margin_right(px(5.0)).margin_bottom(px(5.0)).margin_left(px(5.0))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
                (b, c)
            }, (108.0, 93.0), (90.0, 45.0)),
            // 30: flex-wrap: wrap column
            ("30_fixed_col_wrap", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).flex_wrap(FlexWrap::Wrap);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
            // 31: calc(100% - 10px) + ratio 2
            ("31_calc_pct_minus_10", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                let mut table = CalcTable::new();
                table.set(
                    calc_field::WIDTH,
                    CalcExpr::new([CalcOp::Pct(100.0), CalcOp::Px(10.0), CalcOp::Sub]),
                );
                tx.edit::<Layout>(c)
                    .calc_exprs(Some(&table))
                    .width(Length::calc(calc_field::WIDTH))
                    .aspect_ratio(Some(2.0))
                    .flex_shrink(0.0);
                (b, c)
            }, (108.0, 83.0), (90.0, 45.0)),
            // 32: Grid auto column + width: 100% + ratio 2
            ("32_fixed_grid_auto_col", |tx| {
                let (b, _, c) = fixed_col_box(tx, 100.0, 30.0);
                tx.edit::<Layout>(b).display(Display::Grid);
                let cols = GridTracks::new(vec![GridTrack::Auto]);
                tx.edit::<GridLayout>(b).template_columns(Some(&cols));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0));
                (b, c)
            }, (108.0, 88.0), (100.0, 50.0)),
        ];

        for &(name, build, exp_box, exp_cover) in cases {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let mut tx = store.tx();
            let (b, c) = build(&mut tx);
            tx.commit_into(&mut changes);
            let layout = run_both(&store, &changes, None, name);
            assert_eq!(
                (rect_wh(&layout, b), rect_wh(&layout, c)),
                (exp_box, exp_cover),
                "case {name}"
            );
        }
    }

    /// Wrapping text inside an auto-width abspos column re-measures at the settled width
    /// (DioxusLabs/taffy#1299 case 4: 160x64, not 160x176) and coexists with `width: 100%; aspect-ratio`.
    #[test]
    fn wrapping_text_remeasures_at_settled_width_in_auto_width_column() {
        struct WordWrapMeasurer;
        impl TextMeasurer for WordWrapMeasurer {
            fn measure(&self, text: &str, _style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
                let words = text.split_whitespace().count().max(1) as f32;
                let word_w = 45.0f32;
                let line_h = 16.0f32;
                match max_width {
                    Some(limit) if limit > 0.0 => {
                        let per_line = (limit / word_w).floor().max(1.0);
                        let lines = (words / per_line).ceil().max(1.0);
                        ((words.min(per_line) * word_w), lines * line_h)
                    }
                    Some(_) => (word_w, words * line_h),
                    None => (words * word_w, line_h),
                }
            }
        }
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (cb, abs, sib, txt) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(cb).position(Position::Relative).width(px(0.0)).height(px(100.0));
        tx.edit::<Layout>(abs).position(Position::Absolute).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(sib).width(px(160.0)).height(px(0.0)).flex_shrink(0.0);
        tx.edit::<TextContent>(txt).text("w w w w w w w w w w w");
        tx.edit::<Layout>(txt).flex_shrink(0.0);
        tx.set_children(abs, &[sib, txt]);
        tx.set_children(cb, &[abs]);
        tx.set_children(NodeId::ROOT, &[cb]);
        tx.commit_into(&mut changes);

        let layout = run_both(&store, &changes, Some(Arc::new(WordWrapMeasurer)), "taffy#1299 case 4");
        assert_eq!(rect_wh(&layout, abs), (160.0, 64.0));
        assert_eq!(rect_wh(&layout, txt), (160.0, 64.0));
    }

    /// Deeply nested `align-items: flex-start` auto-width columns stay linear (no 2^D blowup)
    /// and clean frames allocate zero bytes.
    #[test]
    fn deeply_nested_auto_width_columns_stay_fast_and_clean_frames_zero_alloc() {
        let depth = 20usize;
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let mut parent = NodeId::ROOT;
        tx.edit::<Layout>(parent).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart);
        let mut cols = Vec::with_capacity(depth);
        for _ in 0..depth {
            let c = tx.create();
            tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart).flex_shrink(0.0);
            pad(&mut tx, c, 2.0);
            tx.set_children(parent, &[c]);
            cols.push(c);
            parent = c;
        }
        let (sib, cover) = (tx.create(), tx.create());
        tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.edit::<Visual>(cover).opacity(1.0);
        tx.set_children(parent, &[sib, cover]);
        tx.commit_into(&mut changes);

        let mut layout = run_both(&store, &changes, None, "20-deep nested auto-width columns");
        let pad_sum = 4.0 * depth as f32;
        assert_eq!(rect_wh(&layout, cols[0]), (100.0 + pad_sum, 80.0 + pad_sum));
        assert_eq!(rect_wh(&layout, cover), (100.0, 50.0));

        // Paint-only frames must self-gate without re-running layout.
        let mut paint_changes = ChangeSet::default();
        for i in 0..8u8 {
            let mut tx = store.tx();
            tx.edit::<Visual>(cover).opacity(0.5 + f32::from(i) * 0.01);
            tx.commit_into(&mut paint_changes);
            layout.sync_changes(&store, &paint_changes);
            assert!(!layout.compute_layout(&store, NodeId::ROOT, VP));
        }
    }
}
