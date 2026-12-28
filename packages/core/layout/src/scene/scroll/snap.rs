//! Zero-allocation item-level scroll-snap target solver shared by [`LaidOutScene`],
//! `nativeview-scroll-physics`, and the `nativeview-runtime` C ABI.

use nativeview_abi::{
    NV_SCROLL_SNAP_PROXIMITY_MAX_PX, NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN,
    NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM,
};
use nativeview_engine::LayoutRect;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, Scroll, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
};

use super::super::style_cascade::{ResponsivePatches, StyleCascade};
use super::engine::ScrollAxis;

const SNAP_EPS: f32 = 0.5;
const TIE_EPS: f32 = 1e-4;
const MAX_CONTENTS_DEPTH: usize = 16;

/// One snap-eligible child span along a single scroll axis (logical pixels, container-relative).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapItemSpan {
    /// Leading edge of this child relative to the scroll container's origin (`0.0`).
    pub start: f32,
    /// Size of this child along the scroll axis (width on X, height on Y).
    pub extent: f32,
    /// Child `scroll-snap-align` (`None` items do not participate).
    pub align: ScrollSnapAlign,
    /// Child `scroll-snap-stop` (`Always` prevents fast flings from skipping past this item).
    pub stop: ScrollSnapStop,
    /// 0-based index of this snap-aligned item within the container.
    pub index: u32,
}

/// Single-axis scroll-snap solver inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisSnapParams {
    /// Current scroll offset at release/settle (logical px).
    pub current_offset: f32,
    /// Velocity-projected natural resting scroll offset (logical px).
    pub projected_offset: f32,
    /// Release velocity along this axis (logical px/s; positive moves toward higher offset).
    pub velocity: f32,
    /// Container visible viewport extent along this axis (logical px).
    pub viewport: f32,
    /// Minimum valid scroll offset (`0.0` in LTR/Y; `-max_scroll` in negative-offset RTL).
    pub min_offset: f32,
    /// Maximum valid scroll offset (`max_scroll` in LTR/Y; `0.0` in negative-offset RTL).
    pub max_offset: f32,
    /// Physical leading `scroll-padding` (`scroll_padding_left` on X, `scroll_padding_top` on Y).
    pub pad_start: f32,
    /// Physical trailing `scroll-padding` (`scroll_padding_right` on X, `scroll_padding_bottom` on Y).
    pub pad_end: f32,
    /// Container snap strictness (`Proximity` vs `Mandatory`).
    pub strictness: ScrollSnapStrictness,
    /// Flips `Start`/`End` alignment when `true` (horizontal axis under `direction: rtl`).
    pub is_rtl: bool,
}

/// Resolved snap landing offset and 0-based snapped item index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedSnapTarget {
    /// Clamped resting scroll offset along this axis (logical px).
    pub offset: f32,
    /// 0-based index among the container's snap-aligned items.
    pub item_index: SnapItemIndex,
}

/// Proximity capture distance in logical pixels derived from the single-source ABI constants.
#[inline]
pub fn scroll_snap_proximity_threshold(snapport_size: f32) -> f32 {
    if !snapport_size.is_finite() || snapport_size <= 0.0 {
        return 0.0;
    }
    let ratio =
        NV_SCROLL_SNAP_PROXIMITY_RATIO_NUM as f32 / NV_SCROLL_SNAP_PROXIMITY_RATIO_DEN as f32;
    let max_px = NV_SCROLL_SNAP_PROXIMITY_MAX_PX as f32;
    (snapport_size * ratio).min(max_px)
}

/// Computes the clamped target scroll offset for a single child item span along one axis.
#[inline]
#[allow(clippy::too_many_arguments)]
pub fn item_snap_offset(
    item_start: f32,
    item_extent: f32,
    align: ScrollSnapAlign,
    viewport: f32,
    min_offset: f32,
    max_offset: f32,
    pad_start: f32,
    pad_end: f32,
    is_rtl: bool,
) -> Option<f32> {
    if align == ScrollSnapAlign::None
        || !item_start.is_finite()
        || !item_extent.is_finite()
        || !viewport.is_finite()
        || viewport <= 0.0
        || !min_offset.is_finite()
        || !max_offset.is_finite()
    {
        return None;
    }
    let ps = if pad_start.is_finite() {
        pad_start.clamp(0.0, viewport)
    } else {
        0.0
    };
    let pe = if pad_end.is_finite() {
        pad_end.clamp(0.0, viewport - ps)
    } else {
        0.0
    };
    let snapport_start = ps;
    let snapport_end = (viewport - pe).max(snapport_start);
    let snapport_size = snapport_end - snapport_start;
    let effective = if is_rtl {
        align.flip_start_end()
    } else {
        align
    };
    let raw = match effective {
        ScrollSnapAlign::None => return None,
        ScrollSnapAlign::Start => item_start - snapport_start,
        ScrollSnapAlign::Center => {
            (item_start + 0.5 * item_extent) - (snapport_start + 0.5 * snapport_size)
        }
        ScrollSnapAlign::End => (item_start + item_extent) - snapport_end,
    };
    if !raw.is_finite() {
        return None;
    }
    let lo = min_offset.min(max_offset);
    let hi = min_offset.max(max_offset);
    Some(raw.clamp(lo, hi))
}

/// Single-pass, zero-allocation item-level snap target solver over any [`SnapItemSpan`] iterator.
///
/// Honors `Start`/`Center`/`End`, RTL inline flipping, `scroll-padding`, `Mandatory`/`Proximity`
/// strictness, and `ScrollSnapStop::Always` fling barriers in `O(N)` time and `O(1)` stack space.
pub fn resolve_axis_snap_iter<I>(params: AxisSnapParams, items: I) -> Option<ResolvedSnapTarget>
where
    I: IntoIterator<Item = SnapItemSpan>,
{
    if !params.viewport.is_finite()
        || params.viewport <= 0.0
        || !params.min_offset.is_finite()
        || !params.max_offset.is_finite()
    {
        return None;
    }
    let lo = params.min_offset.min(params.max_offset);
    let hi = params.min_offset.max(params.max_offset);
    let origin = if params.current_offset.is_finite() {
        params.current_offset.clamp(lo, hi)
    } else {
        lo
    };
    let projected = if params.projected_offset.is_finite() {
        params.projected_offset.clamp(lo, hi)
    } else {
        origin
    };

    let ps = if params.pad_start.is_finite() {
        params.pad_start.clamp(0.0, params.viewport)
    } else {
        0.0
    };
    let pe = if params.pad_end.is_finite() {
        params.pad_end.clamp(0.0, params.viewport - ps)
    } else {
        0.0
    };
    let snapport_size = (params.viewport - ps - pe).max(0.0);

    let moving_forward = projected > origin + SNAP_EPS;
    let moving_backward = projected < origin - SNAP_EPS;

    let mut best_free: Option<(f32, ResolvedSnapTarget)> = None;
    let mut always_barrier: Option<ResolvedSnapTarget> = None;

    for item in items {
        let Some(target) = item_snap_offset(
            item.start,
            item.extent,
            item.align,
            params.viewport,
            lo,
            hi,
            ps,
            pe,
            params.is_rtl,
        ) else {
            continue;
        };

        let dist = (target - projected).abs();
        let better_free = match best_free {
            None => true,
            Some((best_d, best_t)) => {
                dist + TIE_EPS < best_d
                    || ((dist - best_d).abs() <= TIE_EPS && item.index < best_t.item_index.raw())
            }
        };
        if better_free {
            best_free = Some((
                dist,
                ResolvedSnapTarget {
                    offset: target,
                    item_index: SnapItemIndex(item.index),
                },
            ));
        }

        if item.stop == ScrollSnapStop::Always {
            if moving_forward && target > origin + SNAP_EPS && target < projected - SNAP_EPS {
                let closer_to_origin = match always_barrier {
                    None => true,
                    Some(prev) => {
                        target + TIE_EPS < prev.offset
                            || ((target - prev.offset).abs() <= TIE_EPS
                                && item.index < prev.item_index.raw())
                    }
                };
                if closer_to_origin {
                    always_barrier = Some(ResolvedSnapTarget {
                        offset: target,
                        item_index: SnapItemIndex(item.index),
                    });
                }
            } else if moving_backward
                && target < origin - SNAP_EPS
                && target > projected + SNAP_EPS
            {
                let closer_to_origin = match always_barrier {
                    None => true,
                    Some(prev) => {
                        target > prev.offset + TIE_EPS
                            || ((target - prev.offset).abs() <= TIE_EPS
                                && item.index < prev.item_index.raw())
                    }
                };
                if closer_to_origin {
                    always_barrier = Some(ResolvedSnapTarget {
                        offset: target,
                        item_index: SnapItemIndex(item.index),
                    });
                }
            }
        }
    }

    if let Some(barrier) = always_barrier {
        return Some(barrier);
    }

    let (best_dist, chosen) = best_free?;
    if params.strictness == ScrollSnapStrictness::Proximity {
        let threshold = scroll_snap_proximity_threshold(snapport_size);
        if best_dist > threshold {
            return None;
        }
    }
    Some(chosen)
}

/// Slice convenience wrapper over [`resolve_axis_snap_iter`].
#[inline]
pub fn resolve_axis_snap(
    params: AxisSnapParams,
    items: &[SnapItemSpan],
) -> Option<ResolvedSnapTarget> {
    resolve_axis_snap_iter(params, items.iter().copied())
}

/// Typed 0-based snap-aligned item index yielded by [`SceneSnapItemIter`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SnapItemIndex(pub u32);

impl SnapItemIndex {
    /// Returns the raw `u32` item index.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the next saturating item index.
    #[inline(always)]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl From<u32> for SnapItemIndex {
    #[inline(always)]
    fn from(v: u32) -> Self {
        Self(v)
    }
}

/// Zero-allocation iterator over a scroll container's direct box children (flattening
/// `Display::Contents` and skipping `Display::None`) yielding [`SnapItemSpan`] records along `axis`.
pub struct SceneSnapItemIter<'a, FL, R: ResponsivePatches + ?Sized = dyn ResponsivePatches + 'a> {
    store: &'a NodeStore,
    layout_of: FL,
    cascade: StyleCascade<'a, R>,
    origin_x: f32,
    origin_y: f32,
    axis: ScrollAxis,
    stack: [(&'a [NodeId], usize); MAX_CONTENTS_DEPTH],
    depth: usize,
    next_index: SnapItemIndex,
}

impl<'a, FL, R: ResponsivePatches + ?Sized> SceneSnapItemIter<'a, FL, R> {
    /// Creates a stack-only child span iterator rooted at `container_id`.
    #[inline]
    pub fn new(
        store: &'a NodeStore,
        layout_of: FL,
        cascade: StyleCascade<'a, R>,
        container_id: NodeId,
        origin_x: f32,
        origin_y: f32,
        axis: ScrollAxis,
    ) -> Self {
        let mut stack: [(&'a [NodeId], usize); MAX_CONTENTS_DEPTH] = [(&[], 0); MAX_CONTENTS_DEPTH];
        stack[0] = (store.children(container_id), 0);
        Self {
            store,
            layout_of,
            cascade,
            origin_x,
            origin_y,
            axis,
            stack,
            depth: 1,
            next_index: SnapItemIndex(0),
        }
    }
}

impl<FL, R: ResponsivePatches + ?Sized> Iterator for SceneSnapItemIter<'_, FL, R>
where
    FL: Fn(NodeId) -> Option<LayoutRect>,
{
    type Item = SnapItemSpan;

    fn next(&mut self) -> Option<Self::Item> {
        while self.depth > 0 {
            let top = &mut self.stack[self.depth - 1];
            if top.1 >= top.0.len() {
                self.depth -= 1;
                continue;
            }
            let cid = top.0[top.1];
            top.1 += 1;
            if !self.store.is_live(cid) {
                continue;
            }
            match self.cascade.display(self.store, cid) {
                Display::None => continue,
                Display::Contents => {
                    if self.depth < MAX_CONTENTS_DEPTH {
                        self.stack[self.depth] = (self.store.children(cid), 0);
                        self.depth += 1;
                    }
                    continue;
                }
                _ => {}
            }
            let (align, stop) = self.cascade.scroll_snap_item(self.store, cid);
            if align == ScrollSnapAlign::None {
                continue;
            }
            let Some(rect) = (self.layout_of)(cid) else {
                continue;
            };
            let index = self.next_index.raw();
            self.next_index = self.next_index.next();
            let (start, extent) = match self.axis {
                ScrollAxis::X => (rect.x - self.origin_x, rect.width),
                ScrollAxis::Y => (rect.y - self.origin_y, rect.height),
            };
            return Some(SnapItemSpan {
                start,
                extent,
                align,
                stop,
                index,
            });
        }
        None
    }
}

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
    let axis_enabled = match axis {
        ScrollAxis::X => snap_x,
        ScrollAxis::Y => snap_y,
    };
    if !axis_enabled {
        return None;
    }
    let container_rect = layout_of(container_id)?;
    let [pad_t, pad_r, pad_b, pad_l] = snap.padding;
    let (viewport, pad_start, pad_end, axis_rtl, min_offset, max_offset) = match axis {
        ScrollAxis::X => {
            let (lo, hi) = if is_rtl {
                (-max_scroll.max(0.0), 0.0)
            } else {
                (0.0, max_scroll.max(0.0))
            };
            (container_rect.width, pad_l, pad_r, is_rtl, lo, hi)
        }
        ScrollAxis::Y => (
            container_rect.height,
            pad_t,
            pad_b,
            false,
            0.0,
            max_scroll.max(0.0),
        ),
    };
    let iter = SceneSnapItemIter::new(
        store,
        layout_of,
        cascade,
        container_id,
        container_rect.x,
        container_rect.y,
        axis,
    );
    resolve_axis_snap_iter(
        AxisSnapParams {
            current_offset,
            projected_offset,
            velocity,
            viewport,
            min_offset,
            max_offset,
            pad_start,
            pad_end,
            strictness: snap.strictness,
            is_rtl: axis_rtl,
        },
        iter,
    )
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
    let snap = cascade.scroll_snap_container(store, container_id);
    let axis = snap.axis;
    if !axis.is_active() {
        return None;
    }
    let container_rect = layout_of(container_id)?;
    let [pad_t, pad_r, pad_b, pad_l] = snap.padding;
    let resolve_mandatory = |ax: ScrollAxis| -> Option<(f32, u32)> {
        let (cur, viewport, ps, pe, ax_rtl, lo, hi) = match ax {
            ScrollAxis::X => {
                let (lo, hi) = if is_rtl {
                    (-max_x.max(0.0), 0.0)
                } else {
                    (0.0, max_x.max(0.0))
                };
                (offset_x, container_rect.width, pad_l, pad_r, is_rtl, lo, hi)
            }
            ScrollAxis::Y => (
                offset_y,
                container_rect.height,
                pad_t,
                pad_b,
                false,
                0.0,
                max_y.max(0.0),
            ),
        };
        let iter = SceneSnapItemIter::new(
            store,
            layout_of,
            cascade,
            container_id,
            container_rect.x,
            container_rect.y,
            ax,
        );
        let res = resolve_axis_snap_iter(
            AxisSnapParams {
                current_offset: cur,
                projected_offset: cur,
                velocity: 0.0,
                viewport,
                min_offset: lo,
                max_offset: hi,
                pad_start: ps,
                pad_end: pe,
                strictness: ScrollSnapStrictness::Mandatory,
                is_rtl: ax_rtl,
            },
            iter,
        )?;
        Some(((res.offset - cur).abs(), res.item_index.raw()))
    };

    match axis {
        ScrollSnapAxis::None => None,
        ScrollSnapAxis::X => resolve_mandatory(ScrollAxis::X).map(|(_, i)| i),
        ScrollSnapAxis::Y => resolve_mandatory(ScrollAxis::Y).map(|(_, i)| i),
        ScrollSnapAxis::Both => match (
            resolve_mandatory(ScrollAxis::X),
            resolve_mandatory(ScrollAxis::Y),
        ) {
            (Some((dx, ix)), Some((dy, iy))) => Some(if dx <= dy { ix } else { iy }),
            (Some((_, ix)), None) => Some(ix),
            (None, Some((_, iy))) => Some(iy),
            (None, None) => None,
        },
    }
}
