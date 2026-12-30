//! Pluggable, zero-allocation collision detectors with deterministic tie-breaking and RTL-aware
//! directional drop-zone resolution.

use super::geometry::{
    DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropPosition, DropZoneConfig,
};

/// Zero-allocation collision candidate describing one registered item or container drop target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionTarget {
    /// Owning container identifier.
    pub container: DndContainerId,
    /// Target item identifier, or `None` for the container surface itself (empty-lane drop).
    pub item: Option<DndItemId>,
    /// Zero-based index within `container` (`0` for empty container targets).
    pub index: usize,
    /// Measured bounding rectangle in logical surface coordinates.
    pub rect: DndRect,
    /// The part of `rect` that people see. What is scrolled away in a container cannot be hit, and has none.
    pub seen: DndRect,
    /// Layout axis of the owning container.
    pub axis: DndAxis,
    /// Whether the owning container flows right-to-left.
    pub rtl: bool,
    /// Directional drop-zone configuration.
    pub zone: DropZoneConfig,
    /// Deterministic registration order used to break equal-score ties.
    pub order: u32,
}

/// Result returned by a collision detector for the active drag position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CollisionHit {
    /// Matched container identifier.
    pub container: DndContainerId,
    /// Matched item identifier, or `None` when targeting the container itself.
    pub item: Option<DndItemId>,
    /// Zero-based index of the matched item (`0` for empty containers).
    pub index: usize,
    /// Resolved directional drop zone relative to the target.
    pub position: DropPosition,
    /// Bounding rectangle of the matched target.
    pub rect: DndRect,
    /// Detector-specific score (lower is better for distance/area, higher for intersection).
    pub score: f32,
}

/// Built-in zero-allocation collision detection algorithms.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CollisionDetector {
    /// Matches targets containing the pointer (smallest area wins, preferring items over their
    /// enclosing container).
    PointerWithin = 0,
    /// Matches the target whose geometric center is closest to the active center.
    ClosestCenter = 1,
    /// Matches the target with minimum average squared corner distance to the dragged rectangle.
    ClosestCorners = 2,
    /// Matches the target with the greatest overlap ratio against the dragged rectangle.
    RectIntersection = 3,
    /// The item under the pointer. In a gap between the items of a container, the closest one, and in a grid also beside
    /// and below them. The container itself is hit in front of the first item of a list and behind the last. Outside of all
    /// containers, this is the same as [`Self::ClosestCenter`].
    #[default]
    PointerWithinThenClosestCenter = 4,
}

/// Trait implemented by built-in and custom pluggable collision detectors.
pub trait CollisionAlgorithm {
    /// Evaluates `targets` for the active `pointer` and dragged `active_rect`.
    ///
    /// Implementations should perform zero heap allocations and break ties deterministically.
    fn detect(
        &self,
        pointer: DndPoint,
        active_rect: DndRect,
        targets: &[CollisionTarget],
    ) -> Option<CollisionHit>;
}

impl CollisionAlgorithm for CollisionDetector {
    #[inline]
    fn detect(
        &self,
        pointer: DndPoint,
        active_rect: DndRect,
        targets: &[CollisionTarget],
    ) -> Option<CollisionHit> {
        detect_collision(*self, pointer, active_rect, targets)
    }
}

/// Resolves the directional [`DropPosition`] (`Before`, `On`, `After`) for `pointer` inside
/// `rect`, honoring `axis`, right-to-left flow (`rtl`), and `zone` ratios.
#[inline]
pub fn resolve_drop_position(
    pointer: DndPoint,
    rect: DndRect,
    axis: DndAxis,
    rtl: bool,
    zone: DropZoneConfig,
    is_container_surface: bool,
) -> DropPosition {
    if is_container_surface {
        return DropPosition::On;
    }
    if !rect.is_valid() || !pointer.is_finite() {
        return DropPosition::Before;
    }
    let ratio = zone.sanitized_on_ratio();
    if zone.allow_on && ratio >= 1.0 {
        return DropPosition::On;
    }
    let t = match axis {
        DndAxis::Vertical => ((pointer.y - rect.y) / rect.height).clamp(0.0, 1.0),
        DndAxis::Horizontal | DndAxis::Grid => {
            let raw = ((pointer.x - rect.x) / rect.width).clamp(0.0, 1.0);
            if rtl { 1.0 - raw } else { raw }
        }
    };
    if zone.allow_on && ratio > 0.0 {
        let edge = (1.0 - ratio) * 0.5;
        if t < edge {
            DropPosition::Before
        } else if t > 1.0 - edge {
            DropPosition::After
        } else {
            DropPosition::On
        }
    } else if t < 0.5 {
        DropPosition::Before
    } else {
        DropPosition::After
    }
}

#[inline]
fn target_tie_key(t: &CollisionTarget) -> (u8, u32, u64, u64) {
    let kind_rank = if t.item.is_some() { 0 } else { 1 };
    (
        kind_rank,
        t.order,
        t.container.raw(),
        t.item.map_or(0, DndItemId::raw),
    )
}

#[inline]
fn is_better_min(
    score: f32,
    cand: &CollisionTarget,
    best_score: f32,
    best: &CollisionTarget,
) -> bool {
    const EPS: f32 = 1e-4;
    if score + EPS < best_score {
        true
    } else if (score - best_score).abs() <= EPS {
        target_tie_key(cand) < target_tie_key(best)
    } else {
        false
    }
}

#[inline]
fn is_better_max(
    score: f32,
    cand: &CollisionTarget,
    best_score: f32,
    best: &CollisionTarget,
) -> bool {
    const EPS: f32 = 1e-5;
    if score > best_score + EPS {
        true
    } else if (score - best_score).abs() <= EPS {
        target_tie_key(cand) < target_tie_key(best)
    } else {
        false
    }
}

#[inline]
fn make_hit(pointer: DndPoint, target: &CollisionTarget, score: f32) -> CollisionHit {
    let position = resolve_drop_position(
        pointer,
        target.rect,
        target.axis,
        target.rtl,
        target.zone,
        target.item.is_none(),
    );
    CollisionHit {
        container: target.container,
        item: target.item,
        index: target.index,
        position,
        rect: target.rect,
        score,
    }
}

/// Evaluates `detector` over `targets` with zero heap allocations and deterministic tie-breaking.
pub fn detect_collision(
    detector: CollisionDetector,
    pointer: DndPoint,
    active_rect: DndRect,
    targets: &[CollisionTarget],
) -> Option<CollisionHit> {
    if !pointer.is_finite() || targets.is_empty() {
        return None;
    }
    match detector {
        CollisionDetector::PointerWithin => detect_pointer_within(pointer, targets),
        CollisionDetector::ClosestCenter => detect_closest_center(pointer, active_rect, targets),
        CollisionDetector::ClosestCorners => detect_closest_corners(pointer, active_rect, targets),
        CollisionDetector::RectIntersection => {
            detect_rect_intersection(pointer, active_rect, targets)
        }
        CollisionDetector::PointerWithinThenClosestCenter => {
            match detect_pointer_within(pointer, targets) {
                Some(hit) if hit.item.is_none() => {
                    Some(detect_closest_item(pointer, hit.container, targets).unwrap_or(hit))
                }
                None => detect_closest_center(pointer, active_rect, targets),
                hit => hit,
            }
        }
    }
}

fn detect_pointer_within(pointer: DndPoint, targets: &[CollisionTarget]) -> Option<CollisionHit> {
    let mut best: Option<(&CollisionTarget, f32)> = None;
    for cand in targets {
        if !cand.seen.contains(pointer) {
            continue;
        }
        let score = cand.rect.area();
        match best {
            None => best = Some((cand, score)),
            Some((prev, prev_score)) => {
                let cand_is_item = cand.item.is_some();
                let prev_is_item = prev.item.is_some();
                let wins = if cand_is_item != prev_is_item {
                    cand_is_item
                } else {
                    is_better_min(score, cand, prev_score, prev)
                };
                if wins {
                    best = Some((cand, score));
                }
            }
        }
    }
    best.map(|(t, score)| make_hit(pointer, t, score))
}

/// The items of a container that people see.
fn items_of(container: DndContainerId, targets: &[CollisionTarget]) -> impl Iterator<Item = &CollisionTarget> {
    targets.iter().filter(move |cand| cand.container == container && cand.item.is_some() && cand.seen.is_valid())
}

/// The item of a container that is closest to a pointer in a gap between its items. In front of the first item of a list
/// and behind the last, there is none.
fn detect_closest_item(
    pointer: DndPoint,
    container: DndContainerId,
    targets: &[CollisionTarget],
) -> Option<CollisionHit> {
    let axis = items_of(container, targets).next()?.axis;
    let in_list = |at: f32, middle: fn(DndRect) -> f32| {
        let mut has = [false; 2];
        for item in items_of(container, targets) {
            has[0] |= middle(item.seen) <= at;
            has[1] |= middle(item.seen) >= at;
        }
        has == [true; 2]
    };
    // A grid is read row by row. What is lower than others in its row leaves room below it, which is a part of that row, as
    // is the room behind its last item and the gap below it.
    let row = match axis {
        DndAxis::Vertical if !in_list(pointer.y, |rect| rect.center().y) => return None,
        DndAxis::Horizontal if !in_list(pointer.x, |rect| rect.center().x) => return None,
        DndAxis::Vertical | DndAxis::Horizontal => None,
        DndAxis::Grid => {
            let tops = || items_of(container, targets).map(|item| item.rect.y);
            tops().filter(|top| *top <= pointer.y).reduce(f32::max).or_else(|| tops().reduce(f32::min))
        }
    };
    let mut best: Option<(&CollisionTarget, f32)> = None;
    for item in items_of(container, targets) {
        let closest = item.seen.closest_to(pointer);
        let score = match row {
            Some(row) if (item.rect.y - row).abs() > 1.0 => continue,
            Some(_) => (pointer.x - closest.x).abs(),
            None => pointer.distance_sq(closest),
        };
        if best.is_none_or(|(prev, prev_score)| is_better_min(score, item, prev_score, prev)) {
            best = Some((item, score));
        }
    }
    best.map(|(item, score)| make_hit(pointer, item, score))
}

fn detect_closest_center(
    pointer: DndPoint,
    active_rect: DndRect,
    targets: &[CollisionTarget],
) -> Option<CollisionHit> {
    let origin = if active_rect.is_valid() {
        active_rect.center()
    } else {
        pointer
    };
    let mut best: Option<(&CollisionTarget, f32)> = None;
    for cand in targets {
        if !cand.seen.is_valid() {
            continue;
        }
        let dist_sq = origin.distance_sq(cand.seen.center());
        if !dist_sq.is_finite() {
            continue;
        }
        match best {
            None => best = Some((cand, dist_sq)),
            Some((prev, prev_score)) if is_better_min(dist_sq, cand, prev_score, prev) => {
                best = Some((cand, dist_sq));
            }
            _ => {}
        }
    }
    best.map(|(t, score)| make_hit(pointer, t, score))
}

fn detect_closest_corners(
    pointer: DndPoint,
    active_rect: DndRect,
    targets: &[CollisionTarget],
) -> Option<CollisionHit> {
    let active_corners = if active_rect.is_valid() {
        active_rect.corners()
    } else {
        [pointer; 4]
    };
    let mut best: Option<(&CollisionTarget, f32)> = None;
    for cand in targets {
        if !cand.seen.is_valid() {
            continue;
        }
        let tc = cand.seen.corners();
        let sum_sq = active_corners[0].distance_sq(tc[0])
            + active_corners[1].distance_sq(tc[1])
            + active_corners[2].distance_sq(tc[2])
            + active_corners[3].distance_sq(tc[3]);
        let score = sum_sq * 0.25;
        if !score.is_finite() {
            continue;
        }
        match best {
            None => best = Some((cand, score)),
            Some((prev, prev_score)) if is_better_min(score, cand, prev_score, prev) => {
                best = Some((cand, score));
            }
            _ => {}
        }
    }
    best.map(|(t, score)| make_hit(pointer, t, score))
}

fn detect_rect_intersection(
    pointer: DndPoint,
    active_rect: DndRect,
    targets: &[CollisionTarget],
) -> Option<CollisionHit> {
    if !active_rect.is_valid() {
        return detect_pointer_within(pointer, targets);
    }
    let active_area = active_rect.area();
    let mut best: Option<(&CollisionTarget, f32)> = None;
    for cand in targets {
        let inter = active_rect.intersection_area(cand.seen);
        if inter <= 0.0 {
            continue;
        }
        let denom = (active_area + cand.seen.area() - inter).max(1e-4);
        let ratio = inter / denom;
        match best {
            None => best = Some((cand, ratio)),
            Some((prev, prev_score)) => {
                let cand_is_item = cand.item.is_some();
                let prev_is_item = prev.item.is_some();
                let wins = if cand_is_item != prev_is_item && (ratio - prev_score).abs() <= 1e-5 {
                    cand_is_item
                } else {
                    is_better_max(ratio, cand, prev_score, prev)
                };
                if wins {
                    best = Some((cand, ratio));
                }
            }
        }
    }
    best.map(|(t, score)| make_hit(pointer, t, score))
}
