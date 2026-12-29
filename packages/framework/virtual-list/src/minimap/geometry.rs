//! Pure sans-IO geometry, 1:1 variable-height scrub mapping, marker coalescing, and keyboard
//! stepping math for [`crate::ScrollMinimap`].

use std::collections::BTreeMap;

use crate::find::VirtualFindMatches;
use crate::layout::{Axis, InlineDirection};

use super::types::{
    MinimapMarker, MinimapMarkerKind, MinimapPosition, MinimapThumbGeometry, ResolvedMinimapMarker,
};

/// Clamps any `f32` to a finite normalized fraction in `0.0..=1.0`.
#[inline]
pub fn sanitize_fraction(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn sanitize_nonneg_f64(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn sanitize_pos_f32(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Computes bounded, proportional [`MinimapThumbGeometry`] guaranteed never to overflow `[0, rail_length]`.
///
/// Handles zero-length rails, non-finite inputs, zero-item / single-item lists, and 100k+ item
/// lists (clamping thumb length to `min_thumb_px.min(rail_length)`).
pub fn compute_thumb_geometry(
    scroll_offset: f64,
    total_extent: f64,
    viewport_main: f32,
    rail_length: f32,
    min_thumb_px: f32,
) -> MinimapThumbGeometry {
    let rail = sanitize_pos_f32(rail_length);
    if rail <= 0.0 {
        return MinimapThumbGeometry::EMPTY;
    }
    let total = sanitize_nonneg_f64(total_extent);
    let vp = f64::from(sanitize_pos_f32(viewport_main));
    let scroll = sanitize_nonneg_f64(scroll_offset);

    if total <= 0.0 || vp <= 0.0 {
        return MinimapThumbGeometry {
            offset_px: 0.0,
            size_px: rail,
            travel_px: 0.0,
            progress: 0.0,
            scrollable: false,
        };
    }

    let max_scroll = (total - vp).max(0.0);
    if max_scroll <= 1e-3 {
        return MinimapThumbGeometry {
            offset_px: 0.0,
            size_px: rail,
            travel_px: 0.0,
            progress: 0.0,
            scrollable: false,
        };
    }

    let progress = (scroll / max_scroll).clamp(0.0, 1.0) as f32;
    let visible_ratio = (vp / total).clamp(0.0, 1.0) as f32;
    let min_thumb = sanitize_pos_f32(min_thumb_px).min(rail);
    let size_px = (rail * visible_ratio).max(min_thumb).min(rail);
    let travel_px = (rail - size_px).max(0.0);
    let offset_px = (progress * travel_px).clamp(0.0, travel_px);

    MinimapThumbGeometry {
        offset_px,
        size_px,
        travel_px,
        progress,
        scrollable: true,
    }
}

/// Outcome of initiating a pointer press on the minimap rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrubStartOutcome {
    /// Press was ignored (non-finite coordinate, zero rail, or non-scrollable content).
    Ignored,
    /// Pointer landed inside the existing thumb; drag begins without jumping scroll position.
    GrabbedThumb {
        /// Current thumb fraction in `0.0..=1.0`.
        fraction: f32,
    },
    /// Pointer landed on the track outside the thumb; jump immediately and continue scrubbing.
    JumpedToTrack {
        /// Target fraction in `0.0..=1.0`.
        fraction: f32,
        /// Target logical scroll offset in pixels.
        target_offset: f64,
    },
}

/// Pure sans-IO 1:1 pointer drag & variable-height scrub state machine.
///
/// Uses monotonic boundary-interpolated mapping so:
/// - For constant `max_scroll`, `offset == fraction * max_scroll` exactly.
/// - When variable-height `SizeModel` estimates refine mid-drag, holding the pointer stationary
///   produces zero jump, moving tracks monotonically without snapping backward, and `0.0` / `1.0`
///   always reach exact `0.0` / `live_max_scroll`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrubDragState {
    active: bool,
    pointer_id: u32,
    grab_offset_px: f32,
    locked_thumb_size_px: f32,
    last_fraction: f32,
    last_scroll_offset: f64,
}

impl ScrubDragState {
    /// Returns `true` while a pointer drag session is active.
    #[inline]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Active pointer identifier, when dragging.
    #[inline]
    pub const fn pointer_id(&self) -> Option<u32> {
        if self.active {
            Some(self.pointer_id)
        } else {
            None
        }
    }

    /// Current locked thumb fraction while dragging (`None` when idle).
    #[inline]
    pub const fn active_fraction(&self) -> Option<f32> {
        if self.active {
            Some(self.last_fraction)
        } else {
            None
        }
    }

    /// Thumb size locked for the duration of the active drag (`None` when idle) so variable-height
    /// estimate refinement cannot shrink the thumb mid-drag and cause stationary jumps or
    /// unreachable rail ends.
    #[inline]
    pub const fn locked_thumb_size_px(&self) -> Option<f32> {
        if self.active && self.locked_thumb_size_px > 0.0 {
            Some(self.locked_thumb_size_px)
        } else {
            None
        }
    }

    /// Starts a drag or click-to-jump at `local_pos_px` (measured from the rail's logical start).
    pub fn begin(
        &mut self,
        pointer_id: u32,
        local_pos_px: f32,
        thumb: MinimapThumbGeometry,
        current_scroll: f64,
        max_scroll: f64,
    ) -> ScrubStartOutcome {
        let max_s = sanitize_nonneg_f64(max_scroll);
        if !local_pos_px.is_finite() || !thumb.scrollable || max_s <= 0.0 || thumb.travel_px <= 0.0
        {
            self.cancel();
            return ScrubStartOutcome::Ignored;
        }
        let cur_s = sanitize_nonneg_f64(current_scroll).min(max_s);
        let thumb_end = thumb.offset_px + thumb.size_px;
        if local_pos_px >= thumb.offset_px && local_pos_px <= thumb_end {
            self.active = true;
            self.pointer_id = pointer_id;
            self.grab_offset_px = (local_pos_px - thumb.offset_px).clamp(0.0, thumb.size_px);
            self.locked_thumb_size_px = thumb.size_px;
            self.last_fraction = thumb.progress;
            self.last_scroll_offset = cur_s;
            ScrubStartOutcome::GrabbedThumb {
                fraction: thumb.progress,
            }
        } else {
            let grab = thumb.size_px * 0.5;
            let desired_start = (local_pos_px - grab).clamp(0.0, thumb.travel_px);
            let fraction = (desired_start / thumb.travel_px).clamp(0.0, 1.0);
            let target_offset = (f64::from(fraction) * max_s).clamp(0.0, max_s);
            self.active = true;
            self.pointer_id = pointer_id;
            self.grab_offset_px = grab;
            self.locked_thumb_size_px = thumb.size_px;
            self.last_fraction = fraction;
            self.last_scroll_offset = target_offset;
            ScrubStartOutcome::JumpedToTrack {
                fraction,
                target_offset,
            }
        }
    }

    /// Processes a pointer move at `local_pos_px`, returning `(next_fraction, next_scroll_offset)`.
    pub fn move_to(
        &mut self,
        pointer_id: u32,
        local_pos_px: f32,
        thumb_size_px: f32,
        rail_length_px: f32,
        live_max_scroll: f64,
    ) -> Option<(f32, f64)> {
        if !self.active || self.pointer_id != pointer_id || !local_pos_px.is_finite() {
            return None;
        }
        let rail = sanitize_pos_f32(rail_length_px);
        let max_s = sanitize_nonneg_f64(live_max_scroll);
        if rail <= 0.0 || max_s <= 0.0 {
            return None;
        }
        let effective_thumb = if self.locked_thumb_size_px > 0.0 {
            self.locked_thumb_size_px
        } else {
            sanitize_pos_f32(thumb_size_px)
        };
        let size = effective_thumb.min(rail);
        let travel = (rail - size).max(0.0);
        if travel <= 0.0 {
            return None;
        }

        let grab = self.grab_offset_px.clamp(0.0, size);
        let desired_start = (local_pos_px - grab).clamp(0.0, travel);
        let next_fraction = (desired_start / travel).clamp(0.0, 1.0);
        let prev_f = self.last_fraction;
        let base_offset = sanitize_nonneg_f64(self.last_scroll_offset).min(max_s);

        let next_offset = if (next_fraction - prev_f).abs() <= 1e-6 {
            base_offset
        } else if next_fraction > prev_f {
            let denom = f64::from(1.0 - prev_f);
            let alpha = if denom > 1e-6 {
                (f64::from(next_fraction - prev_f) / denom).clamp(0.0, 1.0)
            } else {
                1.0
            };
            (base_offset + alpha * (max_s - base_offset)).clamp(0.0, max_s)
        } else {
            let denom = f64::from(prev_f);
            let alpha = if denom > 1e-6 {
                (f64::from(next_fraction) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (alpha * base_offset).clamp(0.0, max_s)
        };

        self.last_fraction = next_fraction;
        self.last_scroll_offset = next_offset;
        Some((next_fraction, next_offset))
    }

    /// Ends or cancels the active drag session cleanly.
    #[inline]
    pub fn cancel(&mut self) {
        self.active = false;
        self.pointer_id = 0;
        self.grab_offset_px = 0.0;
        self.locked_thumb_size_px = 0.0;
    }
}

/// Converts a pointer event's coordinates into `(local_from_start_px, rail_length_px)`.
///
/// Prefers laid-out `rect = (x, y, width, height)` so captured drags outside rail bounds track
/// continuously; falls back to `target_norm_{x,y}` with `fallback_length` before first layout.
#[allow(clippy::too_many_arguments)]
pub fn local_pointer_pos(
    ev_x: f32,
    ev_y: f32,
    norm_x: Option<f32>,
    norm_y: Option<f32>,
    rect: Option<(f32, f32, f32, f32)>,
    axis: Axis,
    direction: InlineDirection,
    fallback_length: f32,
) -> Option<(f32, f32)> {
    let (raw_local, length) = match rect {
        Some((rx, ry, rw, rh)) => match axis {
            Axis::Vertical if rw.is_finite() && rh.is_finite() && rh > 0.0 && ev_y.is_finite() => {
                (ev_y - ry, rh)
            }
            Axis::Horizontal
                if rw.is_finite() && rh.is_finite() && rw > 0.0 && ev_x.is_finite() =>
            {
                (ev_x - rx, rw)
            }
            _ => return None,
        },
        None => {
            let len = sanitize_pos_f32(fallback_length);
            if len <= 0.0 {
                return None;
            }
            match axis {
                Axis::Vertical => {
                    let n = norm_y.filter(|v| v.is_finite())?;
                    (n * len, len)
                }
                Axis::Horizontal => {
                    let n = norm_x.filter(|v| v.is_finite())?;
                    (n * len, len)
                }
            }
        }
    };
    if !raw_local.is_finite() || !length.is_finite() || length <= 0.0 {
        return None;
    }
    let from_start = if axis == Axis::Horizontal && direction == InlineDirection::Rtl {
        length - raw_local
    } else {
        raw_local
    };
    Some((from_start, length))
}

/// Resolves a [`MinimapPosition`] to a clamped normalized fraction in `0.0..=1.0`.
#[inline]
pub fn resolve_marker_fraction(
    position: MinimapPosition,
    item_count: usize,
    resolve_item_fraction: &impl Fn(usize) -> Option<f32>,
) -> f32 {
    match position {
        MinimapPosition::Fraction(f) => sanitize_fraction(f),
        MinimapPosition::ItemIndex(idx) => {
            if let Some(f) = resolve_item_fraction(idx) {
                sanitize_fraction(f)
            } else if item_count > 1 {
                sanitize_fraction((idx.min(item_count - 1) as f32) / ((item_count - 1) as f32))
            } else {
                0.0
            }
        }
    }
}

/// Projects [`VirtualFindMatches`] into [`MinimapMarker`]s (deduplicating per item while always
/// upgrading the item containing `active_index` to [`MinimapMarkerKind::ActiveFindMatch`]).
pub fn markers_from_find_matches(
    matches: &VirtualFindMatches,
    active_index: Option<usize>,
    item_count: usize,
    resolve_item_fraction: impl Fn(usize) -> Option<f32>,
) -> Vec<MinimapMarker> {
    if matches.is_empty() {
        return Vec::new();
    }
    let active_item = active_index.and_then(|i| matches.get(i)).map(|m| m.item_index);
    let mut out = Vec::new();
    let mut prev_item: Option<usize> = None;
    for m in matches.iter() {
        if prev_item == Some(m.item_index) {
            continue;
        }
        prev_item = Some(m.item_index);
        let frac = resolve_marker_fraction(
            MinimapPosition::ItemIndex(m.item_index),
            item_count,
            &resolve_item_fraction,
        );
        let kind = if active_item == Some(m.item_index) {
            MinimapMarkerKind::ActiveFindMatch
        } else {
            MinimapMarkerKind::FindMatch
        };
        out.push(MinimapMarker::at_fraction(frac, kind));
    }
    out
}

/// Projects and coalesces arbitrary markers onto `[0, rail_length]` in at most `max_rendered`
/// deterministic buckets, preserving higher-priority kinds (such as `ActiveFindMatch`).
pub fn coalesce_markers(
    markers: &[MinimapMarker],
    rail_length: f32,
    min_marker_px: f32,
    max_rendered: usize,
    item_count: usize,
    resolve_item_fraction: impl Fn(usize) -> Option<f32>,
) -> Vec<ResolvedMinimapMarker> {
    let rail = sanitize_pos_f32(rail_length);
    if rail <= 0.0 || markers.is_empty() {
        return Vec::new();
    }
    let min_px = sanitize_pos_f32(min_marker_px).max(1.0).min(rail);
    let max_buckets = max_rendered.max(1);
    let natural_buckets = ((rail / min_px).ceil() as usize).clamp(1, max_buckets);

    let mut buckets: BTreeMap<usize, ResolvedMinimapMarker> = BTreeMap::new();
    for marker in markers {
        let frac = resolve_marker_fraction(marker.position, item_count, &resolve_item_fraction);
        let span_frac = sanitize_fraction(marker.span);
        let raw_size = (span_frac * rail).max(min_px).min(rail);
        let max_off = (rail - raw_size).max(0.0);
        let off = (frac * max_off).clamp(0.0, max_off);
        let bucket = ((frac * (natural_buckets as f32)).floor() as usize).min(natural_buckets - 1);

        buckets
            .entry(bucket)
            .and_modify(|existing| {
                existing.density = existing.density.saturating_add(1);
                let start = existing.offset_px.min(off);
                let end = (existing.offset_px + existing.size_px)
                    .max(off + raw_size)
                    .min(rail);
                existing.offset_px = start;
                existing.size_px = (end - start).max(min_px).min(rail - start);
                if marker.kind.priority() > existing.kind.priority() {
                    existing.kind = marker.kind;
                    existing.fraction = frac;
                    if marker.label.is_some() {
                        existing.label.clone_from(&marker.label);
                    }
                } else if existing.label.is_none() && marker.label.is_some() {
                    existing.label.clone_from(&marker.label);
                }
            })
            .or_insert_with(|| ResolvedMinimapMarker {
                bucket_key: bucket as u64,
                offset_px: off,
                size_px: raw_size,
                fraction: frac,
                kind: marker.kind,
                density: 1,
                label: marker.label.clone(),
            });
    }

    buckets.into_values().collect()
}

/// Finds the nearest marker at or before `fraction` (preferring labeled markers, with a small
/// lookahead tolerance for exact clicks on a marker).
pub fn nearest_marker_at_or_before(
    markers: &[MinimapMarker],
    fraction: f32,
    item_count: usize,
    resolve_item_fraction: impl Fn(usize) -> Option<f32>,
) -> Option<MinimapMarker> {
    if markers.is_empty() {
        return None;
    }
    let target = sanitize_fraction(fraction);
    let mut best: Option<(f32, bool, &MinimapMarker)> = None;
    for marker in markers {
        let mf = resolve_marker_fraction(marker.position, item_count, &resolve_item_fraction);
        if mf <= target + 0.005 {
            let has_label = marker.label.is_some();
            let better = match best {
                None => true,
                Some((bf, b_labeled, _)) => {
                    if has_label != b_labeled {
                        has_label
                    } else {
                        mf >= bf
                    }
                }
            };
            if better {
                best = Some((mf, has_label, marker));
            }
        }
    }
    best.map(|(_, _, m)| m.clone())
}

/// Resolves a keyboard navigation key on the minimap rail into a target logical scroll offset.
///
/// Honors horizontal RTL direction (swapping `ArrowLeft` / `ArrowRight` semantics).
#[allow(clippy::too_many_arguments)]
pub fn keyboard_step_offset(
    key: &str,
    current_offset: f64,
    max_scroll: f64,
    viewport_main: f32,
    axis: Axis,
    direction: InlineDirection,
    arrow_frac: f32,
    page_frac: f32,
) -> Option<f64> {
    let max_s = sanitize_nonneg_f64(max_scroll);
    let cur = sanitize_nonneg_f64(current_offset).min(max_s);
    let vp = f64::from(sanitize_pos_f32(viewport_main));
    let a_frac = f64::from(if arrow_frac.is_finite() && arrow_frac > 0.0 {
        arrow_frac
    } else {
        0.15
    });
    let p_frac = f64::from(if page_frac.is_finite() && page_frac > 0.0 {
        page_frac
    } else {
        0.90
    });
    let arrow_step = if vp > 0.0 {
        (vp * a_frac).max(1.0)
    } else {
        (max_s * 0.05).max(1.0)
    };
    let page_step = if vp > 0.0 {
        (vp * p_frac).max(1.0)
    } else {
        (max_s * 0.25).max(1.0)
    };

    let rtl_horiz = axis == Axis::Horizontal && direction == InlineDirection::Rtl;
    let delta = match key {
        "Home" => return Some(0.0),
        "End" => return Some(max_s),
        "PageUp" => -page_step,
        "PageDown" => page_step,
        "ArrowUp" => -arrow_step,
        "ArrowDown" => arrow_step,
        "ArrowLeft" => {
            if rtl_horiz {
                arrow_step
            } else {
                -arrow_step
            }
        }
        "ArrowRight" => {
            if rtl_horiz {
                -arrow_step
            } else {
                arrow_step
            }
        }
        _ => return None,
    };
    Some((cur + delta).clamp(0.0, max_s))
}
