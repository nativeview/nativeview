//! Shared `@container` query-container scope management and `AxisTrackFrame` coordinate
//! helpers used by both subgrid expansion/positioning and out-of-flow static-position resolution.

use nativeview_tables::tables::ContainerType;
use taffy::geometry::{Line, Rect, Size};
use taffy::tree::NodeId;

use super::super::container::scope::{
    ActiveContainer, ContainerRecord, PaddingBorder, container_name_key_of,
};

use super::super::view::LayoutView;
use super::types::{AxisTrackFrame, OzPlacement, SubTrack};

/// Saved `@container` state popped when leaving a subgrid container scope.
pub(super) struct SubgridContainerGuard {
    saved_active: Option<ActiveContainer>,
    saved_record: Option<Option<ContainerRecord>>,
    node: nativeview_store::NodeId,
}

/// Enters `@container` / anchor-fallback scope for a subgrid container (mirroring
/// `taffy_store/container/layout.rs:228-311`). When `speculative` is true, any prior
/// `ContainerRecord` is saved and restored on [`leave_subgrid_container_scope`].
pub(super) fn enter_subgrid_container_scope(
    tree: &mut LayoutView<'_>,
    node: NodeId,
    container_type: ContainerType,
    border_box: Size<f32>,
    pb: Size<f32>,
    has_children: bool,
    speculative: bool,
) -> SubgridContainerGuard {
    let id = tree.id_of(node);
    let mut saved_active = None;
    let mut saved_record = None;

    if container_type != ContainerType::Normal {
        let padding_border = PaddingBorder {
            x: pb.width,
            y: pb.height,
        };
        let enclosing = tree.scope_for(id);
        let name_key = container_name_key_of(tree.store, id);
        let cw = (border_box.width - pb.width).max(0.0);
        let ch = if container_type == ContainerType::Size {
            (border_box.height - pb.height).max(0.0)
        } else {
            0.0
        };
        let mut inner = enclosing.nested(
            id,
            container_type,
            border_box.width,
            border_box.height,
            padding_border,
            name_key,
        );
        if tree.has_anchor_fallbacks
            && let Some(fb) = tree.anchor_fallbacks.and_then(|f| f.get(id))
        {
            inner = inner.with_anchored_fallback(Some(fb));
        }
        if speculative {
            saved_record = Some(tree.container_records.get(id));
        }
        tree.container_records.set(
            id,
            ContainerRecord {
                inner,
                padding_border,
                self_type: container_type,
                self_size: (cw, ch),
                name_key,
                parent_container: enclosing.nearest,
            },
        );
        if has_children {
            let entered = tree.active_container.entering(id, inner);
            saved_active = Some(core::mem::replace(&mut tree.active_container, entered));
        }
    } else {
        if !speculative {
            tree.container_records.clear_slot(id.index());
        }
        if tree.has_anchor_fallbacks
            && has_children
            && let Some(fb) = tree.anchor_fallbacks.and_then(|f| f.get(id))
        {
            let inner = tree.scope_for(id).with_anchored_fallback(Some(fb));
            let entered = tree.active_container.entering(id, inner);
            saved_active = Some(core::mem::replace(&mut tree.active_container, entered));
        }
    }

    SubgridContainerGuard {
        saved_active,
        saved_record,
        node: id,
    }
}

/// Restores the enclosing `@container` scope pushed by [`enter_subgrid_container_scope`].
pub(super) fn leave_subgrid_container_scope(tree: &mut LayoutView<'_>, guard: SubgridContainerGuard) {
    if let Some(prev) = guard.saved_active {
        tree.active_container = prev;
    }
    if let Some(prev_rec) = guard.saved_record {
        match prev_rec {
            Some(r) => tree.container_records.set(guard.node, r),
            None => tree.container_records.clear_slot(guard.node.index()),
        }
    }
}

#[inline]
pub(super) fn apply_axis_insets(
    line: Line<f32>,
    extra_start: f32,
    extra_end: f32,
    reversed: bool,
) -> Line<f32> {
    if reversed {
        let end = line.end - extra_start;
        let start = (line.start + extra_end).min(end);
        Line { start, end }
    } else {
        let start = line.start + extra_start;
        let end = (line.end - extra_end).max(start);
        Line { start, end }
    }
}

/// Resolves an in-flow item's physical `[start, end]` interval on one axis from `frame`.
#[inline]
pub(super) fn resolve_frame_interval(
    all_tracks: &[SubTrack],
    frame: &AxisTrackFrame,
    local_span: Line<i16>,
) -> Line<f32> {
    let tracks = &all_tracks[frame.tracks_range()];
    if tracks.is_empty() {
        return Line { start: 0.0, end: 0.0 };
    }
    let last = tracks.len().saturating_sub(1);
    let (s, e) = if frame.is_subgridded {
        (
            frame.counts.oz_to_track_vec_index(frame.root_oz_start + local_span.start),
            frame.counts.oz_to_track_vec_index(frame.root_oz_start + local_span.end),
        )
    } else {
        (
            frame.counts.oz_to_track_vec_index(local_span.start),
            frame.counts.oz_to_track_vec_index(local_span.end),
        )
    };
    let origin = if frame.is_subgridded { frame.owner_origin } else { 0.0 };
    let (raw_start, raw_end) = if frame.reversed {
        (
            tracks[e.saturating_sub(1).min(last)].offset - origin,
            tracks[s.min(last)].offset - origin,
        )
    } else {
        (
            tracks.get(s + 1).unwrap_or(&tracks[s.min(last)]).offset - origin,
            tracks[e.min(last)].offset - origin,
        )
    };
    if !frame.is_subgridded {
        return Line { start: raw_start, end: raw_end };
    }
    let ex_s = if local_span.start == 0 {
        frame.outer_start_inset
    } else {
        frame.half_gap_diff
    };
    let ex_e = if local_span.end == frame.adopted_count as i16 {
        frame.outer_end_inset
    } else {
        frame.half_gap_diff
    };
    apply_axis_insets(Line { start: raw_start, end: raw_end }, ex_s, ex_e, frame.reversed)
}

#[inline]
fn resolve_oof_oz_lines(p: Line<OzPlacement>) -> Line<Option<i16>> {
    match (p.start, p.end) {
        (OzPlacement::Line(s), OzPlacement::Line(e)) => {
            if s > e {
                Line { start: Some(e), end: Some(s) }
            } else {
                Line { start: Some(s), end: Some(e) }
            }
        }
        (OzPlacement::Line(s), OzPlacement::Span(n)) => Line {
            start: Some(s),
            end: Some(s.saturating_add(n as i16)),
        },
        (OzPlacement::Span(n), OzPlacement::Line(e)) => Line {
            start: Some(e.saturating_sub(n as i16)),
            end: Some(e),
        },
        (OzPlacement::Line(s), OzPlacement::Auto) => Line { start: Some(s), end: None },
        (OzPlacement::Auto, OzPlacement::Line(e)) => Line { start: None, end: Some(e) },
        _ => Line { start: None, end: None },
    }
}

/// Resolves an out-of-flow child's static-position interval on one axis against `frame`, falling
/// back to `padding_box_edges` for `auto` / out-of-range lines (CSS Grid §9).
pub(super) fn resolve_oof_axis_interval(
    all_tracks: &[SubTrack],
    frame: &AxisTrackFrame,
    placement: Line<OzPlacement>,
    padding_box_edges: Line<f32>,
) -> Line<f32> {
    let tracks = &all_tracks[frame.tracks_range()];
    if tracks.is_empty() {
        return padding_box_edges;
    }
    let last = tracks.len().saturating_sub(1);
    let oz_lines = resolve_oof_oz_lines(placement);
    let origin = if frame.is_subgridded { frame.owner_origin } else { 0.0 };

    let to_idx = |oz: i16| -> Option<(usize, i16)> {
        if frame.is_subgridded {
            if oz < 0 || oz > frame.adopted_count as i16 {
                return None;
            }
            let root_oz = frame.root_oz_start + oz;
            if root_oz < frame.counts.implicit_start_line()
                || root_oz > frame.counts.implicit_end_line()
            {
                return None;
            }
            Some((frame.counts.oz_to_track_vec_index(root_oz).min(last), oz))
        } else {
            if oz < frame.counts.implicit_start_line() || oz > frame.counts.implicit_end_line() {
                return None;
            }
            Some((frame.counts.oz_to_track_vec_index(oz).min(last), oz))
        }
    };

    let start_pos = oz_lines.start.and_then(to_idx).map(|(idx, local_oz)| {
        let raw = if frame.reversed {
            tracks[idx].offset - origin
        } else {
            tracks.get(idx + 1).unwrap_or(&tracks[idx]).offset - origin
        };
        if !frame.is_subgridded {
            return raw;
        }
        let ex = if local_oz == 0 {
            frame.outer_start_inset
        } else {
            frame.half_gap_diff
        };
        if frame.reversed { raw - ex } else { raw + ex }
    });

    let end_pos = oz_lines.end.and_then(to_idx).map(|(idx, local_oz)| {
        let raw = if frame.reversed {
            if idx == 0 {
                tracks[0].offset - origin
            } else {
                tracks[idx - 1].offset - origin
            }
        } else if idx == 0 {
            tracks.get(1).unwrap_or(&tracks[0]).offset - origin
        } else {
            tracks[idx].offset - origin
        };
        if !frame.is_subgridded {
            return raw;
        }
        let ex = if local_oz == frame.adopted_count as i16 {
            frame.outer_end_inset
        } else {
            frame.half_gap_diff
        };
        if frame.reversed { raw + ex } else { raw - ex }
    });

    if frame.reversed {
        let right = start_pos.unwrap_or(padding_box_edges.end);
        let left = end_pos.unwrap_or(padding_box_edges.start).min(right);
        Line { start: left, end: right }
    } else {
        let left = start_pos.unwrap_or(padding_box_edges.start);
        let right = end_pos.unwrap_or(padding_box_edges.end).max(left);
        Line { start: left, end: right }
    }
}

/// Resolves an out-of-flow child's static-position rectangle from `col_frame` and `row_frame`.
pub(super) fn resolve_oof_grid_area(
    all_tracks: &[SubTrack],
    col_frame: &AxisTrackFrame,
    row_frame: &AxisTrackFrame,
    col_placement: Line<OzPlacement>,
    row_placement: Line<OzPlacement>,
    padding_box: Rect<f32>,
) -> Rect<f32> {
    let h = resolve_oof_axis_interval(
        all_tracks,
        col_frame,
        col_placement,
        Line { start: padding_box.left, end: padding_box.right },
    );
    let v = resolve_oof_axis_interval(
        all_tracks,
        row_frame,
        row_placement,
        Line { start: padding_box.top, end: padding_box.bottom },
    );
    Rect {
        left: h.start,
        right: h.end,
        top: v.start,
        bottom: v.end,
    }
}
