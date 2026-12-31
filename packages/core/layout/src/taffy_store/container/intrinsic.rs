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
use taffy::{
    CoreStyle, FlexboxContainerStyle, LayoutPartialTree, compute_flexbox_layout, compute_grid_layout,
};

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

/// Returns `true` when `n` is an indefinite-width, indefinite-height column flex container (or
/// an auto-sized flex row carrying its own `aspect-ratio`, `P2-2`) being measured for height
/// (`ComputeSize` `Both`/`Vertical`) or laid out directly as an auto-width root (`PerformLayout`,
/// e.g. `measure_root` / `RootSizing::Content`), so its height must be resolved against its
/// settled outer width.
#[inline]
pub(super) fn needs_settled_width_pass(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> bool {
    if (inputs.run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal)
        || inputs.known_dimensions.width.is_some()
        || inputs.known_dimensions.height.is_some()
    {
        return false;
    }
    let is_col = matches!(
        style.flex_direction(),
        FlexDirection::Column | FlexDirection::ColumnReverse
    );
    if !is_col && style.aspect_ratio().is_none() {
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
    let child_basis = {
        let pb = (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
            + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
        .sum_axes();
        let adj = if p_style.box_sizing() == BoxSizing::ContentBox { pb } else { Size::ZERO };
        let ar = p_style.aspect_ratio();
        let min_sz = p_style.min_size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar).maybe_add(adj);
        let max_sz = p_style.max_size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar).maybe_add(adj);
        let own_sz = if inputs.sizing_mode == SizingMode::InherentSize {
            p_style.size().maybe_resolve(inputs.parent_size, calc).maybe_apply_aspect_ratio(ar).maybe_add(adj)
        } else {
            Size::NONE
        };
        let axis_inner = |kd: Option<f32>, kd_def: bool, indef: bool, own: Option<f32>, lo: Option<f32>, hi: Option<f32>, pb_a: f32| {
            if indef {
                return None;
            }
            if let Some(v) = kd {
                return kd_def.then(|| (v - pb_a).max(0.0));
            }
            if let (Some(l), Some(h)) = (lo, hi) && h <= l {
                return Some((l.max(pb_a) - pb_a).max(0.0));
            }
            own.map(|v| (v.maybe_clamp(lo, hi).max(pb_a) - pb_a).max(0.0))
        };
        Size {
            width: axis_inner(inputs.known_dimensions.width, inputs.known_dimensions_are_definite.width, cross_indef.width, own_sz.width, min_sz.width, max_sz.width, pb.width),
            height: axis_inner(inputs.known_dimensions.height, inputs.known_dimensions_are_definite.height, cross_indef.height, own_sz.height, min_sz.height, max_sz.height, pb.height),
        }
    };
    let ratio_clamp = compute_content_size_ratio_clamp(tree, &p_style, inputs, prev_indef);
    let main_axis_tag = if matches!(p_style.flex_direction(), FlexDirection::Row | FlexDirection::RowReverse) { 1 } else { 2 };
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
    let prev_flex_ctx = tree.flex_item_ctx;
    tree.flex_item_ctx = (child_basis, main_axis_tag);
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
    tree.flex_item_ctx = prev_flex_ctx;
    tree.parent_cross_indefinite = prev_indef;
    if let Some(rc) = ratio_clamp {
        apply_content_size_ratio_clamp(&mut res.0, rc);
    }
    res
}

/// Post-layout `SizingMode::ContentSize` ratio transfer specification shared by Flexbox and Grid
/// containers (`P1-1`, `P1-2`, `P1-3`): handles both single-known-axis CSS Sizing 4 §5.1 ratio
/// transfer (gating content-size flooring on `overflow == Visible && raw_min_*_is_auto()`) and
/// `AvailableSpace::MinContent` Flexbox §4.5 transferred automatic minimum size when neither axis
/// is known (`A4d`/`A4e`/`A4f`).
enum ContentSizeRatioClamp {
    KnownAxis {
        w_known: bool,
        ratio_target: f32,
        content_floor: bool,
        min_v: Option<f32>,
        max_v: Option<f32>,
    },
    MinContentTransfer {
        t_min_w: Option<f32>,
        t_max_w: Option<f32>,
        t_min_h: Option<f32>,
        t_max_h: Option<f32>,
    },
}

fn compute_content_size_ratio_clamp(
    tree: &LayoutView<'_>,
    p_style: &StyleView<'_>,
    inputs: LayoutInput,
    prev_indef: Size<bool>,
) -> Option<ContentSizeRatioClamp> {
    if inputs.run_mode != RunMode::ComputeSize || inputs.sizing_mode != SizingMode::ContentSize {
        return None;
    }
    let ar = p_style.aspect_ratio()?;
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    let pb = (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
        + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
    .sum_axes();
    let cb = p_style.box_sizing() == BoxSizing::ContentBox;
    let adj = if cb { pb } else { Size::ZERO };
    let eff_parent = Size {
        width: if prev_indef.width { None } else { inputs.parent_size.width },
        height: if prev_indef.height { None } else { inputs.parent_size.height },
    };
    let raw_min = p_style.min_size().maybe_resolve(eff_parent, calc);
    let raw_max = p_style.max_size().maybe_resolve(eff_parent, calc);
    let min_w = (!p_style.raw_min_width_is_auto()).then_some(raw_min.width).flatten();
    let min_h = (!p_style.raw_min_height_is_auto()).then_some(raw_min.height).flatten();
    let max_w = (!p_style.raw_max_width_is_auto()).then_some(raw_max.width).flatten();
    let max_h = (!p_style.raw_max_height_is_auto()).then_some(raw_max.height).flatten();

    if inputs.known_dimensions.width.is_some() != inputs.known_dimensions.height.is_some() {
        let w_known = inputs.known_dimensions.width.is_some();
        let (ratio_target, content_floor, min_v, max_v) = if let Some(kw) = inputs.known_dimensions.width {
            let rt = if cb { (kw - pb.width).max(0.0) / ar + pb.height } else { (kw / ar).max(pb.height) };
            (
                rt,
                p_style.overflow().y == Overflow::Visible && p_style.raw_min_height_is_auto(),
                min_h.map(|v| (v + adj.height).max(pb.height)),
                max_h.map(|v| (v + adj.height).max(pb.height)),
            )
        } else {
            let kh = inputs.known_dimensions.height?;
            let rt = if cb { (kh - pb.height).max(0.0) * ar + pb.width } else { (kh * ar).max(pb.width) };
            (
                rt,
                p_style.overflow().x == Overflow::Visible && p_style.raw_min_width_is_auto(),
                min_w.map(|v| (v + adj.width).max(pb.width)),
                max_w.map(|v| (v + adj.width).max(pb.width)),
            )
        };
        return Some(ContentSizeRatioClamp::KnownAxis {
            w_known,
            ratio_target,
            content_floor,
            min_v,
            max_v,
        });
    }

    if inputs.known_dimensions.width.is_none() && inputs.known_dimensions.height.is_none() {
        let to_w = |h: f32| {
            if cb { h.max(0.0) * ar + pb.width } else { (h.max(pb.height) * ar).max(pb.width) }
        };
        let to_h = |w: f32| {
            if cb { w.max(0.0) / ar + pb.height } else { (w.max(pb.width) / ar).max(pb.height) }
        };
        let xfer_w = inputs.axis != RequestedAxis::Vertical
            && inputs.available_space.width == AvailableSpace::MinContent
            && p_style.raw_min_width_is_auto();
        let xfer_h = inputs.axis != RequestedAxis::Horizontal
            && inputs.available_space.height == AvailableSpace::MinContent
            && p_style.raw_min_height_is_auto();
        let t_min_w = xfer_w.then(|| min_h.map(to_w).filter(|v| v.is_finite())).flatten();
        let t_max_w = xfer_w.then(|| max_h.map(to_w).filter(|v| v.is_finite())).flatten();
        let t_min_h = xfer_h.then(|| min_w.map(to_h).filter(|v| v.is_finite())).flatten();
        let t_max_h = xfer_h.then(|| max_w.map(to_h).filter(|v| v.is_finite())).flatten();
        if t_min_w.is_some() || t_max_w.is_some() || t_min_h.is_some() || t_max_h.is_some() {
            return Some(ContentSizeRatioClamp::MinContentTransfer {
                t_min_w,
                t_max_w,
                t_min_h,
                t_max_h,
            });
        }
    }
    None
}

#[inline]
fn apply_content_size_ratio_clamp(out: &mut LayoutOutput, clamp: ContentSizeRatioClamp) {
    match clamp {
        ContentSizeRatioClamp::KnownAxis {
            w_known,
            ratio_target,
            content_floor,
            min_v,
            max_v,
        } => {
            let axis = if w_known { &mut out.size.height } else { &mut out.size.width };
            let base = if ratio_target.is_finite() {
                if content_floor { (*axis).max(ratio_target) } else { ratio_target }
            } else {
                *axis
            };
            *axis = base.maybe_clamp(min_v, max_v);
        }
        ContentSizeRatioClamp::MinContentTransfer {
            t_min_w,
            t_max_w,
            t_min_h,
            t_max_h,
        } => {
            if t_min_w.is_some() || t_max_w.is_some() {
                out.size.width = out.size.width.maybe_clamp(t_min_w, t_max_w);
            }
            if t_min_h.is_some() || t_max_h.is_some() {
                out.size.height = out.size.height.maybe_clamp(t_min_h, t_max_h);
            }
        }
    }
}

/// Dispatches CSS Grid / Subgrid layout while preserving CSS Sizing 4 §5.1 `aspect-ratio`
/// transfer under `SizingMode::ContentSize` when the Grid container is itself a flex item (`P1-2`).
#[inline]
pub(super) fn compute_grid_with_ratio_clamp(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    p_style: StyleView<'_>,
    mut inputs: LayoutInput,
) -> LayoutOutput {
    let prev = (tree.parent_cross_indefinite, tree.flex_item_ctx);
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    if inputs.run_mode == RunMode::ComputeSize {
        if prev.0.width
            && inputs.known_dimensions.width.is_some()
            && !own_axis_is_definite(&p_style, inputs, calc, false)
        {
            inputs.known_dimensions.width = None;
        }
        if prev.0.height
            && inputs.known_dimensions.height.is_some()
            && !own_axis_is_definite(&p_style, inputs, calc, true)
        {
            inputs.known_dimensions.height = None;
        }
    }
    let ratio_clamp = compute_content_size_ratio_clamp(tree, &p_style, inputs, prev.0);
    drop(p_style);
    (tree.parent_cross_indefinite, tree.flex_item_ctx) =
        (Size { width: false, height: false }, (Size::NONE, 0));
    let mut grid_out = if super::super::subgrid::has_subgrid_child(tree, n) {
        super::super::subgrid::compute_subgrid_grid_layout(tree, n, inputs)
    } else {
        compute_grid_layout(tree, n, inputs)
    };
    (tree.parent_cross_indefinite, tree.flex_item_ctx) = prev;
    if let Some(rc) = ratio_clamp {
        apply_content_size_ratio_clamp(&mut grid_out, rc);
    }
    grid_out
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
    let own_ar_spec = p_style.aspect_ratio().map(|ar| {
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let pb = (p_style.padding().resolve_or_zero(inputs.parent_size.width, calc)
            + p_style.border().resolve_or_zero(inputs.parent_size.width, calc))
        .sum_axes();
        let cb = p_style.box_sizing() == BoxSizing::ContentBox;
        let adj = if cb { pb } else { Size::ZERO };
        let min_w = p_style.min_size().width.maybe_resolve(inputs.parent_size.width, calc).map(|v| v + adj.width);
        let max_w = p_style.max_size().width.maybe_resolve(inputs.parent_size.width, calc).map(|v| v + adj.width);
        let min_h = p_style.min_size().height.maybe_resolve(inputs.parent_size.height, calc).map(|v| v + adj.height);
        let max_h = p_style.max_size().height.maybe_resolve(inputs.parent_size.height, calc).map(|v| v + adj.height);
        (ar, pb, cb, p_style.overflow().y == Overflow::Visible, p_style.raw_min_height_is_auto(), min_w, max_w, min_h, max_h)
    });
    let (mut out, _) = dispatch_flexbox_with_style(tree, n, p_style, pass1);
    let mut settled_w = out.size.width;
    if settled_w.is_finite() {
        // CSS Sizing 4 §5.1 transferred width constraints (`max-height -> max-width`,
        // `min-height -> min-width`) apply when width is auto and own `aspect-ratio` is set (`C4`).
        if let Some((ar, pb, cb, _, _, min_w, max_w, min_h, max_h)) = own_ar_spec {
            let to_w = |h: f32| if cb { (h - pb.height).max(0.0) * ar + pb.width } else { h * ar };
            // CSS Sizing 4 §5.1 / §4.1: `min-height` wins over `max-height` before transfer (`P3-2`).
            let eff_max_h = max_h.maybe_max(min_h);
            let t_max_w = eff_max_h.map(to_w).filter(|v| v.is_finite());
            let eff_max_w = max_w.maybe_min(t_max_w);
            let t_min_w = min_h.map(to_w).filter(|v| v.is_finite()).maybe_min(eff_max_w);
            let eff_min_w = min_w.maybe_max(t_min_w);
            settled_w = settled_w.maybe_clamp(eff_min_w, eff_max_w).max(pb.width);
            out.size.width = settled_w;
        }
        let mut pass2 = inputs;
        if pass2.run_mode == RunMode::ComputeSize {
            pass2.axis = RequestedAxis::Vertical;
        }
        pass2.known_dimensions.width = Some(settled_w);
        pass2.known_dimensions_are_definite.width = true;
        let prev_w_indef = tree.parent_cross_indefinite.width;
        tree.parent_cross_indefinite.width = false;
        let p_style = tree.style(n);
        let (mut pass2_out, mut pass2_markers) = dispatch_flexbox_with_style(tree, n, p_style, pass2);
        // Taffy 0.17 ignores `style.aspect_ratio()` on a flex container under `SizingMode::ContentSize`
        // (OOF / intrinsic measurement) even when `known_dimensions.width` is settled; apply CSS Sizing
        // 4 §5.1 directly against `settled_w` (`P2-2`: `C2`, `C4`, `C7`).
        if let Some((ar, pb, cb, ov_vis, raw_min_h_auto, _, _, min_h, max_h)) = own_ar_spec {
            let ratio_h = if cb {
                (settled_w - pb.width).max(0.0) / ar + pb.height
            } else {
                settled_w / ar
            };
            if ratio_h.is_finite() {
                let raw_h = if ov_vis && raw_min_h_auto {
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
#[path = "intrinsic_tests.rs"]
mod tests;
