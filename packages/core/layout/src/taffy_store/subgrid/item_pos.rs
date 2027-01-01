//! Single grid item alignment/positioning, hidden & out-of-flow child collection, and
//! scrollable overflow finalization shared across root grids and subgrid containers.

use taffy::geometry::{Line, Point, Rect, Size};
use taffy::style::{
    AlignItems, AlignItemsKeyword, AlignSelf, AlignmentSafety, AvailableSpace, BoxGenerationMode,
    BoxSizing, ContainingBlockClaims, CoreStyle, Direction, GridItemStyle, Overflow, Position,
};
use taffy::tree::{
    AxisStaticPosition, Layout, LayoutInput, LayoutPartialTree, NodeId, OofCandidate,
    OofCandidates, RequestedAxis, RunMode, SizingMode, TraversePartialTree,
};
use taffy::util::{MaybeMath, MaybeResolve, ResolveOrZero};

use super::super::flex1d::helpers::{
    OverflowContainer, child_first_baseline, compute_scrollable_overflow_contribution,
    finalize_scrollable_overflow,
};
use super::super::view::LayoutView;
use super::measure::ratio_of_border_box;
use super::scope::resolve_oof_grid_area;
use super::types::{AxisTrackFrame, BothAxes, OzPlacement};

pub(super) fn align_item_within_area(
    grid_area: Line<f32>,
    alignment: AlignSelf,
    resolved_size: f32,
    margin: Line<Option<f32>>,
    baseline_shim: f32,
    direction: Direction,
) -> (f32, Line<f32>) {
    let non_auto = Line {
        start: margin.start.unwrap_or(0.0) + baseline_shim,
        end: margin.end.unwrap_or(0.0),
    };
    let area_size = (grid_area.end - grid_area.start).max(0.0);
    let free = (area_size - resolved_size - non_auto.sum()).max(0.0);
    let auto_cnt = u8::from(margin.start.is_none()) + u8::from(margin.end.is_none());
    let auto_sz = if auto_cnt > 0 { free / f32::from(auto_cnt) } else { 0.0 };
    let resolved_margin = Line {
        start: margin.start.unwrap_or(auto_sz) + baseline_shim,
        end: margin.end.unwrap_or(auto_sz),
    };
    let overflows = resolved_size + non_auto.sum() > area_size;
    let kw = if overflows && matches!(alignment.safety, AlignmentSafety::Safe) {
        AlignItemsKeyword::Start
    } else {
        alignment.keyword
    };
    let off = match kw {
        AlignItemsKeyword::Start
        | AlignItemsKeyword::FlexStart
        | AlignItemsKeyword::Baseline
        | AlignItemsKeyword::Stretch
        | AlignItemsKeyword::Normal
        | AlignItemsKeyword::SelfStart
        | AlignItemsKeyword::SelfEnd => {
            if direction.is_rtl() {
                area_size - resolved_size - resolved_margin.end
            } else {
                resolved_margin.start
            }
        }
        AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd => {
            if direction.is_rtl() {
                resolved_margin.start
            } else {
                area_size - resolved_size - resolved_margin.end
            }
        }
        AlignItemsKeyword::Center => {
            (area_size - resolved_size + resolved_margin.start - resolved_margin.end) * 0.5
        }
    };
    (grid_area.start + off, resolved_margin)
}

#[inline]
pub(super) fn relative_offset(
    position: Position,
    inset: Line<Option<f32>>,
    direction: Direction,
) -> f32 {
    if position != Position::Relative {
        return 0.0;
    }
    let rel = if direction.is_rtl() {
        inset.end.map(|v| -v).or(inset.start)
    } else {
        inset.start.or(inset.end.map(|v| -v))
    };
    rel.unwrap_or(0.0)
}

/// Shared hidden & out-of-flow (`position: absolute | fixed`) child collector for both root grids
/// and subgrid containers.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_hidden_and_oof_children(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    start_order: u32,
    border_box: Size<f32>,
    padding: Rect<f32>,
    border: Rect<f32>,
    scrollbar_gutter: Point<f32>,
    direction: Direction,
    justify_items: AlignItems,
    align_items: AlignItems,
    containing_block_claims: ContainingBlockClaims,
    col_frame: AxisTrackFrame,
    row_frame: AxisTrackFrame,
    oof_candidates: &mut OofCandidates,
) {
    let col_explicit = if col_frame.is_subgridded {
        col_frame.adopted_count
    } else {
        col_frame.counts.explicit
    };
    let row_explicit = if row_frame.is_subgridded {
        row_frame.adopted_count
    } else {
        row_frame.counts.explicit
    };
    let mut order = start_order;
    let count = tree.child_count(node);
    for idx in 0..count {
        let child = tree.get_child_id(node, idx);
        let cs = tree.style(child);
        if cs.box_generation_mode() == BoxGenerationMode::None {
            drop(cs);
            tree.set_unrounded_layout(child, &Layout::with_order(order));
            tree.compute_child_layout(child, LayoutInput::HIDDEN);
            order += 1;
            continue;
        }
        if cs.position().is_out_of_flow() {
            let pos = cs.position();
            let cdir = cs.direction();
            let js = cs
                .justify_self()
                .unwrap_or(justify_items)
                .resolve_self_relative(cdir, direction, true);
            let as_ = cs
                .align_self()
                .unwrap_or(align_items)
                .resolve_self_relative(cdir, direction, false);
            let col_pl = OzPlacement::from_line(&cs.grid_column(), col_explicit);
            let row_pl = OzPlacement::from_line(&cs.grid_row(), row_explicit);
            drop(cs);
            let area = if containing_block_claims.for_position(pos) {
                let padding_box = Rect {
                    left: border.left + if direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
                    right: border_box.width
                        - border.right
                        - if direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
                    top: border.top,
                    bottom: border_box.height - border.bottom - scrollbar_gutter.y,
                };
                resolve_oof_grid_area(
                    &tree.subgrid_scratch.tracks,
                    &col_frame,
                    &row_frame,
                    col_pl,
                    row_pl,
                    padding_box,
                )
            } else {
                Rect {
                    left: border.left
                        + padding.left
                        + if direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
                    right: border_box.width
                        - border.right
                        - padding.right
                        - if direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
                    top: border.top + padding.top,
                    bottom: border_box.height - border.bottom - padding.bottom - scrollbar_gutter.y,
                }
            };
            oof_candidates.push(OofCandidate {
                node: child,
                order,
                position: pos,
                static_position: Point {
                    x: AxisStaticPosition::from_alignment(
                        js,
                        Line { start: area.left, end: area.right },
                        direction.is_rtl(),
                    ),
                    y: AxisStaticPosition::from_alignment(
                        as_,
                        Line { start: area.top, end: area.bottom },
                        false,
                    ),
                },
            });
            order += 1;
        }
    }
}

/// Sizes, aligns, and positions a normal (non-subgrid) item inside `grid_area`.
#[allow(clippy::too_many_arguments)]
pub(super) fn align_and_position_item(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    order: u32,
    grid_area: Rect<f32>,
    containing_block_size: Size<Option<f32>>,
    container_align: BothAxes<AlignItems>,
    baseline_shim: f32,
    direction: Direction,
    padding_box_inset: Rect<f32>,
    overflow_container: &OverflowContainer,
    bubbled_candidates: &mut OofCandidates,
) -> (Rect<f32>, f32, f32, Option<f32>) {
    let grid_area_size = Size {
        width: (grid_area.right - grid_area.left).max(0.0),
        height: (grid_area.bottom - grid_area.top).max(0.0),
    };
    let calc = |v, b| tree.resolve_calc_value(v, b);
    let style = tree.style_with_ctx(node, containing_block_size, 0);
    let overflow = style.overflow();
    let contain = style.contain();
    let scrollbar_width = style.scrollbar_width();
    let aspect_ratio = style.aspect_ratio();
    let is_replaced = style.is_replaced();
    let item_dir = style.direction();
    let justify_self = style
        .justify_self()
        .unwrap_or(container_align.horizontal)
        .resolve_self_relative(item_dir, direction, true);
    let align_self = style
        .align_self()
        .unwrap_or(container_align.vertical)
        .resolve_self_relative(item_dir, direction, false);
    let position = style.position();
    let inset_h = style
        .inset()
        .horizontal_components()
        .map(|s| s.maybe_resolve(containing_block_size.width, calc));
    let inset_v = style
        .inset()
        .vertical_components()
        .map(|s| s.maybe_resolve(containing_block_size.height, calc));
    let padding = style
        .padding()
        .map(|p| p.resolve_or_zero(containing_block_size.width, calc));
    let border = style
        .border()
        .map(|p| p.resolve_or_zero(containing_block_size.width, calc));
    let pb = (padding + border).sum_axes();
    let bsa = if style.box_sizing() == BoxSizing::ContentBox { pb } else { Size::ZERO };
    let size_style = style.size();
    let inherent = size_style
        .maybe_resolve(containing_block_size, calc)
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(bsa);
    let min_sz = style
        .min_size()
        .maybe_resolve(containing_block_size, calc)
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(bsa)
        .or(pb.map(Some))
        .maybe_max(pb);
    let max_sz = style
        .max_size()
        .maybe_resolve(containing_block_size, calc)
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(bsa);
    let margin = style
        .margin()
        .map(|m| m.maybe_resolve(containing_block_size.width, calc));
    drop(style);

    let align_h = match justify_self.keyword {
        AlignItemsKeyword::Normal => {
            if inherent.width.is_some() || size_style.width.is_sizing_keyword() || is_replaced {
                AlignSelf::START
            } else {
                AlignSelf::STRETCH
            }
        }
        _ => justify_self,
    };
    let align_v = match align_self.keyword {
        AlignItemsKeyword::Normal => {
            if inherent.height.is_some()
                || size_style.height.is_sizing_keyword()
                || aspect_ratio.is_some()
                || is_replaced
            {
                AlignSelf::START
            } else {
                AlignSelf::STRETCH
            }
        }
        _ => align_self,
    };

    let area_minus_margin = Size {
        width: grid_area_size.width.maybe_sub(margin.left).maybe_sub(margin.right).max(0.0),
        height: (grid_area_size.height.maybe_sub(margin.top).maybe_sub(margin.bottom) - baseline_shim).max(0.0),
    };
    let width = inherent.width.or_else(|| {
        (margin.left.is_some() && margin.right.is_some() && align_h == AlignSelf::STRETCH)
            .then_some(area_minus_margin.width)
    });
    let Size { width, height } =
        ratio_of_border_box(Size { width, height: inherent.height }, aspect_ratio, bsa);
    let height = height.or_else(|| {
        (margin.top.is_some() && margin.bottom.is_some() && align_v == AlignSelf::STRETCH)
            .then_some(area_minus_margin.height)
    });
    let size = ratio_of_border_box(Size { width, height }, aspect_ratio, bsa).maybe_clamp(min_sz, max_sz);

    let mut out = tree.compute_child_layout(
        node,
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: size,
            known_dimensions_are_definite: Size { width: true, height: true },
            parent_size: containing_block_size,
            available_space: area_minus_margin.map(AvailableSpace::Definite),
            vertical_margins_are_collapsible: Line::FALSE,
        },
    );

    let Size { width, height } = size.unwrap_or(out.size).maybe_clamp(min_sz, max_sz);
    let (x_raw, x_margin) = align_item_within_area(
        Line { start: grid_area.left, end: grid_area.right },
        align_h,
        width,
        margin.horizontal_components(),
        0.0,
        direction,
    );
    let (y_raw, y_margin) = align_item_within_area(
        Line { start: grid_area.top, end: grid_area.bottom },
        align_v,
        height,
        margin.vertical_components(),
        baseline_shim,
        Direction::Ltr,
    );
    let x = x_raw + relative_offset(position, inset_h, direction);
    let y = y_raw + relative_offset(position, inset_v, Direction::Ltr);
    let resolved_margin = Rect {
        left: x_margin.start,
        right: x_margin.end,
        top: y_margin.start,
        bottom: y_margin.end,
    };

    let mut item_candidates = out.oof_candidates.take();
    if !item_candidates.is_empty() {
        item_candidates.translate(Point { x, y });
        bubbled_candidates.append(&mut item_candidates);
    }

    tree.set_unrounded_layout(
        node,
        &Layout {
            order,
            location: Point { x, y },
            size: Size { width, height },
            scrollable_overflow_rect: out.scrollable_overflow_rect,
            scrollbar_size: Size {
                width: if overflow.y == Overflow::Scroll { scrollbar_width } else { 0.0 },
                height: if overflow.x == Overflow::Scroll { scrollbar_width } else { 0.0 },
            },
            padding,
            border,
            margin: resolved_margin,
        },
    );

    let contrib = compute_scrollable_overflow_contribution(
        Point { x: x - padding_box_inset.left, y: y - padding_box_inset.top },
        Size { width, height },
        out.scrollable_overflow_rect.rect(),
        border,
        overflow,
        contain,
        overflow_container,
        resolved_margin,
    );
    let baseline = child_first_baseline(out.baselines.first, height, overflow.y);
    (contrib, y_raw, height, baseline)
}

/// Shared scrollable overflow finalizer for grid & subgrid containers.
pub(super) fn finalize_grid_overflow(
    item_overflow_rect: Rect<f32>,
    border_box: Size<f32>,
    padding: Rect<f32>,
    border: Rect<f32>,
    scrollbar_gutter: Point<f32>,
    direction: Direction,
    is_scroll_container: bool,
) -> taffy::tree::ScrollableOverflow {
    let client_w = (border_box.width - border.horizontal_axis_sum() - scrollbar_gutter.x).max(0.0);
    let ov_rect = if is_scroll_container {
        item_overflow_rect.union(Rect {
            left: if direction.is_rtl() { (client_w - padding.left).min(0.0) } else { 0.0 },
            right: if direction.is_rtl() { client_w } else { padding.right },
            top: 0.0,
            bottom: padding.bottom,
        })
    } else {
        item_overflow_rect.union(Rect {
            right: if direction.is_rtl() { client_w } else { 0.0 },
            ..Rect::ZERO
        })
    };
    finalize_scrollable_overflow(
        ov_rect,
        border_box - border.sum_axes() - Size { width: scrollbar_gutter.x, height: scrollbar_gutter.y },
        Point { x: direction.is_rtl(), y: false },
        is_scroll_container,
    )
}
