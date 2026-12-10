//! Zero-allocation O(depth * log H) sticky header resolution for [`super::SliverCoordinator`].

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

/// Resolves active pinned sticky headers in O(depth * log H) with zero heap allocations.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_sliver_sticky_headers<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    has_nested_levels: bool,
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

    let Some(anchor_pos) =
        last_sticky_at_or_before(sticky_metas, scroll_offset_px16, &sliver_offset)
    else {
        return;
    };

    if !has_nested_levels {
        let flat_cap = match (sticky_metas[anchor_pos].mode, coordinator_mode) {
            (StickyMode::Stack { max_depth }, _) | (_, StickyMode::Stack { max_depth }) => {
                Some((max_depth.max(1) as usize).min(MAX_STACK_LEVELS))
            }
            _ => None,
        };
        if let Some(cap) = flat_cap {
            resolve_flat_stack(
                sticky_metas,
                anchor_pos,
                cap,
                sliver_count,
                scroll_offset_px16,
                &sliver_offset,
                &sliver_end,
                out,
            );
            return;
        }
    }

    // Build ancestor chain at `anchor_pos` to determine effective stacking depth.
    let (chain, chain_len) = build_ancestor_chain(sticky_metas, 0, anchor_pos, None);
    let mut depth_cap = match coordinator_mode {
        StickyMode::Push => 1usize,
        StickyMode::Stack { max_depth } => max_depth.max(1) as usize,
    };
    for &pos in &chain[..chain_len] {
        if let StickyMode::Stack { max_depth } = sticky_metas[pos].mode {
            depth_cap = depth_cap.max(max_depth.max(1) as usize);
        }
    }
    if has_nested_levels
        && let Some(next) = sticky_metas.get(anchor_pos + 1)
        && next.level > sticky_metas[anchor_pos].level
        && let StickyMode::Stack { max_depth } = next.mode
    {
        depth_cap = depth_cap.max(max_depth.max(1) as usize);
    }
    depth_cap = depth_cap.min(MAX_STACK_LEVELS);

    if depth_cap == 1 {
        resolve_push_mode(
            sticky_metas,
            &chain[..chain_len],
            anchor_pos,
            sliver_count,
            scroll_offset_px16,
            &sliver_offset,
            &sliver_end,
            out,
        );
    } else {
        resolve_leveled_stack(
            sticky_metas,
            depth_cap,
            sliver_count,
            scroll_offset_px16,
            &sliver_offset,
            &sliver_end,
            out,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_push_mode<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    chain: &[usize],
    anchor_pos: usize,
    sliver_count: usize,
    scroll_offset_px16: Px16Sum,
    sliver_offset: &FOff,
    sliver_end: &FEnd,
    out: &mut Vec<SliverStickyPlacement>,
) where
    FOff: Fn(usize) -> Px16Sum,
    FEnd: Fn(usize) -> Px16Sum,
{
    let next_sticky_off = sticky_metas
        .get(anchor_pos + 1)
        .map(|m| sliver_offset(m.sliver_index));

    // Walk from deepest to shallowest so if a nested sub-header's explicit section expired,
    // an enclosing still-active parent header remains pinned.
    for &pos in chain.iter().rev() {
        let meta = sticky_metas[pos];
        let explicit = explicit_section_bound(meta, sliver_count, sliver_end);
        let bound = min_opt(explicit, next_sticky_off);
        if bound.is_some_and(|b| b <= scroll_offset_px16) {
            continue;
        }
        let size = meta.extent_px16;
        let desired_end = scroll_offset_px16.saturating_add_px16(size);
        let push = bound
            .filter(|&b| b < desired_end)
            .map_or(Px16::ZERO, |b| {
                desired_end
                    .saturating_sub(b)
                    .min(Px16Sum::from_px16(size))
                    .saturating_to_px16()
            });
        let pinned = scroll_offset_px16.saturating_sub_px16(push);
        out.push(SliverStickyPlacement {
            sliver_index: meta.sliver_index,
            sliver_key: meta.sliver_key,
            natural_offset_px16: sliver_offset(meta.sliver_index),
            pinned_offset_px16: pinned,
            extent_px16: size,
            pushed_by_px16: push,
            translate_offset_px16: pinned.signed_diff(scroll_offset_px16),
            is_pinned: true,
            level: meta.level,
            stack_depth: 0,
        });
        return;
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_leveled_stack<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    depth_cap: usize,
    sliver_count: usize,
    scroll_offset_px16: Px16Sum,
    sliver_offset: &FOff,
    sliver_end: &FEnd,
    out: &mut Vec<SliverStickyPlacement>,
) where
    FOff: Fn(usize) -> Px16Sum,
    FEnd: Fn(usize) -> Px16Sum,
{
    let mut cursor = scroll_offset_px16;
    let mut parent_pos: Option<usize> = None;
    let mut parent_level: Option<u8> = None;
    let mut parent_bound: Option<Px16Sum> = None;
    let mut emitted_depth = 0u16;

    while (emitted_depth as usize) < depth_cap {
        let Some(cand_anchor) = last_sticky_at_or_before(sticky_metas, cursor, sliver_offset)
        else {
            break;
        };
        if let Some(p_pos) = parent_pos
            && cand_anchor <= p_pos
        {
            break;
        }
        if let Some(pb) = parent_bound
            && sliver_offset(sticky_metas[cand_anchor].sliver_index) >= pb
        {
            break;
        }

        let min_idx = parent_pos.map_or(0, |p| p + 1);
        let (sub_chain, sub_len) =
            build_ancestor_chain(sticky_metas, min_idx, cand_anchor, parent_level);
        if sub_len == 0 {
            break;
        }

        let mut emitted = false;
        for &pos in &sub_chain[..sub_len] {
            let meta = sticky_metas[pos];
            let own_bound = section_push_boundary(
                sticky_metas,
                pos,
                sliver_count,
                sliver_offset,
                sliver_end,
            );
            let eff_bound = min_opt(own_bound, parent_bound);
            if eff_bound.is_some_and(|b| b <= cursor) {
                continue;
            }
            let size = meta.extent_px16;
            let desired_end = cursor.saturating_add_px16(size);
            let push = eff_bound
                .filter(|&b| b < desired_end)
                .map_or(Px16::ZERO, |b| {
                    desired_end
                        .saturating_sub(b)
                        .min(Px16Sum::from_px16(size))
                        .saturating_to_px16()
                });
            let pinned = cursor.saturating_sub_px16(push);
            out.push(SliverStickyPlacement {
                sliver_index: meta.sliver_index,
                sliver_key: meta.sliver_key,
                natural_offset_px16: sliver_offset(meta.sliver_index),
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
            parent_pos = Some(pos);
            parent_level = Some(meta.level);
            parent_bound = eff_bound;
            emitted = true;
            break;
        }
        if !emitted {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_flat_stack<FOff, FEnd>(
    sticky_metas: &[StickySliverMeta],
    anchor_pos: usize,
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
    let mut win = [0usize; MAX_STACK_LEVELS];
    let mut win_len = 0usize;
    let mut scan = anchor_pos + 1;
    while scan > 0 && win_len < cap {
        scan -= 1;
        let meta = sticky_metas[scan];
        if explicit_section_bound(meta, sliver_count, sliver_end)
            .is_some_and(|b| b <= scroll_offset_px16)
        {
            continue;
        }
        win[win_len] = scan;
        win_len += 1;
    }
    if win_len == 0 {
        return;
    }
    win[..win_len].reverse();

    let mut sum_h = Px16Sum::ZERO;
    for &pos in &win[..win_len] {
        sum_h = sum_h.saturating_add_px16(sticky_metas[pos].extent_px16);
    }

    // Advance forward: dock arriving headers while `win_len < cap`, and smoothly push the front
    // header off the top of the viewport when a new header approaches a full stack.
    let mut stack_push = Px16::ZERO;
    let mut next_idx = anchor_pos + 1;
    while next_idx < sticky_metas.len() {
        let next_meta = sticky_metas[next_idx];
        let next_nat = sliver_offset(next_meta.sliver_index);
        let desired_end = scroll_offset_px16.saturating_add(sum_h);
        if next_nat > desired_end {
            break;
        }
        if explicit_section_bound(next_meta, sliver_count, sliver_end)
            .is_some_and(|b| b <= desired_end)
        {
            next_idx += 1;
            continue;
        }
        if win_len < cap {
            win[win_len] = next_idx;
            win_len += 1;
            sum_h = sum_h.saturating_add_px16(next_meta.extent_px16);
            next_idx += 1;
        } else {
            let excess = desired_end.saturating_sub(next_nat);
            if excess == Px16Sum::ZERO {
                break;
            }
            let front_ext = Px16Sum::from_px16(sticky_metas[win[0]].extent_px16);
            if excess >= front_ext {
                sum_h = sum_h.saturating_sub(front_ext);
                win.copy_within(1..win_len, 0);
                win_len -= 1;
            } else {
                stack_push = excess.saturating_to_px16();
                break;
            }
        }
    }

    let mut ideal_cursor = scroll_offset_px16;
    let mut cursor = scroll_offset_px16.saturating_sub_px16(stack_push);
    let mut depth = 0u16;

    for &pos in &win[..win_len] {
        let meta = sticky_metas[pos];
        let natural = sliver_offset(meta.sliver_index);
        if natural > ideal_cursor {
            continue;
        }
        let size = meta.extent_px16;
        let desired_end = cursor.saturating_add_px16(size);
        let mut sec_push = Px16::ZERO;
        if let Some(bound) = explicit_section_bound(meta, sliver_count, sliver_end) {
            if bound <= cursor {
                continue;
            }
            if bound < desired_end {
                sec_push = desired_end
                    .saturating_sub(bound)
                    .min(Px16Sum::from_px16(size))
                    .saturating_to_px16();
            }
        }

        let pinned = cursor.saturating_sub_px16(sec_push);
        let pushed_by = ideal_cursor
            .saturating_sub(pinned)
            .min(Px16Sum::from_px16(size))
            .saturating_to_px16();
        out.push(SliverStickyPlacement {
            sliver_index: meta.sliver_index,
            sliver_key: meta.sliver_key,
            natural_offset_px16: natural,
            pinned_offset_px16: pinned,
            extent_px16: size,
            pushed_by_px16: pushed_by,
            translate_offset_px16: pinned.signed_diff(scroll_offset_px16),
            is_pinned: true,
            level: meta.level,
            stack_depth: depth,
        });
        depth = depth.saturating_add(1);
        ideal_cursor = ideal_cursor.saturating_add_px16(size);
        cursor = pinned.saturating_add_px16(size);
    }
}

fn build_ancestor_chain(
    sticky_metas: &[StickySliverMeta],
    min_idx: usize,
    anchor_pos: usize,
    strictly_greater_than: Option<u8>,
) -> ([usize; MAX_STACK_LEVELS], usize) {
    let mut chain = [0usize; MAX_STACK_LEVELS];
    let mut chain_len = 0usize;
    let mut min_level = u16::MAX;
    let mut scan = anchor_pos + 1;
    while scan > min_idx {
        scan -= 1;
        let meta = sticky_metas[scan];
        if let Some(pl) = strictly_greater_than
            && meta.level <= pl
        {
            break;
        }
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
    (chain, chain_len)
}

#[inline]
fn explicit_section_bound<FEnd>(
    meta: StickySliverMeta,
    sliver_count: usize,
    sliver_end: &FEnd,
) -> Option<Px16Sum>
where
    FEnd: Fn(usize) -> Px16Sum,
{
    meta.section_sliver_count.map(|cnt| {
        let last_sliver = meta
            .sliver_index
            .saturating_add(cnt)
            .min(sliver_count.saturating_sub(1));
        sliver_end(last_sliver)
    })
}

#[inline(always)]
fn min_opt(a: Option<Px16Sum>, b: Option<Px16Sum>) -> Option<Px16Sum> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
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
    let explicit_bound = explicit_section_bound(cur, sliver_count, sliver_end);

    let mut next_bound: Option<Px16Sum> = None;
    for next in &sticky_metas[(pos + 1)..] {
        if next.level <= cur.level {
            next_bound = Some(sliver_offset(next.sliver_index));
            break;
        }
    }

    min_opt(explicit_bound, next_bound)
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
