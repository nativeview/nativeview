//! Zero-allocation monomorphic `SIMPLE_FLEX_1D` layout kernel with exact Taffy 0.17.0 parity.
//!
//! Eliminates Taffy's per-container `Vec<FlexItem>` + `Vec<FlexLine>` heap allocations (~2 allocs
//! per visited container per dirty pass) by running non-wrapping 1D flex containers (`Row` /
//! `Column`, `NoWrap`, non-baseline, in-flow children, no `aspect-ratio`) over a reusable
//! recursion-depth-sliced arena (`FlexScratch`) owned by `TaffyStoreLayout`.
//!
//! Any container or child using features outside `SIMPLE_FLEX_1D` bails out cleanly before any
//! recursive measurement or mutation, falling back seamlessly to `taffy::compute_flexbox_layout`.

mod cross_and_place;
pub(in crate::taffy_store) mod helpers;
mod main_axis;
pub(in crate::taffy_store) mod marker;
#[cfg(test)]
mod tests;

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{
    AlignContent, AlignContentKeyword, AlignItems, AlignItemsKeyword, AlignSelf, AvailableSpace,
    BoxGenerationMode, BoxSizing, CalcHandle, Contain, CoreStyle, Direction, FlexDirection,
    FlexWrap, FlexboxContainerStyle, FlexboxItemStyle, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Overflow, Position,
};
use taffy::style_helpers::TaffyMaxContent;
use taffy::tree::{
    Baselines, Layout, LayoutFlexboxContainer, LayoutInput, LayoutOutput, LayoutPartialTree,
    NodeId, OofPositioningArea, RequestedAxis, RunMode, SizingMode, TraversePartialTree,
};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::style::StyleView;
use super::view::LayoutView;
use helpers::{
    FlexDirExt, FlexRectExt, FlexRectSumExt, FlexSizeExt, finalize_scrollable_overflow,
    resolve_normal_alignment, resolve_relative_inset,
};

/// Reusable caller-owned scratch slab for nested `SIMPLE_FLEX_1D` passes (0 heap allocs after warm-up).
#[derive(Default)]
pub(in crate::taffy_store) struct FlexScratch {
    pub(super) items: Vec<FlexItem1D>,
    /// Most recently laid-out `ListMarker`'s first-line baseline (border-box top -> baseline).
    pub(in crate::taffy_store) last_marker_baseline: Option<(nativeview_store::NodeId, f32)>,
    /// Generation-tagged memo for `subtree_has_width_dependent_height` (O(1) clear per pass).
    pub(in crate::taffy_store) width_dep: super::container::intrinsic::WidthDepMemo,
}

impl FlexScratch {
    /// Empties the slab while retaining allocated capacity for subsequent passes.
    #[inline]
    pub(in crate::taffy_store) fn clear(&mut self) {
        self.items.clear();
        self.last_marker_baseline = None;
        self.width_dep.clear();
    }

    /// Empties the slab and releases heap capacity (called by `TaffyStoreLayout::reset`).
    #[inline]
    pub(in crate::taffy_store) fn reset(&mut self) {
        self.items.clear();
        self.items.shrink_to_fit();
        self.last_marker_baseline = None;
        self.width_dep.reset();
    }
}

/// Compact `Copy` per-item scratch record for a single-line non-reversed 1D flex container.
#[derive(Clone, Copy)]
pub(super) struct FlexItem1D {
    pub(super) node: NodeId,
    pub(super) order: u32,
    pub(super) size: Size<Option<f32>>,
    pub(super) min_size: Size<Option<f32>>,
    pub(super) max_size: Size<Option<f32>>,
    /// Cross max size clamping a stretched item, resolved against the container's inner size even
    /// when that size is indefinite (Taffy 0.17.0 `determine_used_cross_size`).
    pub(super) stretch_max_cross: Option<f32>,
    pub(super) align_self: AlignSelf,
    pub(super) overflow: Point<Overflow>,
    pub(super) contain: Contain,
    pub(super) flex_shrink: f32,
    pub(super) flex_grow: f32,
    pub(super) flex_basis_resolved: Option<f32>,
    pub(super) flex_basis_is_auto: bool,
    pub(super) size_cross_is_auto: bool,
    pub(super) flex_basis_is_definite: bool,
    pub(super) resolved_minimum_main_size: f32,
    pub(super) relative_inset: Size<f32>,
    pub(super) margin: Rect<f32>,
    pub(super) margin_is_auto: Rect<bool>,
    pub(super) padding: Rect<f32>,
    pub(super) border: Rect<f32>,
    pub(super) flex_basis: f32,
    pub(super) inner_flex_basis: f32,
    pub(super) violation: f32,
    pub(super) frozen: bool,
    pub(super) content_flex_fraction: f32,
    pub(super) hypothetical_inner_size: Size<f32>,
    pub(super) hypothetical_outer_size: Size<f32>,
    pub(super) target_size: Size<f32>,
    pub(super) outer_target_size: Size<f32>,
    pub(super) offset_main: f32,
    pub(super) offset_cross: f32,
}

impl FlexItem1D {
    #[inline(always)]
    pub(super) fn is_scroll_container(&self) -> bool {
        self.overflow.x.is_scroll_container() | self.overflow.y.is_scroll_container()
    }

    #[inline(always)]
    pub(super) fn is_stretched(&self, dir: FlexDirection) -> bool {
        !self.margin_is_auto.cross_start_val(dir)
            && !self.margin_is_auto.cross_end_val(dir)
            && self.align_self == AlignSelf::STRETCH
            && self.size_cross_is_auto
    }
}

/// Container-level resolved constants for a single `SIMPLE_FLEX_1D` pass.
pub(super) struct Algo1D {
    pub(super) dir: FlexDirection,
    pub(super) layout_direction: Direction,
    pub(super) is_row: bool,
    pub(super) is_column: bool,
    pub(super) min_size: Size<Option<f32>>,
    pub(super) max_size: Size<Option<f32>>,
    pub(super) border: Rect<f32>,
    pub(super) content_box_inset: Rect<f32>,
    pub(super) padding_box_inset: Rect<f32>,
    pub(super) padding: Rect<f32>,
    pub(super) is_scroll_container: bool,
    pub(super) gap: Size<f32>,
    pub(super) align_items: AlignItems,
    pub(super) align_content: AlignContent,
    pub(super) justify_content: JustifyContent,
    pub(super) node_outer_size: Size<Option<f32>>,
    pub(super) node_inner_size: Size<Option<f32>>,
    pub(super) known_main_size_is_definite: bool,
    pub(super) known_cross_size_is_definite: bool,
    pub(super) has_definite_main_size: bool,
    pub(super) container_size: Size<f32>,
    pub(super) inner_container_size: Size<f32>,
}

/// Pre-resolved container state extracted from the caller's already-borrowed [`StyleView`],
/// avoiding a redundant `get_flexbox_container_style` borrow on container entry.
pub(in crate::taffy_store) struct Flex1dHeader {
    algo: Algo1D,
    contain: Contain,
    gap_style: Size<LengthPercentage>,
    styled_known: Size<Option<f32>>,
}

/// Result of inspecting an already-borrowed container [`StyleView`] for `SIMPLE_FLEX_1D`.
pub(in crate::taffy_store) enum Flex1dEntry {
    /// `RunMode::ComputeSize` resolved immediately from style/known dimensions.
    ShortCircuit(LayoutOutput),
    /// Eligible container header ready to run over `FlexScratch`.
    Run(Flex1dHeader),
}

/// Inspects an already-borrowed [`StyleView`] for `SIMPLE_FLEX_1D` eligibility and extracts all
/// container constants in one pass. Returns `None` if the container must use full Taffy.
#[inline]
pub(in crate::taffy_store) fn prepare_simple_flex_1d(
    style: &StyleView<'_>,
    inputs: LayoutInput,
    calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
) -> Option<Flex1dEntry> {
    let dir = style.flex_direction();
    let own_size = style.size();
    let own_min = style.min_size();
    let own_max = style.max_size();
    if !matches!(dir, FlexDirection::Row | FlexDirection::Column)
        || style.flex_wrap() != FlexWrap::NoWrap
        || style.align_items().keyword == AlignItemsKeyword::Baseline
        || style.raw_aspect_ratio().is_some()
        || style.scrollbar_width() != 0.0
        || own_size.width.is_sizing_keyword()
        || own_size.height.is_sizing_keyword()
        || style.has_min_max_sizing_keyword()
    {
        return None;
    }

    let LayoutInput {
        known_dimensions,
        parent_size,
        run_mode,
        ..
    } = inputs;

    let contain = style.contain();
    let padding = style.padding().resolve_or_zero(parent_size.width, calc);
    let border = style.border().resolve_or_zero(parent_size.width, calc);
    let padding_border_sum = padding.sum_axes() + border.sum_axes();
    let box_sizing_adjustment = if style.box_sizing() == BoxSizing::ContentBox {
        padding_border_sum
    } else {
        Size::ZERO
    };

    let min_size = own_min
        .maybe_resolve(parent_size, calc)
        .maybe_add(box_sizing_adjustment);
    let max_size = own_max
        .maybe_resolve(parent_size, calc)
        .maybe_add(box_sizing_adjustment);
    let clamped_style_size = if inputs.sizing_mode == SizingMode::InherentSize {
        style
            .size()
            .maybe_resolve(parent_size, calc)
            .maybe_add(box_sizing_adjustment)
            .maybe_clamp(min_size, max_size)
    } else {
        Size::NONE
    };
    let min_max_definite_size = min_size.zip_map(max_size, |min, max| match (min, max) {
        (Some(min), Some(max)) if max <= min => Some(min),
        _ => None,
    });
    let styled_known = known_dimensions
        .or(min_max_definite_size.or(clamped_style_size).maybe_max(padding_border_sum));

    // O(1) ComputeSize short-circuit (exact mirror of Taffy 0.17.0; scrollbar_width is 0 here).
    if run_mode == RunMode::ComputeSize
        && styled_known.width.is_some()
        && (styled_known.height.is_some() || inputs.axis == RequestedAxis::Horizontal)
    {
        let cross_size = styled_known.cross_val(dir).map(|size| {
            size.maybe_clamp(min_size.cross_val(dir), max_size.cross_val(dir))
                .max((padding + border).cross_sum(dir))
        });
        let size = styled_known
            .with_cross_val(dir, cross_size)
            .unwrap_or(Size::ZERO);
        return Some(Flex1dEntry::ShortCircuit(LayoutOutput::from_outer_size(
            size,
        )));
    }

    let known_def = inputs
        .known_dimensions_are_definite
        .zip_map(known_dimensions, |is_def, kd| is_def || kd.is_none());

    let is_row = dir.is_row_dir();
    let is_column = dir.is_col_dir();
    let align_items = resolve_normal_alignment(style.align_items());
    let align_content = match style.align_content() {
        AlignContent {
            keyword: AlignContentKeyword::Normal,
            ..
        } => AlignContent::STRETCH,
        other => other,
    };
    let justify_content = match style.justify_content() {
        JustifyContent {
            keyword: AlignContentKeyword::Normal,
            ..
        } => JustifyContent::FLEX_START,
        other => other,
    };
    let layout_direction = style.direction();
    let overflow = style.overflow();
    let is_scroll_container =
        overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let content_box_inset = padding + border;
    let padding_box_inset = border;
    let node_outer_size = styled_known;
    let node_inner_size = node_outer_size.maybe_sub(content_box_inset.sum_axes());
    let known_main_size_is_definite = known_def.main_val(dir);
    let has_definite_main_size = known_main_size_is_definite && styled_known.main_val(dir).is_some();
    let known_cross_size_is_definite = known_def.cross_val(dir);
    let gap_style = style.gap();
    let gap = gap_style.resolve_or_zero(node_inner_size.or(Size::zero()), calc);
    let container_size = Size::ZERO.with_main_val(dir, node_outer_size.main_val(dir).unwrap_or(0.0));
    let inner_container_size =
        Size::ZERO.with_main_val(dir, node_inner_size.main_val(dir).unwrap_or(0.0));

    Some(Flex1dEntry::Run(Flex1dHeader {
        algo: Algo1D {
            dir,
            layout_direction,
            is_row,
            is_column,
            min_size,
            max_size,
            border,
            content_box_inset,
            padding_box_inset,
            padding,
            is_scroll_container,
            gap,
            align_items,
            align_content,
            justify_content,
            node_outer_size,
            node_inner_size,
            known_main_size_is_definite,
            known_cross_size_is_definite,
            has_definite_main_size,
            container_size,
            inner_container_size,
        },
        contain,
        gap_style,
        styled_known,
    }))
}

#[inline]
fn determine_available_space(
    known_dimensions: Size<Option<f32>>,
    outer_available_space: Size<AvailableSpace>,
    c: &Algo1D,
) -> Size<AvailableSpace> {
    let width = match known_dimensions.width {
        Some(w) => AvailableSpace::Definite((w - c.content_box_inset.horizontal_axis_sum()).max(0.0)),
        None => outer_available_space
            .width
            .maybe_sub(c.content_box_inset.horizontal_axis_sum())
            .maybe_max(0.0),
    };
    let height = match known_dimensions.height {
        Some(h) => AvailableSpace::Definite((h - c.content_box_inset.vertical_axis_sum()).max(0.0)),
        None => outer_available_space
            .height
            .maybe_sub(c.content_box_inset.vertical_axis_sum())
            .maybe_max(0.0),
    };
    Size { width, height }
}

/// Runs the zero-alloc `SIMPLE_FLEX_1D` kernel using a pre-resolved [`Flex1dHeader`].
/// Returns `None` (with `flex_scratch` untouched) if any child requires full Taffy.
pub(in crate::taffy_store) fn try_compute_simple_flex_1d(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    inputs: LayoutInput,
    header: Flex1dHeader,
) -> Option<(LayoutOutput, bool)> {
    let Flex1dHeader {
        algo: mut c,
        contain,
        gap_style,
        styled_known,
    } = header;
    let LayoutInput {
        available_space,
        run_mode,
        ..
    } = inputs;
    let dir = c.dir;

    // Step 1: Scan children into `flex_scratch.items[base..]`, bailing out on any unsupported child.
    let base = tree.flex_scratch.items.len();
    let child_count = tree.child_count(node);
    // Percentages resolve against the container's inner size only where that size is definite: a
    // known size derived from the container's own content is indefinite (Taffy 0.17.0).
    let percent_resolution_main = c
        .node_inner_size
        .main_val(dir)
        .filter(|_| c.known_main_size_is_definite);
    let percent_resolution_cross = c
        .node_inner_size
        .cross_val(dir)
        .filter(|_| c.known_cross_size_is_definite);
    let percent_resolution_size = Size::NONE
        .with_main_val(dir, percent_resolution_main)
        .with_cross_val(dir, percent_resolution_cross);

    let is_list_item = tree
        .style_flags
        .get(super::view::ix(node))
        .is_some_and(|f| f.contains(super::responsive::sync::NodeStyleFlags::LIST_ITEM));
    let mut has_hidden_children = false;
    let mut has_oof_markers = false;
    let mut all_markers_simple = is_list_item;
    let mut reserved = false;
    for order in 0..child_count {
        let child = tree.get_child_id(node, order);
        let child_style = tree.get_flexbox_child_style(child);
        if child_style.box_generation_mode() == BoxGenerationMode::None {
            has_hidden_children = true;
            continue;
        }
        let pos = child_style.position();
        if pos.is_out_of_flow() {
            if child_style.is_list_marker() && pos == Position::Absolute {
                has_oof_markers = true;
                all_markers_simple &= marker::is_simple_direct_outside_marker(&child_style);
                continue;
            }
            drop(child_style);
            tree.flex_scratch.items.truncate(base);
            return None;
        }
        if child_style.raw_aspect_ratio().is_some()
            || child_style.scrollbar_width() != 0.0
        {
            drop(child_style);
            tree.flex_scratch.items.truncate(base);
            return None;
        }
        let align_self = resolve_normal_alignment(child_style.align_self().unwrap_or(c.align_items))
            .resolve_self_relative(child_style.direction(), c.layout_direction, c.is_column);
        if align_self.keyword == AlignItemsKeyword::Baseline {
            drop(child_style);
            tree.flex_scratch.items.truncate(base);
            return None;
        }
        let size_style = child_style.size();
        let min_size_style = child_style.min_size();
        let max_size_style = child_style.max_size();
        let flex_basis_style = child_style.flex_basis();
        if size_style.width.is_sizing_keyword()
            || size_style.height.is_sizing_keyword()
            || child_style.has_min_max_sizing_keyword()
            || flex_basis_style.is_sizing_keyword()
            || flex_basis_style.is_content()
        {
            drop(child_style);
            tree.flex_scratch.items.truncate(base);
            return None;
        }

        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let child_padding = child_style
            .padding()
            .resolve_or_zero(c.node_inner_size.width, calc);
        let child_border = child_style
            .border()
            .resolve_or_zero(c.node_inner_size.width, calc);
        let child_bsa = if child_style.box_sizing() == BoxSizing::ContentBox {
            (child_padding + child_border).sum_axes()
        } else {
            Size::ZERO
        };
        let relative_inset = if pos == Position::Relative {
            let inset = child_style
                .inset()
                .zip_with_size(c.node_inner_size, |p, s| p.maybe_resolve(s, calc));
            resolve_relative_inset(inset, &c)
        } else {
            Size::ZERO
        };
        let margin_raw = child_style.margin();
        let child_margin = margin_raw.resolve_or_zero(c.node_inner_size.width, calc);
        let margin_is_auto = margin_raw.map(LengthPercentageAuto::is_auto);
        let flex_basis_resolved = flex_basis_style
            .maybe_resolve(percent_resolution_main, calc)
            .maybe_add(child_bsa.main_val(dir));

        let item = FlexItem1D {
            node: child,
            order: order as u32,
            size: size_style
                .maybe_resolve(percent_resolution_size, calc)
                .maybe_add(child_bsa),
            min_size: min_size_style
                .maybe_resolve(percent_resolution_size, calc)
                .maybe_add(child_bsa),
            max_size: max_size_style
                .maybe_resolve(percent_resolution_size, calc)
                .maybe_add(child_bsa),
            stretch_max_cross: max_size_style
                .cross_val(dir)
                .maybe_resolve(c.node_inner_size.cross_val(dir), calc)
                .maybe_add(child_bsa.cross_val(dir)),
            align_self,
            overflow: child_style.overflow(),
            contain: child_style.contain(),
            flex_shrink: child_style.flex_shrink(),
            flex_grow: child_style.flex_grow(),
            flex_basis_resolved,
            flex_basis_is_auto: flex_basis_style.is_auto(),
            size_cross_is_auto: size_style.cross_val(dir).is_auto(),
            flex_basis_is_definite: false,
            resolved_minimum_main_size: 0.0,
            relative_inset,
            margin: child_margin,
            margin_is_auto,
            padding: child_padding,
            border: child_border,
            flex_basis: 0.0,
            inner_flex_basis: 0.0,
            violation: 0.0,
            frozen: false,
            content_flex_fraction: 0.0,
            hypothetical_inner_size: Size::ZERO,
            hypothetical_outer_size: Size::ZERO,
            target_size: Size::ZERO,
            outer_target_size: Size::ZERO,
            offset_main: 0.0,
            offset_cross: 0.0,
        };
        drop(child_style);
        if !reserved {
            tree.flex_scratch.items.reserve(child_count - order);
            reserved = true;
        }
        tree.flex_scratch.items.push(item);
    }

    #[cfg(test)]
    {
        *tree.flex1d_hits += 1;
    }

    let count = tree.flex_scratch.items.len() - base;

    // Step 2: Determine available space for items.
    let inner_avail = determine_available_space(styled_known, available_space, &c);

    // Step 3: Determine flex base size & hypothetical main size.
    main_axis::determine_flex_base_size(tree, &c, inner_avail, base, count);

    // Steps 4–5: Determine container main size (single line) & re-resolve percentage main gap.
    if c.node_outer_size.main_val(dir).is_none() {
        main_axis::determine_container_main_size(tree, inner_avail, base, count, &mut c);
        c.node_inner_size
            .set_main_val(dir, Some(c.inner_container_size.main_val(dir)));
        c.node_outer_size
            .set_main_val(dir, Some(c.container_size.main_val(dir)));
        let new_gap = gap_style
            .main_val(dir)
            .maybe_resolve(c.inner_container_size.main_val(dir), |val, basis| {
                tree.resolve_calc_value(val, basis)
            })
            .unwrap_or(0.0);
        c.gap.set_main_val(dir, new_gap);
    }

    if run_mode == RunMode::ComputeSize && dir.main_is_requested(inputs.axis) {
        tree.flex_scratch.items.truncate(base);
        let size = Size::ZERO.with_main_val(dir, c.container_size.main_val(dir));
        return Some((LayoutOutput::from_outer_size(size), false));
    }

    // Step 6: Resolve flexible lengths.
    main_axis::resolve_flexible_lengths(&mut tree.flex_scratch.items[base..base + count], &c);

    // Step 7: Determine hypothetical cross size.
    cross_and_place::determine_hypothetical_cross_size(
        tree,
        &c,
        styled_known,
        inner_avail,
        base,
        count,
    );

    // Steps 8–16: Line cross size, align-content stretch, used cross size, alignment, container cross size.
    let (line_cross_size, line_offset_cross) = cross_and_place::resolve_cross_and_alignment(
        &mut tree.flex_scratch.items[base..base + count],
        styled_known,
        &mut c,
    );

    if run_mode == RunMode::ComputeSize {
        tree.flex_scratch.items.truncate(base);
        return Some((LayoutOutput::from_outer_size(c.container_size), false));
    }

    // Final layout pass in document order.
    let (inflow_overflow_rect, candidates, first_vertical_baseline, direct_oof_markers) =
        cross_and_place::final_layout_pass(
            tree, node, child_count, has_oof_markers, all_markers_simple, &c,
            line_cross_size, line_offset_cross, base, count,
        );

    tree.flex_scratch.items.truncate(base);

    // Lay out any `Display::None` direct children (exact mirror of Taffy lines 535-549).
    if has_hidden_children {
        for order in 0..child_count {
            let child = tree.get_child_id(node, order);
            if tree.get_flexbox_child_style(child).box_generation_mode() == BoxGenerationMode::None
            {
                tree.set_unrounded_layout(child, &Layout::with_order(order as u32));
                tree.compute_child_layout(
                    child,
                    LayoutInput {
                        known_dimensions: Size::NONE,
                        known_dimensions_are_definite: Size {
                            width: true,
                            height: true,
                        },
                        parent_size: Size::NONE,
                        available_space: Size::MAX_CONTENT,
                        sizing_mode: SizingMode::ContentSize,
                        axis: RequestedAxis::Both,
                        run_mode: RunMode::PerformLayout,
                        vertical_margins_are_collapsible: Line::FALSE,
                    },
                );
            }
        }
    }

    let overflow_size = c.container_size - c.border.sum_axes();
    let scrollable_overflow = finalize_scrollable_overflow(
        inflow_overflow_rect,
        overflow_size,
        Point {
            x: c.layout_direction.is_rtl(),
            y: false,
        },
        c.is_scroll_container,
    );
    let mut output = LayoutOutput::from_sizes_and_baselines(
        c.container_size,
        scrollable_overflow,
        Baselines::from_first(first_vertical_baseline),
    );
    output.oof_candidates = candidates;
    output.oof_positioning_area = Some(OofPositioningArea {
        size: c.container_size - c.padding_box_inset.sum_axes(),
        offset: Point {
            x: c.padding_box_inset.left,
            y: c.padding_box_inset.top,
        },
    });
    if contain.suppresses_baseline() {
        output.baselines = Baselines::NONE;
    }
    Some((output, direct_oof_markers))
}
