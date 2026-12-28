//! Bounded-complexity validation helpers for `NVLT` v2 flat word slabs:
//! - [`KfRangeValidator`]: O(K) zero-alloc fast path with lazy O(K) iterative min-segment-tree
//!   fallback answering arbitrary overlapping track/gradient keyframe-range checks in O(log K).
//! - [`check_comp_dag`]: 3-color memoized DFS verifying precomp acyclicity, max precomp depth,
//!   and bounded total expanded layer visits (including matte chains) in O(V + E) time.

use crate::format::LottieSectionOffsets;
use crate::policy::{
    LOTTIE_COMP_WORDS, LOTTIE_KEYFRAME_WORDS, LOTTIE_LAYER_PRECOMP, LOTTIE_LAYER_WORDS,
    LOTTIE_MATTE_NONE, LOTTIE_MAX_EXPANDED_LAYERS, LOTTIE_MAX_MATTE_DEPTH,
    LOTTIE_MAX_PRECOMP_DEPTH, LOTTIE_NONE_INDEX,
};

const COMP_UNVISITED: u8 = 0;
const COMP_VISITING: u8 = 1;
const COMP_DONE: u8 = 2;
const FAST_KF_VISIT_MIN: usize = 4096;

/// Iterative bottom-up minimum segment tree storing per-keyframe float-pool headroom (`u16`).
///
/// Entry `k` is `0` if keyframe `k` has any non-finite metadata (`t`/`ox`/`oy`/`ix`/`iy`) or
/// `val_off > float_count`; otherwise `min(float_count - val_off, u16::MAX)`.
/// A keyframe slice `[first, first + count)` satisfies finiteness and `val_off + req <= float_count`
/// for all `k` iff `range_min(first, count) as usize >= req` (for `1 <= req <= u16::MAX`).
struct KfCapTree {
    n: usize,
    tree: Vec<u16>,
}

impl KfCapTree {
    fn build(words: &[u32], off: &LottieSectionOffsets, kf_count: usize, float_count: usize) -> Self {
        let mut tree = vec![0u16; kf_count.saturating_mul(2)];
        for k in 0..kf_count {
            let kb = off.keyframes + k * LOTTIE_KEYFRAME_WORDS;
            let t = f32::from_bits(words[kb]);
            let val_off = words[kb + 1] as usize;
            let ox = f32::from_bits(words[kb + 2]);
            let oy = f32::from_bits(words[kb + 3]);
            let ix = f32::from_bits(words[kb + 4]);
            let iy = f32::from_bits(words[kb + 5]);
            if t.is_finite()
                && ox.is_finite()
                && oy.is_finite()
                && ix.is_finite()
                && iy.is_finite()
                && val_off <= float_count
            {
                tree[kf_count + k] = (float_count - val_off).min(u16::MAX as usize) as u16;
            }
        }
        for i in (1..kf_count).rev() {
            tree[i] = tree[i << 1].min(tree[(i << 1) | 1]);
        }
        Self { n: kf_count, tree }
    }

    #[inline]
    fn range_min(&self, first: usize, count: usize) -> u16 {
        let mut l = first + self.n;
        let mut r = first + count + self.n;
        let mut ans = u16::MAX;
        while l < r {
            if (l & 1) != 0 {
                ans = ans.min(self.tree[l]);
                l += 1;
            }
            if (r & 1) != 0 {
                r -= 1;
                ans = ans.min(self.tree[r]);
            }
            l >>= 1;
            r >>= 1;
        }
        ans
    }
}

/// Validates track and gradient keyframe slices without quadratic blowup when many tracks or
/// gradients alias overlapping keyframe ranges.
pub(crate) struct KfRangeValidator {
    kf_count: usize,
    float_count: usize,
    total_visits: usize,
    fast_budget: usize,
    tree: Option<KfCapTree>,
}

impl KfRangeValidator {
    #[inline]
    pub(crate) fn new(kf_count: usize, float_count: usize) -> Self {
        Self {
            kf_count,
            float_count,
            total_visits: 0,
            fast_budget: kf_count.max(FAST_KF_VISIT_MIN),
            tree: None,
        }
    }

    /// Validates that `[first, first + count)` is in bounds and every keyframe in the slice has
    /// finite timing/easing words and `val_off + required_floats <= float_count`.
    pub(crate) fn validate_slice(
        &mut self,
        words: &[u32],
        off: &LottieSectionOffsets,
        first: usize,
        count: usize,
        required_floats: usize,
    ) -> bool {
        if count == 0 || required_floats == 0 || required_floats > u16::MAX as usize {
            return false;
        }
        if first
            .checked_add(count)
            .is_none_or(|end| end > self.kf_count)
        {
            return false;
        }

        if self.tree.is_none() && self.total_visits.saturating_add(count) <= self.fast_budget {
            self.total_visits += count;
            for ki in 0..count {
                let kb = off.keyframes + (first + ki) * LOTTIE_KEYFRAME_WORDS;
                let t = f32::from_bits(words[kb]);
                let val_off = words[kb + 1] as usize;
                let ox = f32::from_bits(words[kb + 2]);
                let oy = f32::from_bits(words[kb + 3]);
                let ix = f32::from_bits(words[kb + 4]);
                let iy = f32::from_bits(words[kb + 5]);
                if !t.is_finite()
                    || !ox.is_finite()
                    || !oy.is_finite()
                    || !ix.is_finite()
                    || !iy.is_finite()
                    || val_off
                        .checked_add(required_floats)
                        .is_none_or(|end| end > self.float_count)
                {
                    return false;
                }
            }
            return true;
        }

        let tree = self
            .tree
            .get_or_insert_with(|| KfCapTree::build(words, off, self.kf_count, self.float_count));
        usize::from(tree.range_min(first, count)) >= required_floats
    }
}

#[derive(Clone, Copy)]
struct CompMemo {
    state: u8,
    max_height: u8,
    expanded: u32,
}

impl CompMemo {
    const UNVISITED: Self = Self {
        state: COMP_UNVISITED,
        max_height: 0,
        expanded: 0,
    };
}

/// Validates that the precomposition graph reachable from root comp `0` is acyclic, has maximum
/// precomp nesting depth `<= LOTTIE_MAX_PRECOMP_DEPTH`, and expands to at most
/// `LOTTIE_MAX_EXPANDED_LAYERS` layer visits (including matte chains) in O(V + E) time.
pub(crate) fn check_comp_dag(
    words: &[u32],
    off: &LottieSectionOffsets,
    comp_count: usize,
) -> bool {
    if comp_count <= 64 {
        let mut memo = [CompMemo::UNVISITED; 64];
        dfs_comp(words, off, 0, 0, &mut memo[..comp_count]).is_some()
    } else {
        let mut memo = vec![CompMemo::UNVISITED; comp_count];
        dfs_comp(words, off, 0, 0, &mut memo).is_some()
    }
}

fn dfs_comp(
    words: &[u32],
    off: &LottieSectionOffsets,
    comp: usize,
    depth: usize,
    memo: &mut [CompMemo],
) -> Option<(usize, usize)> {
    if depth > LOTTIE_MAX_PRECOMP_DEPTH {
        return None;
    }
    match memo[comp].state {
        COMP_VISITING => return None,
        COMP_DONE => {
            let max_height = usize::from(memo[comp].max_height);
            return (depth + max_height <= LOTTIE_MAX_PRECOMP_DEPTH)
                .then_some((max_height, memo[comp].expanded as usize));
        }
        _ => {}
    }

    memo[comp].state = COMP_VISITING;
    let cb = off.comps + comp * LOTTIE_COMP_WORDS;
    let first = words[cb] as usize;
    let cnt = words[cb + 1] as usize;
    let mut max_height = 0usize;
    let mut expanded = 0usize;

    for li in first..first + cnt {
        let mut cur = li;
        let mut mhops = 0usize;
        loop {
            expanded = expanded.saturating_add(1);
            if expanded > LOTTIE_MAX_EXPANDED_LAYERS {
                return None;
            }
            let lb = off.layers + cur * LOTTIE_LAYER_WORDS;
            if words[lb] == LOTTIE_LAYER_PRECOMP {
                let child = words[lb + 10] as usize;
                let (child_h, child_exp) = dfs_comp(words, off, child, depth + 1, memo)?;
                max_height = max_height.max(child_h + 1);
                expanded = expanded.saturating_add(child_exp);
                if expanded > LOTTIE_MAX_EXPANDED_LAYERS {
                    return None;
                }
            }
            let matte_mode = words[lb + 16];
            let matte_idx = words[lb + 17];
            if matte_mode == LOTTIE_MATTE_NONE
                || matte_idx == LOTTIE_NONE_INDEX
                || mhops >= LOTTIE_MAX_MATTE_DEPTH
            {
                break;
            }
            cur = matte_idx as usize;
            mhops += 1;
        }
    }

    memo[comp] = CompMemo {
        state: COMP_DONE,
        max_height: max_height as u8,
        expanded: expanded as u32,
    };
    Some((max_height, expanded))
}
