//! Alignment, baseline, relative-inset, and scrollable-overflow helpers mirroring Taffy 0.17.0.

use taffy::geometry::{AbsoluteAxis, Line, Point, Rect, Size};
use taffy::style::{
    AlignContent, AlignContentKeyword, AlignItems, AlignItemsKeyword, AlignmentSafety,
    AvailableSpace, Contain, Direction, FlexDirection, Overflow, Position,
};
use taffy::tree::{
    AxisStaticAlign, AxisStaticEdge, AxisStaticPosition, LayoutFlexboxContainer, LayoutInput,
    LayoutPartialTree, NodeId, OofCandidate, OofCandidates, RequestedAxis, RunMode,
    ScrollableOverflow, SizingMode,
};

use super::super::view::LayoutView;
use super::Algo1D;

pub(super) trait FlexDirExt {
    fn is_row_dir(&self) -> bool;
    fn is_col_dir(&self) -> bool;
    fn main_abs_axis(self) -> AbsoluteAxis;
    fn cross_abs_axis(self) -> AbsoluteAxis;
    fn main_is_requested(self, axis: RequestedAxis) -> bool;
}

impl FlexDirExt for FlexDirection {
    #[inline(always)]
    fn is_row_dir(&self) -> bool {
        matches!(self, FlexDirection::Row | FlexDirection::RowReverse)
    }

    #[inline(always)]
    fn is_col_dir(&self) -> bool {
        matches!(self, FlexDirection::Column | FlexDirection::ColumnReverse)
    }

    #[inline(always)]
    fn main_abs_axis(self) -> AbsoluteAxis {
        if self.is_row_dir() {
            AbsoluteAxis::Horizontal
        } else {
            AbsoluteAxis::Vertical
        }
    }

    #[inline(always)]
    fn cross_abs_axis(self) -> AbsoluteAxis {
        if self.is_row_dir() {
            AbsoluteAxis::Vertical
        } else {
            AbsoluteAxis::Horizontal
        }
    }

    #[inline(always)]
    fn main_is_requested(self, axis: RequestedAxis) -> bool {
        matches!(
            (self.is_row_dir(), axis),
            (true, RequestedAxis::Horizontal) | (false, RequestedAxis::Vertical)
        )
    }
}

pub(super) trait FlexSizeExt<T> {
    fn main_val(self, dir: FlexDirection) -> T;
    fn cross_val(self, dir: FlexDirection) -> T;
    fn set_main_val(&mut self, dir: FlexDirection, val: T);
    fn set_cross_val(&mut self, dir: FlexDirection, val: T);
    fn with_main_val(self, dir: FlexDirection, val: T) -> Self;
    fn with_cross_val(self, dir: FlexDirection, val: T) -> Self;
}

impl<T> FlexSizeExt<T> for Size<T> {
    #[inline(always)]
    fn main_val(self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.width } else { self.height }
    }

    #[inline(always)]
    fn cross_val(self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.height } else { self.width }
    }

    #[inline(always)]
    fn set_main_val(&mut self, dir: FlexDirection, val: T) {
        if dir.is_row_dir() {
            self.width = val;
        } else {
            self.height = val;
        }
    }

    #[inline(always)]
    fn set_cross_val(&mut self, dir: FlexDirection, val: T) {
        if dir.is_row_dir() {
            self.height = val;
        } else {
            self.width = val;
        }
    }

    #[inline(always)]
    fn with_main_val(mut self, dir: FlexDirection, val: T) -> Self {
        self.set_main_val(dir, val);
        self
    }

    #[inline(always)]
    fn with_cross_val(mut self, dir: FlexDirection, val: T) -> Self {
        self.set_cross_val(dir, val);
        self
    }
}

pub(super) trait FlexRectExt<T> {
    fn main_start_val(&self, dir: FlexDirection) -> T;
    fn main_end_val(&self, dir: FlexDirection) -> T;
    fn cross_start_val(&self, dir: FlexDirection) -> T;
    fn cross_end_val(&self, dir: FlexDirection) -> T;
    fn zip_with_size<U, V>(self, size: Size<U>, f: impl Fn(T, U) -> V) -> Rect<V>
    where
        U: Copy;
}

impl<T: Copy> FlexRectExt<T> for Rect<T> {
    #[inline(always)]
    fn main_start_val(&self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.left } else { self.top }
    }

    #[inline(always)]
    fn main_end_val(&self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.right } else { self.bottom }
    }

    #[inline(always)]
    fn cross_start_val(&self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.top } else { self.left }
    }

    #[inline(always)]
    fn cross_end_val(&self, dir: FlexDirection) -> T {
        if dir.is_row_dir() { self.bottom } else { self.right }
    }

    #[inline(always)]
    fn zip_with_size<U: Copy, V>(self, size: Size<U>, f: impl Fn(T, U) -> V) -> Rect<V> {
        Rect {
            left: f(self.left, size.width),
            right: f(self.right, size.width),
            top: f(self.top, size.height),
            bottom: f(self.bottom, size.height),
        }
    }
}

pub(super) trait FlexRectSumExt {
    fn main_sum(&self, dir: FlexDirection) -> f32;
    fn cross_sum(&self, dir: FlexDirection) -> f32;
}

impl FlexRectSumExt for Rect<f32> {
    #[inline(always)]
    fn main_sum(&self, dir: FlexDirection) -> f32 {
        if dir.is_row_dir() {
            self.left + self.right
        } else {
            self.top + self.bottom
        }
    }

    #[inline(always)]
    fn cross_sum(&self, dir: FlexDirection) -> f32 {
        if dir.is_row_dir() {
            self.top + self.bottom
        } else {
            self.left + self.right
        }
    }
}

/// Single-axis `ComputeSize` probe helper (`taffy::tree::LayoutPartialTreeExt::measure_child_size`
/// is `pub(crate)` in Taffy 0.17.0 and cannot be imported externally).
#[inline]
pub(in crate::taffy_store) fn measure_child_axis(
    tree: &mut LayoutView<'_>,
    node_id: NodeId,
    known_dimensions: Size<Option<f32>>,
    parent_size: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    sizing_mode: SizingMode,
    axis: AbsoluteAxis,
) -> f32 {
    tree.compute_child_layout(
        node_id,
        LayoutInput {
            known_dimensions,
            known_dimensions_are_definite: Size {
                width: true,
                height: true,
            },
            parent_size,
            available_space,
            sizing_mode,
            axis: axis.into(),
            run_mode: RunMode::ComputeSize,
            vertical_margins_are_collapsible: Line::FALSE,
        },
    )
    .size
    .get_abs(axis)
}

/// Container geometry shared by its children's scrollable overflow contributions.
pub(in crate::taffy_store) struct OverflowContainer {
    pub(in crate::taffy_store) parent_is_scroll_container: bool,
    pub(in crate::taffy_store) parent_size: Size<f32>,
    pub(in crate::taffy_store) reversed: Point<bool>,
    pub(in crate::taffy_store) padding: Rect<f32>,
}

/// Resolve `normal` alignment to `stretch` for flex items (CSS Align 3 §5).
#[inline(always)]
pub(super) fn resolve_normal_alignment(alignment: AlignItems) -> AlignItems {
    match alignment.keyword {
        AlignItemsKeyword::Normal => AlignItems::STRETCH,
        _ => alignment,
    }
}

/// Computes total space taken by gaps between `num_items` items along one axis.
#[inline(always)]
pub(super) fn sum_axis_gaps(gap: f32, num_items: usize) -> f32 {
    if num_items <= 1 {
        0.0
    } else {
        gap * (num_items - 1) as f32
    }
}

/// Resolve a `position: relative` item's inset to a single offset in the container's flex axes.
#[inline]
pub(super) fn resolve_relative_inset(inset: Rect<Option<f32>>, c: &Algo1D) -> Size<f32> {
    let dir = c.dir;
    let is_rtl_row = c.is_row && c.layout_direction.is_rtl();
    let is_rtl_column = c.is_column && c.layout_direction.is_rtl();
    let main = if is_rtl_row {
        inset
            .main_end_val(dir)
            .or(inset.main_start_val(dir).map(|pos| -pos))
            .unwrap_or(0.0)
    } else {
        inset
            .main_start_val(dir)
            .or(inset.main_end_val(dir).map(|pos| -pos))
            .unwrap_or(0.0)
    };
    let cross = if is_rtl_column {
        inset
            .cross_end_val(dir)
            .map(|pos| -pos)
            .or(inset.cross_start_val(dir))
            .unwrap_or(0.0)
    } else {
        inset
            .cross_start_val(dir)
            .or(inset.cross_end_val(dir).map(|pos| -pos))
            .unwrap_or(0.0)
    };
    let mut out = Size::ZERO;
    out.set_main_val(dir, main);
    out.set_cross_val(dir, cross);
    out
}

/// First baseline of a child box (mirroring `taffy::compute::common::alignment::child_first_baseline`).
#[inline]
pub(in crate::taffy_store) fn child_first_baseline(
    first_baseline: Option<f32>,
    height: f32,
    overflow_y: Overflow,
) -> Option<f32> {
    if overflow_y.is_scroll_container() {
        Some(first_baseline.unwrap_or(height).min(height).max(0.0))
    } else {
        first_baseline
    }
}

/// Resolve spec-defined fallbacks for [`AlignContent`] (mirroring Taffy 0.17.0).
#[inline]
pub(in crate::taffy_store) fn apply_alignment_fallback(
    free_space: f32,
    num_items: usize,
    alignment_mode: AlignContent,
) -> AlignContentKeyword {
    let mut keyword = match alignment_mode.keyword {
        AlignContentKeyword::Normal => AlignContentKeyword::Stretch,
        keyword => keyword,
    };
    let mut is_safe = matches!(alignment_mode.safety, AlignmentSafety::Safe);

    if num_items <= 1 || free_space <= 0.0 {
        (keyword, is_safe) = match keyword {
            AlignContentKeyword::Stretch => (AlignContentKeyword::FlexStart, is_safe),
            AlignContentKeyword::SpaceBetween => (AlignContentKeyword::FlexStart, true),
            AlignContentKeyword::SpaceAround | AlignContentKeyword::SpaceEvenly => {
                (AlignContentKeyword::Center, true)
            }
            other => (other, is_safe),
        };
    }

    if free_space <= 0.0 && is_safe {
        keyword = AlignContentKeyword::Start;
    }

    keyword
}

/// Compute alignment offset for a non-reversed (`Row`/`Column`, `NoWrap`) flex line or item.
#[inline]
pub(in crate::taffy_store) fn compute_alignment_offset(
    free_space: f32,
    num_items: usize,
    gap: f32,
    alignment_mode: AlignContentKeyword,
    is_first: bool,
) -> f32 {
    if is_first {
        match alignment_mode {
            AlignContentKeyword::Start
            | AlignContentKeyword::FlexStart
            | AlignContentKeyword::Normal
            | AlignContentKeyword::Stretch
            | AlignContentKeyword::SpaceBetween => 0.0,
            AlignContentKeyword::End | AlignContentKeyword::FlexEnd => free_space,
            AlignContentKeyword::Center => free_space / 2.0,
            AlignContentKeyword::SpaceAround => {
                if free_space >= 0.0 {
                    (free_space / num_items as f32) / 2.0
                } else {
                    free_space / 2.0
                }
            }
            AlignContentKeyword::SpaceEvenly => {
                if free_space >= 0.0 {
                    free_space / (num_items + 1) as f32
                } else {
                    free_space / 2.0
                }
            }
        }
    } else {
        let free_space = free_space.max(0.0);
        gap + match alignment_mode {
            AlignContentKeyword::Start
            | AlignContentKeyword::FlexStart
            | AlignContentKeyword::End
            | AlignContentKeyword::FlexEnd
            | AlignContentKeyword::Center
            | AlignContentKeyword::Normal
            | AlignContentKeyword::Stretch => 0.0,
            AlignContentKeyword::SpaceBetween => free_space / (num_items - 1) as f32,
            AlignContentKeyword::SpaceAround => free_space / num_items as f32,
            AlignContentKeyword::SpaceEvenly => free_space / (num_items + 1) as f32,
        }
    }
}

/// Align a single non-baseline flex item along the cross axis (non-`wrap-reverse`).
#[inline]
pub(super) fn align_item_cross(
    align_self: AlignItems,
    free_space: f32,
    is_column: bool,
    layout_direction: Direction,
) -> f32 {
    let cross_axis_should_reverse = is_column && matches!(layout_direction, Direction::Rtl);
    let align_keyword = if align_self.is_safe() && free_space < 0.0 {
        AlignItemsKeyword::Start
    } else {
        align_self.keyword
    };
    match align_keyword {
        AlignItemsKeyword::Start | AlignItemsKeyword::FlexStart | AlignItemsKeyword::Stretch => {
            if cross_axis_should_reverse {
                free_space
            } else {
                0.0
            }
        }
        AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd => {
            if cross_axis_should_reverse {
                0.0
            } else {
                free_space
            }
        }
        AlignItemsKeyword::Center => free_space / 2.0,
        // Baseline is excluded by the SIMPLE_FLEX_1D predicate; Normal/Self* are resolved on scan.
        AlignItemsKeyword::Baseline
        | AlignItemsKeyword::Normal
        | AlignItemsKeyword::SelfStart
        | AlignItemsKeyword::SelfEnd => {
            if cross_axis_should_reverse {
                free_space
            } else {
                0.0
            }
        }
    }
}

/// Determine the rectangle a child contributes to its parent's scrollable overflow rectangle
/// (exact mirror of `taffy::compute::common::scrollable_overflow::compute_scrollable_overflow_contribution`).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub(in crate::taffy_store) fn compute_scrollable_overflow_contribution(
    location: Point<f32>,
    size: Size<f32>,
    scrollable_overflow_rect: Rect<f32>,
    border: Rect<f32>,
    overflow: Point<Overflow>,
    contain: Contain,
    container: &OverflowContainer,
    margin: Rect<f32>,
) -> Rect<f32> {
    let OverflowContainer {
        parent_is_scroll_container,
        parent_size,
        reversed,
        padding,
    } = *container;
    let scrollable_overflow_rect = Rect {
        left: scrollable_overflow_rect.left + border.left,
        right: scrollable_overflow_rect.right + border.left,
        top: scrollable_overflow_rect.top + border.top,
        bottom: scrollable_overflow_rect.bottom + border.top,
    };
    let is_scroll_container =
        overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let overflow_is_contained = contain.contains_scrollable_overflow();
    let propagates = Point {
        x: !is_scroll_container && !overflow_is_contained && overflow.x == Overflow::Visible,
        y: !is_scroll_container && !overflow_is_contained && overflow.y == Overflow::Visible,
    };
    let end_extent = Size {
        width: if propagates.x {
            size.width.max(scrollable_overflow_rect.right)
        } else {
            size.width
        },
        height: if propagates.y {
            size.height.max(scrollable_overflow_rect.bottom)
        } else {
            size.height
        },
    };
    if end_extent.width <= 0.0 || end_extent.height <= 0.0 {
        return Rect::ZERO;
    }
    let start_extent = Point {
        x: if propagates.x {
            0.0f32.min(scrollable_overflow_rect.left)
        } else {
            0.0
        },
        y: if propagates.y {
            0.0f32.min(scrollable_overflow_rect.top)
        } else {
            0.0
        },
    };
    let contribution = Rect {
        left: location.x + start_extent.x,
        right: location.x + end_extent.width,
        top: location.y + start_extent.y,
        bottom: location.y + end_extent.height,
    };
    let is_wholly_unreachable = (if reversed.x {
        contribution.left >= parent_size.width
    } else {
        contribution.right <= 0.0
    }) || (if reversed.y {
        contribution.top >= parent_size.height
    } else {
        contribution.bottom <= 0.0
    });
    if parent_is_scroll_container && is_wholly_unreachable {
        Rect::ZERO
    } else if parent_is_scroll_container {
        let mut padded = contribution;
        if reversed.x {
            padded.left = padded
                .left
                .min(location.x - (padding.left + margin.left).max(0.0));
        } else {
            padded.right = padded
                .right
                .max(location.x + size.width + (padding.right + margin.right).max(0.0));
        }
        if reversed.y {
            padded.top = padded
                .top
                .min(location.y - (padding.top + margin.top).max(0.0));
        } else {
            padded.bottom = padded
                .bottom
                .max(location.y + size.height + (padding.bottom + margin.bottom).max(0.0));
        }
        padded
    } else {
        contribution
    }
}

/// Pack physical scrollable overflow accumulator (mirroring Taffy 0.17.0).
#[inline]
pub(in crate::taffy_store) fn finalize_scrollable_overflow(
    mut rect: Rect<f32>,
    size: Size<f32>,
    reversed: Point<bool>,
    is_scroll_container: bool,
) -> ScrollableOverflow {
    let size = Size {
        width: size.width.max(0.0),
        height: size.height.max(0.0),
    };
    let reversed = if is_scroll_container {
        if reversed.x {
            rect.right = rect.right.min(size.width);
        } else {
            rect.left = 0.0;
        }
        if reversed.y {
            rect.bottom = rect.bottom.min(size.height);
        } else {
            rect.top = 0.0;
        }
        reversed
    } else {
        Point { x: false, y: false }
    };
    ScrollableOverflow::new(rect, reversed)
}

/// Axis-specific automatic minimum size from `Point<Overflow>` (exact Taffy line 1227 mirror).
#[inline(always)]
pub(super) fn overflow_auto_min_main(overflow: Point<Overflow>, dir: FlexDirection) -> Option<f32> {
    let axis_overflow = if dir.is_row_dir() { overflow.x } else { overflow.y };
    axis_overflow.is_scroll_container().then_some(0.0)
}

/// Pushes a direct out-of-flow list-marker child into `candidates` with the exact static position
/// Taffy 0.17.0's `collect_oof_candidates` computes for a non-reversed `NoWrap` 1D flex container.
pub(super) fn push_flex1d_oof_marker(
    tree: &LayoutView<'_>,
    child: NodeId,
    order: u32,
    c: &Algo1D,
    candidates: &mut OofCandidates,
) {
    use taffy::CoreStyle;
    use taffy::style::FlexboxItemStyle;
    let style = tree.get_flexbox_child_style(child);
    let align_self = resolve_normal_alignment(style.align_self().unwrap_or(c.align_items))
        .resolve_self_relative(style.direction(), c.layout_direction, c.is_column);
    drop(style);
    let dir = c.dir;
    let main_is_rtl = c.is_row && c.layout_direction.is_rtl();
    let cross_is_rtl = !c.is_row && c.layout_direction.is_rtl();
    let main_area = Line {
        start: c.content_box_inset.main_start_val(dir),
        end: c.container_size.main_val(dir) - c.content_box_inset.main_end_val(dir),
    };
    let cross_area = Line {
        start: c.content_box_inset.cross_start_val(dir),
        end: c.container_size.cross_val(dir) - c.content_box_inset.cross_end_val(dir),
    };
    let main_edge = match (c.justify_content.keyword(), main_is_rtl) {
        (AlignContentKeyword::SpaceBetween | AlignContentKeyword::Normal | AlignContentKeyword::Stretch | AlignContentKeyword::FlexStart, false)
        | (AlignContentKeyword::FlexEnd, true)
        | (AlignContentKeyword::Start, false)
        | (AlignContentKeyword::End, true) => AxisStaticEdge::Start,
        (AlignContentKeyword::SpaceEvenly | AlignContentKeyword::SpaceAround | AlignContentKeyword::Center, _) => {
            AxisStaticEdge::Center
        }
        _ => AxisStaticEdge::End,
    };
    let cross_edge_for = |kw: AlignItemsKeyword| match (kw, cross_is_rtl) {
        (AlignItemsKeyword::Start | AlignItemsKeyword::Baseline | AlignItemsKeyword::Stretch | AlignItemsKeyword::FlexStart, false)
        | (AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd, true) => AxisStaticEdge::Start,
        (AlignItemsKeyword::Center, _) => AxisStaticEdge::Center,
        _ => AxisStaticEdge::End,
    };
    let main = AxisStaticPosition {
        area: main_area,
        align: AxisStaticAlign { keyword: main_edge, fallback: AxisStaticEdge::Start, safety: AlignmentSafety::Unsafe },
    };
    let cross = AxisStaticPosition {
        area: cross_area,
        align: AxisStaticAlign {
            keyword: cross_edge_for(align_self.keyword),
            fallback: match align_self.safety {
                AlignmentSafety::Safe => AxisStaticEdge::Start,
                AlignmentSafety::Default | AlignmentSafety::Unsafe => cross_edge_for(align_self.keyword),
            },
            safety: align_self.safety,
        },
    };
    candidates.push(OofCandidate {
        node: child,
        order,
        position: Position::Absolute,
        static_position: if c.is_row { Point { x: main, y: cross } } else { Point { x: cross, y: main } },
    });
}
