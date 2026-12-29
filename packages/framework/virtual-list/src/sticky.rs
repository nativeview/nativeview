//! O(log S) zero-allocation sticky header engine supporting iOS push-out collision
//! ([`StickyMode::Push`]) and multi-level stacking ([`StickyMode::Stack`]) on either axis.

use crate::estimator::ItemKey;
use crate::layout::ItemCatalog;
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

/// Sticky header collision / stacking mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StickyMode {
    /// Single active sticky header pushed out smoothly when the next sticky header arrives.
    #[default]
    Push,
    /// Multi-level stacked sticky headers pinned cumulatively up to `max_depth`.
    Stack {
        /// Maximum number of simultaneously stacked sticky headers (minimum `1`).
        max_depth: u16,
    },
}

/// How many levels of headers can be pinned at once.
const MAX_LEVELS: usize = 16;

/// Optional nesting-level metadata for hierarchical sticky headers (e.g. year = `0`, month = `1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickySpec {
    /// Item index in `0..len` (slices must be sorted ascending by `index`).
    pub index: usize,
    /// Nesting level (`0` = outermost section header, higher = nested sub-header).
    pub level: u16,
}

/// Computed placement for one pinned sticky header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickyHeaderPlacement {
    /// Logical item index in `0..len`.
    pub index: usize,
    /// Stable item identity key.
    pub key: ItemKey,
    /// Natural unpinned logical main-axis offset of this header.
    pub main_offset_px16: Px16Sum,
    /// Actual pinned logical main-axis offset after stacking and push-out collision.
    pub pinned_offset_px16: Px16Sum,
    /// Header extent along the main axis.
    pub main_size_px16: Px16,
    /// Push-out displacement (`>= 0`) caused by an approaching sibling/parent header.
    pub pushed_by_px16: Px16,
    /// `true` when actively pinned relative to the viewport.
    pub is_pinned: bool,
    /// Zero-based stack depth (`0` = closest to viewport start edge).
    pub stack_depth: u16,
}

/// Stateless O(log S) sticky header placement engine (works identically for vertical and
/// horizontal layouts using logical main-axis coordinates).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StickyHeaderEngine {
    mode: StickyMode,
}

impl StickyHeaderEngine {
    /// Creates a [`StickyHeaderEngine`] configured with `mode`.
    #[inline(always)]
    pub const fn new(mode: StickyMode) -> Self {
        Self { mode }
    }

    /// Active [`StickyMode`].
    #[inline(always)]
    pub const fn mode(&self) -> StickyMode {
        self.mode
    }

    /// Updates [`StickyMode`].
    #[inline(always)]
    pub fn set_mode(&mut self, mode: StickyMode) {
        self.mode = mode;
    }

    /// Computes pinned sticky header placements from a sorted slice of sticky item indices
    /// (`sticky_indices`), writing results into `out` with zero heap allocations.
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        &self,
        sticky_indices: &[usize],
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        gap_px16: Px16,
        padding_start_px16: Px16,
        scroll_offset_px16: Px16Sum,
        out: &mut Vec<StickyHeaderPlacement>,
    ) {
        out.clear();
        let len = sizes.len().min(catalog.len());
        if sticky_indices.is_empty() || len == 0 {
            return;
        }

        match self.mode {
            StickyMode::Push => {
                let Some(pos) = last_header_at_or_before(
                    sticky_indices,
                    len,
                    sizes,
                    gap_px16,
                    padding_start_px16,
                    scroll_offset_px16,
                ) else {
                    return;
                };
                let idx = sticky_indices[pos];
                let natural = item_offset(idx, sizes, gap_px16, padding_start_px16);
                let size = sizes.size_of(idx);
                let desired_end = scroll_offset_px16.saturating_add_px16(size);

                let mut push = Px16::ZERO;
                if let Some(&next_idx) = sticky_indices.get(pos + 1)
                    && next_idx < len
                {
                    let next_natural = item_offset(next_idx, sizes, gap_px16, padding_start_px16);
                    if next_natural < desired_end {
                        push = desired_end
                            .saturating_sub(next_natural)
                            .min(Px16Sum::from_px16(size))
                            .saturating_to_px16();
                    }
                }

                out.push(StickyHeaderPlacement {
                    index: idx,
                    key: catalog.key(idx),
                    main_offset_px16: natural,
                    pinned_offset_px16: scroll_offset_px16.saturating_sub_px16(push),
                    main_size_px16: size,
                    pushed_by_px16: push,
                    is_pinned: true,
                    stack_depth: 0,
                });
            }
            StickyMode::Stack { max_depth } => {
                let cap = max_depth.max(1) as usize;
                let Some(mut last_pos) = last_header_at_or_before(
                    sticky_indices,
                    len,
                    sizes,
                    gap_px16,
                    padding_start_px16,
                    scroll_offset_px16,
                ) else {
                    return;
                };

                // Include subsequent headers that have already docked against the bottom of the
                // cumulative stack.
                let first_pos = last_pos.saturating_sub(cap - 1);
                let mut stack_cursor = scroll_offset_px16;
                for &idx in &sticky_indices[first_pos..=last_pos] {
                    if idx < len {
                        stack_cursor = stack_cursor.saturating_add_px16(sizes.size_of(idx));
                    }
                }
                while last_pos + 1 < sticky_indices.len() && (last_pos - first_pos + 1) < cap {
                    let next_idx = sticky_indices[last_pos + 1];
                    if next_idx >= len {
                        break;
                    }
                    let next_nat = item_offset(next_idx, sizes, gap_px16, padding_start_px16);
                    if next_nat <= stack_cursor {
                        last_pos += 1;
                        stack_cursor = stack_cursor.saturating_add_px16(sizes.size_of(next_idx));
                    } else {
                        break;
                    }
                }

                let first_pos = last_pos.saturating_sub(cap - 1);
                let mut cursor = scroll_offset_px16;

                for (depth, &idx) in sticky_indices[first_pos..=last_pos].iter().enumerate() {
                    if idx >= len {
                        continue;
                    }
                    let natural = item_offset(idx, sizes, gap_px16, padding_start_px16);
                    let size = sizes.size_of(idx);
                    if natural <= cursor {
                        out.push(StickyHeaderPlacement {
                            index: idx,
                            key: catalog.key(idx),
                            main_offset_px16: natural,
                            pinned_offset_px16: cursor,
                            main_size_px16: size,
                            pushed_by_px16: Px16::ZERO,
                            is_pinned: true,
                            stack_depth: depth as u16,
                        });
                        cursor = cursor.saturating_add_px16(size);
                    }
                }
            }
        }
    }

    /// How much the headers cover that are pinned above the item at `index` when it is at the start of the viewport.
    pub(crate) fn covering(&self, specs: &[StickySpec], has_levels: bool, sizes: &SizeModel, index: usize) -> Px16 {
        let max_depth = match self.mode {
            StickyMode::Push => 1,
            StickyMode::Stack { max_depth } => usize::from(max_depth.max(1)),
        };
        let before = specs.partition_point(|spec| spec.index < index);
        let own = specs.get(before).filter(|spec| spec.index == index);
        let above = specs[..before].iter().rev();
        if !has_levels {
            // Headers of one level push each other out, or stand below each other up to the depth.
            let count = if own.is_some() { max_depth - 1 } else { max_depth };
            return above.take(count).fold(Px16::ZERO, |sum, spec| sum.saturating_add(sizes.size_of(spec.index)));
        }
        let mut level = own.map_or(u16::MAX, |spec| spec.level);
        let (mut chain, mut len) = ([Px16::ZERO; MAX_LEVELS], 0);
        for spec in above {
            if spec.level < level && len < MAX_LEVELS {
                chain[len] = sizes.size_of(spec.index);
                len += 1;
                level = spec.level;
            }
            if level == 0 {
                break;
            }
        }
        // The deepest ones are left out if there are too many.
        chain[len - len.min(max_depth)..len].iter().fold(Px16::ZERO, |sum, size| sum.saturating_add(*size))
    }

    /// Computes multi-level nested sticky headers from sorted [`StickySpec`] entries (e.g.
    /// level `0` section header with level `1` subsection header stacked underneath, with
    /// smooth push-out when an equal-or-shallower header approaches).
    #[allow(clippy::too_many_arguments)]
    pub fn compute_leveled(
        &self,
        specs: &[StickySpec],
        sizes: &SizeModel,
        catalog: &dyn ItemCatalog,
        gap_px16: Px16,
        padding_start_px16: Px16,
        scroll_offset_px16: Px16Sum,
        out: &mut Vec<StickyHeaderPlacement>,
    ) {
        out.clear();
        let len = sizes.len().min(catalog.len());
        if specs.is_empty() || len == 0 {
            return;
        }

        let max_depth = match self.mode {
            StickyMode::Push => 1usize,
            StickyMode::Stack { max_depth } => max_depth.max(1) as usize,
        };

        // Binary search last spec whose natural offset <= scroll_offset_px16 + accumulated stack.
        // Start from last spec <= scroll_offset_px16, then expand forward if nested children have
        // already reached their stacked slot below parent headers.
        let Some(mut anchor_pos) = last_spec_at_or_before(
            specs,
            len,
            sizes,
            gap_px16,
            padding_start_px16,
            scroll_offset_px16,
        ) else {
            return;
        };

        // Collect active hierarchy chain (strictly increasing level from shallowest to deepest)
        // by scanning backwards from `anchor_pos` into a fixed stack buffer (0 heap allocs!).
        let depth_cap = max_depth.min(MAX_LEVELS);
        let mut chain = [0usize; MAX_LEVELS];
        let mut chain_len = 0usize;

        let mut min_level: Option<u16> = None;
        let mut scan = anchor_pos + 1;
        while scan > 0 {
            scan -= 1;
            let spec = specs[scan];
            if spec.index >= len {
                continue;
            }
            if min_level.is_none_or(|m| spec.level < m) {
                if chain_len < MAX_LEVELS {
                    chain[chain_len] = scan;
                    chain_len += 1;
                }
                min_level = Some(spec.level);
                if spec.level == 0 {
                    break;
                }
            }
        }
        if chain_len == 0 {
            return;
        }
        // Reverse `chain[..chain_len]` so level 0 is first.
        chain[..chain_len].reverse();

        // Check if subsequent deeper child headers immediately after `anchor_pos` already cross
        // the bottom edge of the stacked parent headers.
        let mut stack_cursor = scroll_offset_px16;
        for &pos in &chain[..chain_len.min(depth_cap)] {
            stack_cursor = stack_cursor.saturating_add_px16(sizes.size_of(specs[pos].index));
        }
        while anchor_pos + 1 < specs.len() && chain_len < depth_cap {
            let next_pos = anchor_pos + 1;
            let next = specs[next_pos];
            if next.index >= len {
                break;
            }
            let last_level = specs[chain[chain_len - 1]].level;
            let next_nat = item_offset(next.index, sizes, gap_px16, padding_start_px16);
            if next.level > last_level && next_nat <= stack_cursor {
                chain[chain_len] = next_pos;
                chain_len += 1;
                stack_cursor = stack_cursor.saturating_add_px16(sizes.size_of(next.index));
                anchor_pos = next_pos;
            } else {
                break;
            }
        }

        // Emit stacked headers with per-level push-out collision against the next spec of
        // `level <= current.level`.
        let mut cursor = scroll_offset_px16;
        let emit_count = chain_len.min(depth_cap);
        for (depth, &pos) in chain[..emit_count].iter().enumerate() {
            let spec = specs[pos];
            let natural = item_offset(spec.index, sizes, gap_px16, padding_start_px16);
            let size = sizes.size_of(spec.index);
            let desired_end = cursor.saturating_add_px16(size);

            let mut push = Px16::ZERO;
            for next in &specs[(pos + 1)..] {
                if next.index >= len {
                    break;
                }
                if next.level <= spec.level {
                    let next_nat = item_offset(next.index, sizes, gap_px16, padding_start_px16);
                    if next_nat < desired_end {
                        push = desired_end
                            .saturating_sub(next_nat)
                            .min(Px16Sum::from_px16(size))
                            .saturating_to_px16();
                    }
                    break;
                }
            }

            let pinned = cursor.saturating_sub_px16(push);
            out.push(StickyHeaderPlacement {
                index: spec.index,
                key: catalog.key(spec.index),
                main_offset_px16: natural,
                pinned_offset_px16: pinned,
                main_size_px16: size,
                pushed_by_px16: push,
                is_pinned: true,
                stack_depth: depth as u16,
            });
            cursor = pinned.saturating_add_px16(size);
        }
    }
}

#[inline]
fn item_offset(index: usize, sizes: &SizeModel, gap_px16: Px16, padding_start_px16: Px16) -> Px16Sum {
    let gap_sum = (index as u64).saturating_mul(u64::from(gap_px16.raw()));
    Px16Sum::from_px16(padding_start_px16)
        .saturating_add(sizes.offset_of(index))
        .saturating_add(Px16Sum(gap_sum))
}

fn last_header_at_or_before(
    sticky_indices: &[usize],
    len: usize,
    sizes: &SizeModel,
    gap_px16: Px16,
    padding_start_px16: Px16,
    scroll_offset_px16: Px16Sum,
) -> Option<usize> {
    let mut lo = 0usize;
    let mut hi = sticky_indices.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let idx = sticky_indices[mid];
        if idx >= len {
            hi = mid;
            continue;
        }
        let off = item_offset(idx, sizes, gap_px16, padding_start_px16);
        if off <= scroll_offset_px16 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo.checked_sub(1)
}

fn last_spec_at_or_before(
    specs: &[StickySpec],
    len: usize,
    sizes: &SizeModel,
    gap_px16: Px16,
    padding_start_px16: Px16,
    scroll_offset_px16: Px16Sum,
) -> Option<usize> {
    let mut lo = 0usize;
    let mut hi = specs.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let idx = specs[mid].index;
        if idx >= len {
            hi = mid;
            continue;
        }
        let off = item_offset(idx, sizes, gap_px16, padding_start_px16);
        if off <= scroll_offset_px16 {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo.checked_sub(1)
}
