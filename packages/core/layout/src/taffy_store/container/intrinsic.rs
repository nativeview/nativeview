//! Two-pass intrinsic height measurement for indefinite-width column flex containers and
//! speculative cross-axis indefiniteness propagation for Taffy 0.17.
//!
//! In Taffy 0.17.0, `ComputeSize(Both)` and `ComputeSize(Vertical)` on a column flex container
//! with no known width compute its main-axis height before its cross-axis width settles
//! (`parent_size.width` is `None` during Pass 1), so percentage widths, stretched `aspect-ratio`
//! items, percentage paddings, replaced leaves, and wrapping descendants measure against the
//! wrong width (DioxusLabs/taffy#1299 case 4). Gated by an O(1)-reset memoized
//! [`subtree_has_width_dependent_height`] predicate so fixed-size subtrees incur zero extra passes,
//! Pass 1 settles outer width and Pass 2 re-measures `RequestedAxis::Vertical` with that settled
//! width marked definite.

use nativeview_store::Length;
use nativeview_tables::tables::{
    ContainerType, Display as NvDisplay, FlexDirection as NvFlexDirection, FlexWrap as NvFlexWrap,
    Layout as NvLayout, Position as NvPosition,
};
use taffy::geometry::Size;
use taffy::style::{AvailableSpace, BoxSizing, CalcHandle, FlexDirection, FlexWrap, Overflow};
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use taffy::{CoreStyle, FlexboxContainerStyle, LayoutPartialTree, compute_flexbox_layout};

use super::column_clamp::clamped_column_definite_main_height;
use super::super::flex1d::{Flex1dEntry, prepare_simple_flex_1d, try_compute_simple_flex_1d};
use super::super::responsive::sync::NodeStyleFlags;
use super::super::style::StyleView;
use super::super::view::{LayoutView, ix, tid_from_nv};

/// O(1)-reset generation-tagged memo for [`subtree_has_width_dependent_height`].
/// Packs `(gen << 2) | state` (`1 = false`, `2 = true`) with zero per-frame allocations after
/// warm-up.
#[derive(Default)]
pub(in crate::taffy_store) struct WidthDepMemo {
    slots: Vec<u32>,
    epoch: u32,
}

impl WidthDepMemo {
    #[inline]
    pub(in crate::taffy_store) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 || self.epoch >= (1u32 << 30) {
            self.slots.fill(0);
            self.epoch = 1;
        }
    }

    #[inline]
    pub(in crate::taffy_store) fn reset(&mut self) {
        self.slots.clear();
        self.slots.shrink_to_fit();
        self.epoch = 0;
    }

    #[inline]
    fn get(&self, idx: usize) -> Option<bool> {
        if self.epoch == 0 {
            return None;
        }
        let raw = *self.slots.get(idx)?;
        if (raw >> 2) != self.epoch {
            return None;
        }
        match raw & 3 {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    #[inline]
    fn set(&mut self, idx: usize, val: bool, capacity: usize) {
        if self.epoch == 0 {
            self.epoch = 1;
        }
        if idx >= self.slots.len() {
            self.slots.resize(capacity.max(idx + 1), 0);
        }
        self.slots[idx] = (self.epoch << 2) | if val { 2 } else { 1 };
    }
}

#[inline]
fn len_depends_on_width(l: Length) -> bool {
    l.is_percent() || l.calc_slot().is_some() || l.is_intrinsic_keyword()
}

/// Returns `true` iff any in-flow descendant of `n` has a height that can depend on `n`'s settled
/// width (text/placeholders, `LeafMeasureHook`, `aspect_ratio`, `%`/`calc`/keyword widths or
/// padding/margin/gaps, wrapping flex rows, `Grid`/`Block`, size containers, or responsive rules).
///
/// Memoized O(1) amortized in `tree.flex_scratch.width_dep` so pure fixed-size trees never pay
/// for a second `ComputeSize` pass.
pub(super) fn subtree_has_width_dependent_height(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
) -> bool {
    let ni = ix(n);
    if let Some(cached) = tree.flex_scratch.width_dep.get(ni) {
        return cached;
    }
    let hook_mask = tree.measure_hooks.registered_mask();
    let resp_active = tree.responsive_node_count > 0;
    let count = tree.box_children(n).len();
    let mut dep = false;
    for i in 0..count {
        let cid = tree.box_children(n)[i];
        if !tree.store.is_live(cid) || (!tree.dry_run && tree.top_layer.is_hoisted(cid)) {
            continue;
        }
        let is_resp = resp_active
            && tree
                .style_flags
                .get(cid.index())
                .is_some_and(|f| f.contains(NodeStyleFlags::LAYOUT_RULES));
        if is_resp {
            dep = true;
            break;
        }
        let layout = tree.store.try_row::<NvLayout>(cid);
        if let Some(ref l) = layout
            && (l.display() == NvDisplay::None
                || matches!(l.position(), NvPosition::Absolute | NvPosition::Fixed))
        {
            continue;
        }
        let node_dep = tree.store.is_inline_context_root(cid)
            || (hook_mask != 0 && (tree.store.node_tables(cid).raw() & hook_mask) != 0)
            || layout.as_ref().is_some_and(|l| {
                !matches!(l.display(), NvDisplay::Flex | NvDisplay::InlineFlex | NvDisplay::Contents)
                    || l.aspect_ratio().is_some_and(|r| r.is_finite() && r > 0.0)
                    || l.container_type() != ContainerType::Normal
                    || (matches!(l.flex_direction(), NvFlexDirection::Row | NvFlexDirection::RowReverse)
                        && l.flex_wrap() != NvFlexWrap::NoWrap)
                    || len_depends_on_width(l.width())
                    || len_depends_on_width(l.min_width())
                    || len_depends_on_width(l.max_width())
                    || len_depends_on_width(l.flex_basis())
                    || len_depends_on_width(l.padding_top())
                    || len_depends_on_width(l.padding_right())
                    || len_depends_on_width(l.padding_bottom())
                    || len_depends_on_width(l.padding_left())
                    || len_depends_on_width(l.margin_top())
                    || len_depends_on_width(l.margin_right())
                    || len_depends_on_width(l.margin_bottom())
                    || len_depends_on_width(l.margin_left())
                    || len_depends_on_width(l.row_gap())
                    || len_depends_on_width(l.column_gap())
            });
        if node_dep || subtree_has_width_dependent_height(tree, tid_from_nv(cid)) {
            dep = true;
            break;
        }
    }
    let cap = tree.store.capacity();
    tree.flex_scratch.width_dep.set(ni, dep, cap);
    dep
}

#[inline]
fn own_axis_is_definite(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
    vertical: bool,
) -> bool {
    let ar = style.aspect_ratio();
    let pick = |s: Size<Option<f32>>| if vertical { s.height } else { s.width };
    let min_v = pick(style.min_size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar));
    let max_v = pick(style.max_size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar));
    if matches!((min_v, max_v), (Some(lo), Some(hi)) if hi <= lo) {
        return true;
    }
    inputs.sizing_mode == SizingMode::InherentSize
        && pick(style.size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar)).is_some()
}

/// Returns `true` when `n` is an indefinite-width, indefinite-height column flex container being
/// measured for height (`ComputeSize` `Both`/`Vertical`) or laid out directly as an auto-width
/// root (`PerformLayout`, e.g. `measure_root` / `RootSizing::Content`), so its height must be
/// resolved against its settled outer width once [`subtree_has_width_dependent_height`] confirms it.
#[inline]
pub(super) fn needs_settled_width_pass(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> bool {
    if (inputs.run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal)
        || inputs.known_dimensions.width.is_some()
        || inputs.known_dimensions.height.is_some()
        || !matches!(
            style.flex_direction(),
            FlexDirection::Column | FlexDirection::ColumnReverse
        )
    {
        return false;
    }
    !own_axis_is_definite(style, inputs, calc, false)
        && !own_axis_is_definite(style, inputs, calc, true)
}

#[inline]
fn flex_cross_is_indefinite(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> Size<bool> {
    let dir = style.flex_direction();
    let col_indef = matches!(dir, FlexDirection::Column | FlexDirection::ColumnReverse)
        && if inputs.known_dimensions.width.is_some() {
            !inputs.known_dimensions_are_definite.width
        } else {
            !own_axis_is_definite(style, inputs, calc, false)
        };
    let row_indef = matches!(dir, FlexDirection::Row | FlexDirection::RowReverse)
        && if inputs.known_dimensions.height.is_some() {
            !inputs.known_dimensions_are_definite.height
        } else {
            !own_axis_is_definite(style, inputs, calc, true)
        };
    Size {
        width: col_indef,
        height: row_indef,
    }
}

/// Runs `SIMPLE_FLEX_1D` (when eligible) or falls back to `taffy::compute_flexbox_layout`,
/// stripping speculative cross-axis `known_dimensions` inherited from an indefinite-cross parent,
/// propagating `parent_cross_indefinite`, and clamping ratio-transferred `ContentSize` containers.
#[inline]
pub(super) fn dispatch_flexbox_with_style(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    p_style: StyleView<'_>,
    mut inputs: LayoutInput,
) -> (LayoutOutput, bool) {
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    let prev_indef = tree.parent_cross_indefinite;
    if inputs.run_mode == RunMode::ComputeSize {
        if prev_indef.width
            && inputs.known_dimensions.width.is_some()
            && !own_axis_is_definite(&p_style, inputs, calc, false)
        {
            inputs.known_dimensions.width = None;
        }
        if prev_indef.height
            && inputs.known_dimensions.height.is_some()
            && !own_axis_is_definite(&p_style, inputs, calc, true)
        {
            inputs.known_dimensions.height = None;
        }
    }
    let cross_indef = flex_cross_is_indefinite(&p_style, inputs, calc);
    // Container children with `aspect_ratio` measured under `SizingMode::ContentSize` ignore
    // `min_size`/`max_size` inside `taffy::compute_flexbox_layout`; clamp the transferred axis
    // after layout so `max-height` / `min-height` clamps hold under `AvailableSpace::Definite`.
    let ratio_clamp = (inputs.run_mode == RunMode::ComputeSize
        && inputs.sizing_mode == SizingMode::ContentSize
        && p_style.aspect_ratio().is_some()
        && inputs.known_dimensions.width.is_some() != inputs.known_dimensions.height.is_some())
    .then(|| {
        let pb = if p_style.box_sizing() == BoxSizing::ContentBox {
            (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
                + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
            .sum_axes()
        } else {
            Size::ZERO
        };
        let min_sz = p_style.min_size().maybe_resolve(inputs.parent_size, calc);
        let max_sz = p_style.max_size().maybe_resolve(inputs.parent_size, calc);
        (
            inputs.known_dimensions.width.is_some(),
            min_sz.width.map(|v| v + pb.width),
            max_sz.width.map(|v| v + pb.width),
            min_sz.height.map(|v| v + pb.height),
            max_sz.height.map(|v| v + pb.height),
        )
    });
    let needs_col_max_h_clamp = (inputs.run_mode == RunMode::PerformLayout
        || inputs.axis != RequestedAxis::Horizontal)
        && matches!(p_style.flex_direction(), FlexDirection::Column | FlexDirection::ColumnReverse)
        && p_style.flex_wrap() == FlexWrap::NoWrap
        && inputs.known_dimensions.height.is_none()
        && matches!(inputs.available_space.height, AvailableSpace::Definite(_))
        && !own_axis_is_definite(&p_style, inputs, calc, true);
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
    tree.parent_cross_indefinite = cross_indef;
    let mut res = match prepared {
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
    if needs_col_max_h_clamp {
        let settled_w = if inputs.run_mode == RunMode::ComputeSize
            && inputs.axis == RequestedAxis::Vertical
        {
            f32::NAN
        } else {
            res.0.size.width
        };
        if let Some(clamped_h) = clamped_column_definite_main_height(tree, n, inputs, settled_w) {
            if inputs.run_mode == RunMode::PerformLayout
                && (clamped_h - res.0.size.height).abs() > 1e-4
            {
                let mut clamped_in = inputs;
                clamped_in.known_dimensions.height = Some(clamped_h);
                clamped_in.known_dimensions_are_definite.height = false;
                res = (compute_flexbox_layout(tree, n, clamped_in), false);
            } else {
                res.0.size.height = clamped_h;
            }
        }
    }
    tree.parent_cross_indefinite = prev_indef;
    if let Some((w_known, min_w, max_w, min_h, max_h)) = ratio_clamp {
        if w_known {
            res.0.size.height = res.0.size.height.maybe_clamp(min_h, max_h);
        } else {
            res.0.size.width = res.0.size.width.maybe_clamp(min_w, max_w);
        }
    }
    res
}

/// Two-pass column measurement/layout: Pass 1 settles outer width via `ComputeSize(Horizontal)`;
/// Pass 2 re-runs with `known_dimensions.width = Some(settled_w)` marked definite (clearing
/// `parent_cross_indefinite.width` around Pass 2 so an indefinite ancestor cannot strip the
/// settled width back to `None`). Works uniformly for both `ComputeSize` and auto-width
/// `PerformLayout` roots (`measure_root` / `RootSizing::Content`).
pub(super) fn compute_column_with_settled_width(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    inputs: LayoutInput,
) -> (LayoutOutput, bool) {
    let pass1 = LayoutInput {
        run_mode: RunMode::ComputeSize,
        axis: RequestedAxis::Horizontal,
        ..inputs
    };
    let p_style = tree.style(n);
    let (mut out, _) = dispatch_flexbox_with_style(tree, n, p_style, pass1);
    let settled_w = out.size.width;
    if settled_w.is_finite() {
        let mut pass2 = inputs;
        if pass2.run_mode == RunMode::ComputeSize {
            pass2.axis = RequestedAxis::Vertical;
        }
        pass2.known_dimensions.width = Some(settled_w);
        pass2.known_dimensions_are_definite.width = true;
        let prev_w_indef = tree.parent_cross_indefinite.width;
        tree.parent_cross_indefinite.width = false;
        let p_style = tree.style(n);
        let own_ar_spec = p_style.aspect_ratio().map(|ar| {
            let calc = |val, basis| tree.resolve_calc_value(val, basis);
            let pb = (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
                + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
            .sum_axes();
            let cb = p_style.box_sizing() == BoxSizing::ContentBox;
            let adj = if cb { pb.height } else { 0.0 };
            let min_h = p_style.min_size().height.maybe_resolve(inputs.parent_size.height, calc).map(|v| v + adj);
            let max_h = p_style.max_size().height.maybe_resolve(inputs.parent_size.height, calc).map(|v| v + adj);
            (ar, pb, cb, p_style.overflow().y == Overflow::Visible, min_h, max_h)
        });
        let (mut pass2_out, mut pass2_markers) = dispatch_flexbox_with_style(tree, n, p_style, pass2);
        // Taffy 0.17 ignores `style.aspect_ratio()` on a flex container under `SizingMode::ContentSize`
        // (OOF / intrinsic measurement) even when `known_dimensions.width` is settled; apply CSS Sizing
        // 4 §5.1 directly against `settled_w` (`P2-2`).
        if let Some((ar, pb, cb, ov_vis, min_h, max_h)) = own_ar_spec {
            let ratio_h = if cb {
                (settled_w - pb.width).max(0.0) / ar + pb.height
            } else {
                settled_w / ar
            };
            if ratio_h.is_finite() {
                let raw_h = if ov_vis && min_h.is_none() {
                    pass2_out.size.height.max(ratio_h)
                } else {
                    ratio_h
                };
                let target_h = raw_h.maybe_clamp(min_h, max_h).max(pb.height);
                if (target_h - pass2_out.size.height).abs() > 1e-4 {
                    if inputs.run_mode == RunMode::PerformLayout {
                        let mut ar_pass = pass2;
                        ar_pass.known_dimensions.height = Some(target_h);
                        ar_pass.known_dimensions_are_definite.height = true;
                        let p_style = tree.style(n);
                        (pass2_out, pass2_markers) =
                            dispatch_flexbox_with_style(tree, n, p_style, ar_pass);
                    } else {
                        pass2_out.size.height = target_h;
                    }
                }
            }
        }
        tree.parent_cross_indefinite.width = prev_w_indef;
        if inputs.run_mode == RunMode::PerformLayout {
            return (pass2_out, pass2_markers);
        }
        out.size.height = pass2_out.size.height;
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use nativeview_engine::Viewport;
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{AlignItems, FlexDirection, Layout, Position};

    use crate::TaffyStoreLayout;

    const VP: Viewport = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

    fn px(v: f32) -> Length {
        Length::points(v)
    }

    /// Regression for Pass-1 P0 #1: a 4,095-node pure-`flex1d` binary tree (`D=11`, auto-width
    /// columns with fixed leaves) scales strictly linearly (`hits(D=11) <= 2.1 * hits(D=10)`) and
    /// a `D=30` chain with distinct sibling widths stays `O(D)` and matches `force_taffy_flexbox`.
    #[test]
    fn pure_fixed_binary_tree_and_deep_chain_stay_linear_and_match_taffy() {
        fn build_binary(tx: &mut nativeview_store::Transaction<'_>, d: usize) -> NodeId {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .flex_direction(FlexDirection::Column)
                .align_items(AlignItems::FlexStart)
                .flex_shrink(0.0);
            if d == 0 {
                tx.edit::<Layout>(n).width(px(12.0)).height(px(8.0));
            } else {
                let (l, r) = (build_binary(tx, d - 1), build_binary(tx, d - 1));
                tx.set_children(n, &[l, r]);
            }
            n
        }
        let run_binary = |depth: usize| -> u64 {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let root_col = {
                let mut tx = store.tx();
                let r = build_binary(&mut tx, depth);
                tx.edit::<Layout>(r).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0));
                tx.set_children(NodeId::ROOT, &[r]);
                tx.commit_into(&mut changes);
                r
            };
            let mut fast = TaffyStoreLayout::new();
            fast.sync_changes(&store, &changes);
            assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
            let rect = fast.layout_of(root_col).expect("binary root");
            assert_eq!((rect.width, rect.height), (12.0, 8.0 * (1u32 << depth) as f32));
            fast.flex1d_hits
        };
        let hits_d10 = run_binary(10);
        let hits_d11 = run_binary(11);
        // Doubling N (2,047 -> 4,095 boxes) must at most double flex1d hits (exact O(N) scaling;
        // pre-fix overflowed Taffy's 9-slot cache and blew up super-polynomially).
        assert!(
            hits_d11 <= (hits_d10 * 21) / 10 && hits_d11 <= 22_000,
            "binary tree scaling non-linear: D=10 hits={hits_d10}, D=11 hits={hits_d11}"
        );

        // 2. D=30 chain with distinct sibling widths `50 + 15*(30-d)` (both pure fixed AND with
        //    a width-dependent `cover` at the bottom).
        for with_cover in [false, true] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            let (top, cover) = {
                let mut tx = store.tx();
                let top = tx.create();
                tx.edit::<Layout>(top)
                    .position(Position::Fixed)
                    .inset_left(px(0.0))
                    .inset_top(px(0.0))
                    .flex_direction(FlexDirection::Column);
                tx.set_children(NodeId::ROOT, &[top]);
                let mut cur = top;
                for d in 0..30usize {
                    let sib = tx.create();
                    tx.edit::<Layout>(sib)
                        .width(px(50.0 + 15.0 * (30 - d) as f32))
                        .height(px(10.0))
                        .flex_shrink(0.0);
                    let next = tx.create();
                    tx.edit::<Layout>(next).flex_direction(FlexDirection::Column).flex_shrink(0.0);
                    tx.set_children(cur, &[sib, next]);
                    cur = next;
                }
                let cover = if with_cover {
                    let c = tx.create();
                    tx.edit::<Layout>(c)
                        .width(Length::percent(100.0))
                        .aspect_ratio(Some(2.0))
                        .flex_shrink(0.0);
                    tx.set_children(cur, &[c]);
                    Some(c)
                } else {
                    None
                };
                tx.commit_into(&mut changes);
                (top, cover)
            };
            let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
            reference.force_taffy_flexbox = true;
            fast.sync_changes(&store, &changes);
            reference.sync_changes(&store, &changes);
            assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
            assert!(reference.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!(fast.layout_of(top), reference.layout_of(top), "with_cover={with_cover}");
            let r = fast.layout_of(top).expect("top");
            let expected_h = 300.0 + if with_cover { 250.0 } else { 0.0 };
            assert_eq!((r.width, r.height), (500.0, expected_h), "with_cover={with_cover}");
            if let Some(c) = cover {
                let cr = fast.layout_of(c).expect("cover");
                assert_eq!((cr.width, cr.height), (500.0, 250.0));
            }
            assert!(
                fast.flex1d_hits <= 400,
                "D=30 chain (with_cover={with_cover}) ran {} flex1d hits (expected O(D) <= 400)",
                fast.flex1d_hits
            );
        }

        // 3. Pass-4 P0-1: nested auto-height `Row` chain (`D=20`, both `FlexStart` and default
        //    `Stretch` inside a `Column` root) and `D=11` binary tree of `Row`s must stay strictly
        //    `O(N)` (pre-fix cache bypass blew up as `O(3^D)` / `O(6^D)`).
        for align in [AlignItems::FlexStart, AlignItems::Stretch] {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let top = {
                let mut tx = store.tx();
                let top = tx.create();
                tx.edit::<Layout>(top)
                    .flex_direction(FlexDirection::Row)
                    .align_items(align)
                    .flex_shrink(0.0);
                tx.set_children(NodeId::ROOT, &[top]);
                let mut cur = top;
                for _ in 0..20 {
                    let next = tx.create();
                    tx.edit::<Layout>(next)
                        .flex_direction(FlexDirection::Row)
                        .align_items(align)
                        .flex_shrink(0.0);
                    tx.set_children(cur, &[next]);
                    cur = next;
                }
                let leaf = tx.create();
                tx.edit::<Layout>(leaf).width(px(10.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(cur, &[leaf]);
                tx.commit_into(&mut changes);
                top
            };
            let (mut fast, mut reference) = (TaffyStoreLayout::new(), TaffyStoreLayout::new());
            reference.force_taffy_flexbox = true;
            fast.sync_changes(&store, &changes);
            reference.sync_changes(&store, &changes);
            let t0 = std::time::Instant::now();
            assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
            let elapsed = t0.elapsed();
            assert!(reference.compute_layout(&store, NodeId::ROOT, VP));
            assert_eq!(fast.layout_of(top), reference.layout_of(top), "D=20 row chain {align:?}");
            let r = fast.layout_of(top).expect("row top");
            assert_eq!((r.width, r.height), (402.0, 10.0), "D=20 row chain {align:?}");
            assert!(
                fast.flex1d_hits <= 300,
                "D=20 row chain ({align:?}) blew up: hits={}, elapsed={elapsed:?}",
                fast.flex1d_hits
            );
            #[cfg(not(debug_assertions))]
            assert!(elapsed.as_millis() < 50, "D=20 row chain ({align:?}) slow in release: {elapsed:?}");
        }

        fn build_row_binary(tx: &mut nativeview_store::Transaction<'_>, d: usize) -> NodeId {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .flex_direction(FlexDirection::Row)
                .align_items(AlignItems::FlexStart)
                .flex_shrink(0.0);
            if d == 0 {
                tx.edit::<Layout>(n).width(px(2.0)).height(px(10.0));
            } else {
                let (l, r) = (build_row_binary(tx, d - 1), build_row_binary(tx, d - 1));
                tx.set_children(n, &[l, r]);
            }
            n
        }
        let run_row_binary = |depth: usize| -> (u64, std::time::Duration) {
            let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
            let top = {
                let mut tx = store.tx();
                let r = build_row_binary(&mut tx, depth);
                tx.edit::<Layout>(r).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0));
                tx.set_children(NodeId::ROOT, &[r]);
                tx.commit_into(&mut changes);
                r
            };
            let mut fast = TaffyStoreLayout::new();
            fast.sync_changes(&store, &changes);
            let t0 = std::time::Instant::now();
            assert!(fast.compute_layout(&store, NodeId::ROOT, VP));
            let dt = t0.elapsed();
            let r = fast.layout_of(top).expect("row binary root");
            assert_eq!((r.width, r.height), (2.0 * (1u32 << depth) as f32, 10.0));
            (fast.flex1d_hits, dt)
        };
        let (rh10, _) = run_row_binary(10);
        let (rh11, rdt11) = run_row_binary(11);
        assert!(
            rh11 <= (rh10 * 21) / 10 && rh11 <= 22_000,
            "row binary tree scaling non-linear: D=10 hits={rh10}, D=11 hits={rh11} ({rdt11:?})"
        );
        #[cfg(not(debug_assertions))]
        assert!(rdt11.as_millis() < 50, "D=11 row binary tree slow in release: {rdt11:?}");
        let _ = rdt11;
    }
}
