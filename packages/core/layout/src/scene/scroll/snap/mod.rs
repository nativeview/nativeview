//! Zero-allocation item-level scroll snap, shared by [`crate::LaidOutScene`] and
//! `nativeview-scroll-physics`: [`items`] says which nodes a container snaps to, [`solver`] where it
//! comes to rest among them, and [`conformance`] holds the cases that the native hosts run.

use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Scroll, ScrollSnapAxis, ScrollSnapStrictness};

use super::super::style_cascade::{ResponsivePatches, StyleCascade};
use super::engine::ScrollAxis;

pub mod conformance;
mod items;
mod solver;

pub use items::for_each_snap_item;
pub use solver::{
    AxisSnapParams, AxisSnapSolver, ResolvedSnapTarget, SnapItemIndex, SnapItemSpan,
    item_snap_offset, resolve_axis_snap, resolve_axis_snap_iter, scroll_snap_proximity_threshold,
};

/// Resolved container-level scroll-snap settings through the full style cascade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSnapContainer {
    /// Cascaded `scroll-snap-type` axis (`None`, `X`, `Y`, `Both`).
    pub axis: ScrollSnapAxis,
    /// Cascaded `scroll-snap-type` strictness (`Proximity`, `Mandatory`).
    pub strictness: ScrollSnapStrictness,
    /// Cascaded `[top, right, bottom, left]` `scroll-padding` insets in logical pixels.
    pub padding: [f32; 4],
}

impl ResolvedSnapContainer {
    /// Solver inputs along `axis` for a container with box `rect` that can scroll by `max_scroll`
    /// and rests at `offset`. In RTL, horizontal offsets go from `-max_scroll` to `0`.
    fn params(&self, axis: ScrollAxis, rect: LayoutRect, is_rtl: bool, max_scroll: f32, offset: f32) -> AxisSnapParams {
        let [top, right, bottom, left] = self.padding;
        let (viewport, pad_start, pad_end, is_rtl) = match axis {
            ScrollAxis::X => (rect.width, left, right, is_rtl),
            ScrollAxis::Y => (rect.height, top, bottom, false),
        };
        let max_scroll = max_scroll.max(0.0);
        AxisSnapParams {
            current_offset: offset,
            projected_offset: offset,
            velocity: 0.0,
            viewport,
            min_offset: if is_rtl { -max_scroll } else { 0.0 },
            max_offset: if is_rtl { 0.0 } else { max_scroll },
            pad_start,
            pad_end,
            strictness: self.strictness,
            is_rtl,
        }
    }
}

impl<R: ResponsivePatches + ?Sized> StyleCascade<'_, R> {
    /// Resolves container-level `(scroll_snap_axis, scroll_snap_strictness, scroll_padding)` for
    /// `id` in one `base -> @media -> @container -> state` cascade visit (zero allocations),
    /// honoring responsive/state overrides even when `id` has no base `Scroll` row.
    #[inline]
    pub fn scroll_snap_container(&self, store: &NodeStore, id: NodeId) -> ResolvedSnapContainer {
        let (mut axis, mut strictness, mut pt, mut pr, mut pb, mut pl) =
            match store.try_row::<Scroll>(id) {
                Some(sc) => (
                    sc.scroll_snap_axis(),
                    sc.scroll_snap_strictness(),
                    sc.scroll_padding_top(),
                    sc.scroll_padding_right(),
                    sc.scroll_padding_bottom(),
                    sc.scroll_padding_left(),
                ),
                None => (ScrollSnapAxis::None, ScrollSnapStrictness::Proximity, 0, 0, 0, 0),
            };
        self.visit(store, id, |_, pv| {
            if let Some(a) = pv.get_prop(Scroll::SCROLL_SNAP_AXIS) { axis = a; }
            if let Some(s) = pv.get_prop(Scroll::SCROLL_SNAP_STRICTNESS) { strictness = s; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_TOP) { pt = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_RIGHT) { pr = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_BOTTOM) { pb = v; }
            if let Some(v) = pv.get_prop(Scroll::SCROLL_PADDING_LEFT) { pl = v; }
        });
        ResolvedSnapContainer {
            axis,
            strictness,
            padding: [f32::from(pt), f32::from(pr), f32::from(pb), f32::from(pl)],
        }
    }
}

/// Feeds every laid-out snap item of `container` (with box `rect`) to the solver of each axis, in
/// one walk.
fn solve<const N: usize, R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    cascade: StyleCascade<'_, R>,
    container: NodeId,
    rect: LayoutRect,
    axes: [(ScrollAxis, AxisSnapParams); N],
) -> [Option<ResolvedSnapTarget>; N] {
    let mut solvers = axes.map(|(axis, params)| (axis, AxisSnapSolver::new(params)));
    let mut index = 0;
    for_each_snap_item(store, cascade, container, &mut |id, align, stop| {
        let Some(item) = layout_of(id) else {
            return;
        };
        for (axis, solver) in &mut solvers {
            let (start, extent) = match axis {
                ScrollAxis::X => (item.x - rect.x, item.width),
                ScrollAxis::Y => (item.y - rect.y, item.height),
            };
            if let Some(solver) = solver {
                solver.push(SnapItemSpan { start, extent, align, stop, index });
            }
        }
        index += 1;
    });
    solvers.map(|(_, solver)| solver?.finish())
}

/// Resolves the item-level scroll-snap target for `container_id` along `axis` directly from
/// `NodeStore`, `cascade`, and laid-out box rectangles with **zero heap allocations**.
#[allow(clippy::too_many_arguments)]
pub fn resolve_scene_axis_snap<R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect>,
    cascade: StyleCascade<'_, R>,
    is_rtl: bool,
    container_id: NodeId,
    axis: ScrollAxis,
    current_offset: f32,
    projected_offset: f32,
    velocity: f32,
    max_scroll: f32,
) -> Option<ResolvedSnapTarget> {
    let snap = cascade.scroll_snap_container(store, container_id);
    let (snap_x, snap_y) = snap.axis.axes();
    let snaps = match axis {
        ScrollAxis::X => snap_x,
        ScrollAxis::Y => snap_y,
    };
    if !snaps {
        return None;
    }
    let rect = layout_of(container_id)?;
    let at_rest = snap.params(axis, rect, is_rtl, max_scroll, current_offset);
    let params = AxisSnapParams { projected_offset, velocity, ..at_rest };
    let [target] = solve(store, layout_of, cascade, container_id, rect, [(axis, params)]);
    target
}

/// Resolves the 0-based active snapped item index at resting scroll offset `(offset_x, offset_y)`.
///
/// Uses the primary active snap axis (`X` for `SnapAxis::X`, `Y` for `SnapAxis::Y`, or the axis
/// with the smaller snap distance for `SnapAxis::Both`). Returns `None` when the container does
/// not have item-level scroll snapping or has no snap-aligned items.
#[allow(clippy::too_many_arguments)]
pub fn resolve_scene_active_snap_index<R: ResponsivePatches + ?Sized>(
    store: &NodeStore,
    layout_of: impl Fn(NodeId) -> Option<LayoutRect> + Copy,
    cascade: StyleCascade<'_, R>,
    is_rtl: bool,
    container_id: NodeId,
    offset_x: f32,
    offset_y: f32,
    max_x: f32,
    max_y: f32,
) -> Option<u32> {
    let mut snap = cascade.scroll_snap_container(store, container_id);
    if !snap.axis.is_active() {
        return None;
    }
    // The nearest item is the active one, also when it is too far away to snap to.
    snap.strictness = ScrollSnapStrictness::Mandatory;
    let rect = layout_of(container_id)?;
    let x = (ScrollAxis::X, snap.params(ScrollAxis::X, rect, is_rtl, max_x, offset_x));
    let y = (ScrollAxis::Y, snap.params(ScrollAxis::Y, rect, is_rtl, max_y, offset_y));
    let [on_x, on_y] = solve(store, layout_of, cascade, container_id, rect, [x, y]);
    let (snap_x, snap_y) = snap.axis.axes();
    let distance = |target: ResolvedSnapTarget, offset: f32| (target.offset - offset).abs();
    let target = match (on_x.filter(|_| snap_x), on_y.filter(|_| snap_y)) {
        (Some(x), Some(y)) if distance(y, offset_y) < distance(x, offset_x) => y,
        (Some(x), _) => x,
        (None, y) => y?,
    };
    Some(target.item_index.raw())
}
