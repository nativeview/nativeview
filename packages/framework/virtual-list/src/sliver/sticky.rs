//! Zero-allocation O(log H + depth) sticky header resolution for [`super::SliverCoordinator`].

use crate::estimator::ItemKey;
use crate::px::{Px16, Px16Sum};
use crate::sliver::types::SliverStickyPlacement;
use crate::sticky::StickyMode;

/// Compact metadata describing one sticky header sliver for collision/stacking resolution.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StickySliverMeta {
    pub sliver_index: usize,
    pub sliver_key: ItemKey,
    pub extent_px16: Px16,
    pub mode: StickyMode,
    pub level: u8,
    pub section_sliver_count: Option<usize>,
}

const MAX_STACK_LEVELS: usize = 16;

/// Resolves active pinned sticky headers in O(log H + depth) with zero heap allocations.
pub(crate) fn resolve_sliver_sticky_headers<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    coordinator_mode: StickyMode,
    sliver_count: usize,
    scroll_offset_px16: Px16Sum,
    sliver_offset: FOff,
    sliver_end: FEnd,
    out: &mut Vec<SliverStickyPlacement>,
) where
    FOff: Fn(usize) -> Px16Sum,
    FEnd: Fn(usize) -> Px16Sum,
{
    out.clear();
    if sticky_metas.is_empty() || sliver_count == 0 {
        return;
    }

    let Some(mut anchor_pos) =
        last_sticky_at_or_before(sticky_metas, scroll_offset_px16, &sliver_offset)
    else {
        return;
    };

    // Determine whether we are in flat multi-header stack mode (all level 0 + Stack mode)
    // or hierarchical leveled/push mode.
    let any_nested_level = sticky_metas.iter().any(|m| m.level > 0);
    let anchor_meta = sticky_metas[anchor_pos];
    let flat_stack_cap = if !any_nested_level {
        match (anchor_meta.mode, coordinator_mode) {
            (StickyMode::Stack { max_depth }, _) | (_, StickyMode::Stack { max_depth }) => {
                Some(max_depth.max(1) as usize)
            }
            _ => None,
        }
    } else {
        None
    };

    if let Some(cap) = flat_stack_cap {
        resolve_flat_stack(
            sticky_metas,
            anchor_pos,
            cap.min(MAX_STACK_LEVELS),
            sliver_count,
            scroll_offset_px16,
            &sliver_offset,
            &sliver_end,
            out,
        );
        return;
    }

    // Hierarchical leveled mode (supports both StickyMode::Push and multi-level StickyMode::Stack).
    let mut chain = [0usize; MAX_STACK_LEVELS];
    let mut chain_len = 0usize;
    let mut min_level = u16::MAX;
    let mut scan = anchor_pos + 1;
    while scan > 0 {
        scan -= 1;
        let meta = sticky_metas[scan];
        if u16::from(meta.level) < min_level {
            if chain_len < MAX_STACK_LEVELS {
                chain[chain_len] = scan;
                chain_len += 1;
            }
            min_level = u16::from(meta.level);
            if min_level == 0 {
                break;
            }
        }
    }
    chain[..chain_len].reverse();

    let mut depth_cap = match coordinator_mode {
        StickyMode::Push => 1usize,
        StickyMode::Stack { max_depth } => max_depth.max(1) as usize,
    };
    for &pos in &chain[..chain_len] {
        if let StickyMode::Stack { max_depth } = sticky_metas[pos].mode {
            depth_cap = depth_cap.max(max_depth.max(1) as usize);
        }
    }
    if any_nested_level
        && let Some(next) = sticky_metas.get(anchor_pos + 1)
        && let StickyMode::Stack { max_depth } = next.mode
    {
        depth_cap = depth_cap.max(max_depth.max(1) as usize);
    }
    depth_cap = depth_cap.min(MAX_STACK_LEVELS);

    // If depth_cap == 1 (Push mode), only the deepest active header (`anchor_pos`) is kept.
    if depth_cap == 1 {
        chain[0] = anchor_pos;
        chain_len = 1;
    } else {
        // Pull in deeper nested children immediately after `anchor_pos` that have already reached
        // the bottom edge of the accumulated parent stack.
        let mut stack_cursor = scroll_offset_px16;
        for &pos in &chain[..chain_len.min(depth_cap)] {
            stack_cursor = stack_cursor.saturating_add_px16(sticky_metas[pos].extent_px16);
        }
        while anchor_pos + 1 < sticky_metas.len() && chain_len < depth_cap {
            let next_pos = anchor_pos + 1;
            let next = sticky_metas[next_pos];
            let last_level = sticky_metas[chain[chain_len - 1]].level;
            let next_nat = sliver_offset(next.sliver_index);
            if next.level > last_level && next_nat <= stack_cursor {
                chain[chain_len] = next_pos;
                chain_len += 1;
                stack_cursor = stack_cursor.saturating_add_px16(next.extent_px16);
                anchor_pos = next_pos;
            } else {
                break;
            }
        }
    }

    let mut cursor = scroll_offset_px16;
    let emit_count = chain_len.min(depth_cap);
    let mut emitted_depth = 0u16;

    for &pos in &chain[..emit_count] {
        let meta = sticky_metas[pos];
        let natural = sliver_offset(meta.sliver_index);
        let size = meta.extent_px16;
        let desired_end = cursor.saturating_add_px16(size);

        let boundary = section_push_boundary(
            sticky_metas,
            pos,
            sliver_count,
            &sliver_offset,
            &sliver_end,
        );

        let mut push = Px16::ZERO;
        if let Some(bound) = boundary {
            if bound <= cursor {
                // Header has completely exited its section; skip emitting.
                continue;
            }
            if bound < desired_end {
                push = desired_end
                    .saturating_sub(bound)
                    .min(Px16Sum::from_px16(size))
                    .saturating_to_px16();
            }
        }

        let pinned = cursor.saturating_sub_px16(push);
        out.push(SliverStickyPlacement {
            sliver_index: meta.sliver_index,
            sliver_key: meta.sliver_key,
            natural_offset_px16: natural,
            pinned_offset_px16: pinned,
            extent_px16: size,
            pushed_by_px16: push,
            translate_offset_px16: pinned.signed_diff(scroll_offset_px16),
            is_pinned: true,
            level: meta.level,
            stack_depth: emitted_depth,
        });
        emitted_depth = emitted_depth.saturating_add(1);
        cursor = pinned.saturating_add_px16(size);
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_flat_stack<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    mut last_pos: usize,
    cap: usize,
    sliver_count: usize,
    scroll_offset_px16: Px16Sum,
    sliver_offset: &FOff,
    sliver_end: &FEnd,
    out: &mut Vec<SliverStickyPlacement>,
) where
    FOff: Fn(usize) -> Px16Sum,
    FEnd: Fn(usize) -> Px16Sum,
{
    let first_pos = last_pos.saturating_sub(cap - 1);
    let mut stack_cursor = scroll_offset_px16;
    for meta in &sticky_metas[first_pos..=last_pos] {
        stack_cursor = stack_cursor.saturating_add_px16(meta.extent_px16);
    }
    while last_pos + 1 < sticky_metas.len() && (last_pos - first_pos + 1) < cap {
        let next = sticky_metas[last_pos + 1];
        let next_nat = sliver_offset(next.sliver_index);
        if next_nat <= stack_cursor {
            last_pos += 1;
            stack_cursor = stack_cursor.saturating_add_px16(next.extent_px16);
        } else {
            break;
        }
    }

    let first_pos = last_pos.saturating_sub(cap - 1);
    let mut cursor = scroll_offset_px16;
    let mut depth = 0u16;

    for meta in &sticky_metas[first_pos..=last_pos] {
        let natural = sliver_offset(meta.sliver_index);
        if natural > cursor {
            continue;
        }
        let size = meta.extent_px16;
        let desired_end = cursor.saturating_add_px16(size);
        let mut push = Px16::ZERO;

        if let Some(cnt) = meta.section_sliver_count {
            let last_sliver = meta
                .sliver_index
                .saturating_add(cnt)
                .min(sliver_count.saturating_sub(1));
            let bound = sliver_end(last_sliver);
            if bound <= cursor {
                continue;
            }
            if bound < desired_end {
                push = desired_end
                    .saturating_sub(bound)
                    .min(Px16Sum::from_px16(size))
                    .saturating_to_px16();
            }
        }

        let pinned = cursor.saturating_sub_px16(push);
        out.push(SliverStickyPlacement {
            sliver_index: meta.sliver_index,
            sliver_key: meta.sliver_key,
            natural_offset_px16: natural,
            pinned_offset_px16: pinned,
            extent_px16: size,
            pushed_by_px16: push,
            translate_offset_px16: pinned.signed_diff(scroll_offset_px16),
            is_pinned: true,
            level: meta.level,
            stack_depth: depth,
        });
        depth = depth.saturating_add(1);
        cursor = pinned.saturating_add_px16(size);
    }
}

fn section_push_boundary<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    pos: usize,
    sliver_count: usize,
    sliver_offset: &FOff,
    sliver_end: &FEnd,
) -> Option<Px16Sum>
where
    FOff: Fn(usize) -> Px16Sum,
    FEnd: Fn(usize) -> Px16Sum,
{
    let cur = sticky_metas[pos];
    let explicit_bound = cur.section_sliver_count.map(|cnt| {
        let last_sliver = cur
            .sliver_index
            .saturating_add(cnt)
            .min(sliver_count.saturating_sub(1));
        sliver_end(last_sliver)
    });

    let mut next_bound: Option<Px16Sum> = None;
    for next in &sticky_metas[(pos + 1)..] {
        if next.level <= cur.level {
            next_bound = Some(sliver_offset(next.sliver_index));
            break;
        }
    }

    match (explicit_bound, next_bound) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn last_sticky_at_or_before<FOff>(
    sticky_metas: &[StickySliverMeta],
    scroll_offset_px16: Px16Sum,
    sliver_offset: &FOff,
) -> Option<usize>
where
    FOff: Fn(usize) -> Px16Sum,
{
    let mut lo = 0usize;
    let mut hi = sticky_metas.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let off = sliver_offset(sticky_metas[mid].sliver_index);
        if off <= scroll_offset_px16 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo.checked_sub(1)
}
