//! O(1) per-container [`ScrollPhysics`] override resolution, `Scroll::paging` fallback, and
//! ancestor-walk helpers shared by [`crate::pool`].

use nativeview_layout::{MAX_TREE_DEPTH, ScrollAxis, ScrollBoundsLookup};
use nativeview_physics::{
    DEFAULT_SMOOTH_WHEEL_EPS, DecaySpec, DecelerationPerMs, RubberBandSpec, SmoothWheelSpec,
    SpringSpec,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{OverscrollBehavior, Scroll};

use crate::axis::{ActiveScrollAxis, AxisPhase};
use crate::behavior::{
    FixedExtentSnap, PageSnap, ScrollBehavior, SnapPhysics, SnapQuery, SpringReturn,
};
use crate::table::{ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode};

#[inline]
pub(crate) fn is_in_ancestor_chain(
    store: &NodeStore,
    bounds: &dyn ScrollBoundsLookup,
    start: NodeId,
    target: NodeId,
) -> bool {
    let mut cur = Some(start);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(id) = cur else {
            return false;
        };
        if id == target {
            return true;
        }
        if bounds.is_top_layer_boundary(id) {
            return false;
        }
        cur = store.parent(id).filter(|&p| p != id);
    }
    false
}

#[inline]
pub(crate) fn resolve_bounce(
    behavior: &impl ScrollBehavior,
    store: &NodeStore,
    node: NodeId,
    bounce_requested: bool,
    ob: OverscrollBehavior,
) -> Option<RubberBandSpec> {
    if ob == OverscrollBehavior::None {
        return None;
    }
    let mode = store
        .try_row::<ScrollPhysics>(node)
        .map_or(ScrollBoundaryMode::Inherit, |p| p.boundary());
    match mode {
        ScrollBoundaryMode::Clamp => None,
        ScrollBoundaryMode::Bounce => {
            Some(behavior.rubber_band_spec().unwrap_or(RubberBandSpec::APPLE))
        }
        ScrollBoundaryMode::Inherit => {
            let spec = behavior.rubber_band_spec()?;
            if behavior.bounce_by_default() || bounce_requested {
                Some(spec)
            } else {
                None
            }
        }
    }
}

#[inline]
pub(crate) fn resolve_decay(
    behavior: &impl ScrollBehavior,
    store: &NodeStore,
    node: NodeId,
) -> Option<DecaySpec> {
    if let Some(d) = store
        .try_row::<ScrollPhysics>(node)
        .map(|p| p.deceleration_per_ms().0)
        .filter(|&d| d.is_finite() && d > 0.0 && d < 1.0)
    {
        let mut spec = behavior.decay_spec().unwrap_or_default();
        spec.deceleration_per_ms = DecelerationPerMs(d);
        Some(spec)
    } else {
        behavior.decay_spec()
    }
}

#[inline]
pub(crate) fn resolve_spring(
    behavior: &impl ScrollBehavior,
    store: &NodeStore,
    node: NodeId,
) -> SpringSpec {
    if let Some(omega) = store
        .try_row::<ScrollPhysics>(node)
        .map(|p| p.spring_omega())
        .filter(|&w| w.is_finite() && w > 0.0)
    {
        SpringReturn::from_omega(omega).0
    } else {
        behavior.return_spring()
    }
}

#[inline]
pub(crate) fn resolve_smooth_wheel(
    behavior: &impl ScrollBehavior,
    store: &NodeStore,
    node: NodeId,
    reduced_motion: bool,
) -> Option<SmoothWheelSpec> {
    if reduced_motion {
        return None;
    }
    if let Some(tau) = store
        .try_row::<ScrollPhysics>(node)
        .map(|p| p.wheel_smooth_tau())
        .filter(|&t| t.is_finite() && t >= 0.0)
    {
        if tau == 0.0 {
            None
        } else {
            Some(SmoothWheelSpec::new(tau, DEFAULT_SMOOTH_WHEEL_EPS))
        }
    } else {
        behavior.smooth_wheel_spec()
    }
}

#[inline]
fn snap_in_axis_space(
    is_rtl_x: bool,
    query: SnapQuery,
    resolve: impl FnOnce(SnapQuery) -> Option<f32>,
) -> Option<f32> {
    if is_rtl_x {
        let norm = SnapQuery {
            position: -query.position,
            velocity: -query.velocity,
            projected_position: -query.projected_position,
            viewport: query.viewport,
            max_offset: query.max_offset,
        };
        resolve(norm).map(|t| -t)
    } else {
        resolve(query)
    }
}

#[inline]
pub(crate) fn resolve_snap_target(
    behavior: &impl ScrollBehavior,
    store: &NodeStore,
    bounds: &dyn ScrollBoundsLookup,
    node: NodeId,
    axis: ScrollAxis,
    query: SnapQuery,
) -> Option<f32> {
    let is_rtl_x = axis == ScrollAxis::X && bounds.is_rtl(store, node);
    let ov = store.try_row::<ScrollPhysics>(node);
    match ov.map_or(ScrollSnapMode::Inherit, |p| p.snap_mode()) {
        ScrollSnapMode::None => None,
        ScrollSnapMode::Page => snap_in_axis_space(is_rtl_x, query, |q| PageSnap.snap_target(q)),
        ScrollSnapMode::FixedExtent => {
            let ext = ov.map_or(0.0, |p| p.snap_extent());
            let item_extent = if ext.is_finite() && ext > 0.0 {
                ext
            } else {
                query.viewport
            };
            snap_in_axis_space(is_rtl_x, query, |q| {
                FixedExtentSnap::new(item_extent, 0.0).snap_target(q)
            })
        }
        ScrollSnapMode::Inherit => {
            if let Some(sc) = store.try_row::<Scroll>(node) {
                let (snap_x, snap_y) = sc.scroll_snap_axis().axes();
                let item_snap_active = match axis {
                    ScrollAxis::X => snap_x,
                    ScrollAxis::Y => snap_y,
                };
                if item_snap_active {
                    return bounds
                        .resolve_item_snap(
                            store,
                            node,
                            axis,
                            query.position,
                            query.projected_position,
                            query.velocity,
                        )
                        .map(|r| r.offset);
                }
                if sc.paging() {
                    return snap_in_axis_space(is_rtl_x, query, |q| PageSnap.snap_target(q));
                }
            }
            snap_in_axis_space(is_rtl_x, query, |q| behavior.snap_target(q))
        }
    }
}

#[inline]
pub(crate) fn reconcile_axis(
    axis: &mut ActiveScrollAxis,
    new_pos: f32,
    max: f32,
    anchor_delta: f32,
) {
    axis.max = max.max(0.0);
    let start_pos_is_content_offset = matches!(axis.phase, AxisPhase::Momentum | AxisPhase::Snap);
    if anchor_delta.abs() > 1e-4 {
        axis.pos = (axis.pos + anchor_delta).clamp(0.0, axis.max);
        axis.drag_start_pos = (axis.drag_start_pos + anchor_delta).clamp(0.0, axis.max);
        if start_pos_is_content_offset {
            axis.start_pos = (axis.start_pos + anchor_delta).clamp(0.0, axis.max);
        }
        axis.target = (axis.target + anchor_delta).clamp(0.0, axis.max);
    } else {
        axis.pos = new_pos.clamp(0.0, axis.max);
        axis.drag_start_pos = axis.drag_start_pos.clamp(0.0, axis.max);
        if start_pos_is_content_offset {
            axis.start_pos = axis.start_pos.clamp(0.0, axis.max);
        }
        axis.target = axis.target.clamp(0.0, axis.max);
    }
}
