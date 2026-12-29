//! Compact deterministic bitsets and linear-time iterative Tarjan SCC + topological reachability
//! propagation for multi-route `wasm-split` partitioning.

use std::collections::BTreeMap;

use super::ops::FuncSummary;
use super::parse::SplitRoot;
use super::table_slots::TableSlotAnalysis;

/// Compact, deterministic bitset backed by `u64` words (2 words for 120 routes = 16 bytes).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BitSet {
    words: Vec<u64>,
}

impl BitSet {
    /// Creates an empty bitset sized for `num_bits` elements.
    pub(crate) fn empty(num_bits: usize) -> Self {
        Self {
            words: vec![0u64; num_bits.div_ceil(64)],
        }
    }

    #[inline]
    pub(crate) fn set(&mut self, idx: usize) {
        let word = idx / 64;
        if let Some(slot) = self.words.get_mut(word) {
            *slot |= 1u64 << (idx % 64);
        }
    }

    #[inline]
    pub(crate) fn contains(&self, idx: usize) -> bool {
        self.words
            .get(idx / 64)
            .is_some_and(|w| (*w & (1u64 << (idx % 64))) != 0)
    }

    #[inline]
    pub(crate) fn union_assign(&mut self, other: &Self) {
        for (dst, &src) in self.words.iter_mut().zip(&other.words) {
            *dst |= src;
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    #[inline]
    pub(crate) fn count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Returns the lowest set index, if any.
    #[inline]
    pub(crate) fn first_bit(&self) -> Option<usize> {
        for (wi, &w) in self.words.iter().enumerate() {
            if w != 0 {
                return Some(wi * 64 + w.trailing_zeros() as usize);
            }
        }
        None
    }

    /// Returns `|self \ other|` (bits set in `self` and cleared in `other`).
    #[inline]
    pub(crate) fn diff_count(&self, other: &Self) -> usize {
        self.words
            .iter()
            .zip(&other.words)
            .map(|(&a, &b)| (a & !b).count_ones() as usize)
            .sum()
    }

    /// Returns `|self ∪ other|`.
    #[inline]
    pub(crate) fn union_count(&self, other: &Self) -> usize {
        self.words
            .iter()
            .zip(&other.words)
            .map(|(&a, &b)| (a | b).count_ones() as usize)
            .sum()
    }

    /// Returns `true` when `self` and `other` share at least one bit outside `{ex_a, ex_b}`.
    #[inline]
    pub(crate) fn intersects_excluding(&self, other: &Self, ex_a: usize, ex_b: usize) -> bool {
        for (wi, (&a, &b)) in self.words.iter().zip(&other.words).enumerate() {
            let mut common = a & b;
            if common == 0 {
                continue;
            }
            if ex_a / 64 == wi {
                common &= !(1u64 << (ex_a % 64));
            }
            if ex_b / 64 == wi {
                common &= !(1u64 << (ex_b % 64));
            }
            if common != 0 {
                return true;
            }
        }
        false
    }

    /// Iterates over every set bit in ascending order.
    pub(crate) fn iter_ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(wi, &word)| {
            let mut rem = word;
            let base = wi * 64;
            std::iter::from_fn(move || {
                if rem == 0 {
                    None
                } else {
                    let tz = rem.trailing_zeros() as usize;
                    rem &= rem - 1;
                    Some(base + tz)
                }
            })
        })
    }
}

/// Exact reachable route set for every defined function, partitioned table slot, and data object.
pub(crate) struct ItemReachability {
    pub func_routes: Vec<BitSet>,
    pub slot_routes: Vec<BitSet>,
    pub obj_routes: Vec<BitSet>,
}

/// Computes exact per-item route reachability in `O((V + E) * ceil(R / 64))` time using iterative
/// Tarjan SCC condensation + a single topological bitset propagation pass.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_route_reachability(
    num_imp_funcs: u32,
    num_def_funcs: usize,
    split_roots: &[SplitRoot],
    is_split_root: &[bool],
    primary_funcs: &[bool],
    primary_slots: &[bool],
    primary_objs: &[bool],
    slots_sorted: &[(u32, u32)],
    slot_to_dense: &BTreeMap<u32, usize>,
    summaries: &[FuncSummary],
    analysis: Option<&TableSlotAnalysis>,
) -> ItemReachability {
    let num_routes = split_roots.len();
    let num_slots = slots_sorted.len();
    let num_objs = analysis.map_or(0, |a| a.data_objects.len());
    let slot_base = num_def_funcs;
    let obj_base = num_def_funcs + num_slots;
    let total_v = obj_base + num_objs;

    // 1. Build directed adjacency list over non-Primary items (excluding incoming edges to ANY
    //    split root so route reachability stops at sibling split roots).
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); total_v];
    for def_idx in 0..num_def_funcs {
        if primary_funcs[def_idx] {
            continue;
        }
        let edges = &mut adj[def_idx];
        for &callee in &summaries[def_idx].called_funcs {
            if callee >= num_imp_funcs {
                let target = (callee - num_imp_funcs) as usize;
                if target < num_def_funcs && !primary_funcs[target] && !is_split_root[target] {
                    edges.push(target);
                }
            }
        }
        if let Some(a) = analysis {
            for &slot in &a.func_direct_slots[def_idx] {
                if let Some(&si) = slot_to_dense.get(&slot)
                    && !primary_slots[si]
                {
                    edges.push(slot_base + si);
                }
            }
            for &obj_id in &a.func_data_refs[def_idx] {
                if obj_id < num_objs && !primary_objs[obj_id] {
                    edges.push(obj_base + obj_id);
                }
            }
        }
    }
    for (si, &(_slot, target_fn)) in slots_sorted.iter().enumerate() {
        if primary_slots[si] || target_fn < num_imp_funcs {
            continue;
        }
        let target = (target_fn - num_imp_funcs) as usize;
        if target < num_def_funcs && !primary_funcs[target] && !is_split_root[target] {
            adj[slot_base + si].push(target);
        }
    }
    if let Some(a) = analysis {
        for (obj_id, obj) in a.data_objects.iter().enumerate() {
            if primary_objs[obj_id] {
                continue;
            }
            let edges = &mut adj[obj_base + obj_id];
            for &slot in &obj.slots {
                if let Some(&si) = slot_to_dense.get(&slot)
                    && !primary_slots[si]
                {
                    edges.push(slot_base + si);
                }
            }
            for &next_obj in &obj.refs {
                if next_obj < num_objs && !primary_objs[next_obj] {
                    edges.push(obj_base + next_obj);
                }
            }
        }
    }

    // 2. Iterative Tarjan SCC (outputs SCCs in reverse topological order: sinks first, roots last).
    let (comp_of, sccs) = iterative_tarjan_scc(&adj);
    let num_sccs = sccs.len();

    // 3. Seed each split root's SCC with its route bit and propagate forward in topological order
    //    (descending SCC id: every cross-SCC edge `u -> v` has `comp_of[v] < comp_of[u]`).
    let mut scc_routes: Vec<BitSet> = (0..num_sccs)
        .map(|_| BitSet::empty(num_routes))
        .collect();
    for (route_idx, root) in split_roots.iter().enumerate() {
        let def_idx = (root.orig_func_idx - num_imp_funcs) as usize;
        if def_idx < num_def_funcs && !primary_funcs[def_idx] {
            scc_routes[comp_of[def_idx]].set(route_idx);
        }
    }

    for c in (0..num_sccs).rev() {
        if scc_routes[c].is_empty() {
            continue;
        }
        let (lower, upper) = scc_routes.split_at_mut(c);
        let src_bits = &upper[0];
        for &u in &sccs[c] {
            for &v in &adj[u] {
                let dst_c = comp_of[v];
                if dst_c < c {
                    lower[dst_c].union_assign(src_bits);
                }
            }
        }
    }

    let func_routes = (0..num_def_funcs)
        .map(|d| {
            if primary_funcs[d] {
                BitSet::empty(num_routes)
            } else {
                scc_routes[comp_of[d]].clone()
            }
        })
        .collect();
    let slot_routes = (0..num_slots)
        .map(|si| {
            if primary_slots[si] {
                BitSet::empty(num_routes)
            } else {
                scc_routes[comp_of[slot_base + si]].clone()
            }
        })
        .collect();
    let obj_routes = (0..num_objs)
        .map(|o| {
            if primary_objs[o] {
                BitSet::empty(num_routes)
            } else {
                scc_routes[comp_of[obj_base + o]].clone()
            }
        })
        .collect();

    ItemReachability {
        func_routes,
        slot_routes,
        obj_routes,
    }
}

/// Iterative Tarjan's strongly connected components algorithm (zero recursion).
///
/// Returns `(comp_of, sccs)` where `comp_of[v]` is the SCC id of vertex `v` and every inter-SCC
/// edge `u -> v` satisfies `comp_of[v] < comp_of[u]` (reverse topological order).
pub(crate) fn iterative_tarjan_scc(adj: &[Vec<usize>]) -> (Vec<usize>, Vec<Vec<usize>>) {
    let n = adj.len();
    let mut index = vec![u32::MAX; n];
    let mut lowlink = vec![0u32; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack: Vec<usize> = Vec::with_capacity(n);
    let mut comp_of = vec![usize::MAX; n];
    let mut sccs: Vec<Vec<usize>> = Vec::new();
    let mut next_index = 0u32;

    // Explicit DFS call stack: `(vertex, next_edge_index)`.
    let mut call_stack: Vec<(usize, usize)> = Vec::new();

    for start in 0..n {
        if index[start] != u32::MAX {
            continue;
        }
        index[start] = next_index;
        lowlink[start] = next_index;
        next_index += 1;
        tarjan_stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));

        while let Some((v, ei)) = call_stack.last_mut() {
            let v_node = *v;
            if *ei < adj[v_node].len() {
                let w = adj[v_node][*ei];
                *ei += 1;
                if index[w] == u32::MAX {
                    index[w] = next_index;
                    lowlink[w] = next_index;
                    next_index += 1;
                    tarjan_stack.push(w);
                    on_stack[w] = true;
                    call_stack.push((w, 0));
                } else if on_stack[w] {
                    lowlink[v_node] = lowlink[v_node].min(index[w]);
                }
            } else {
                call_stack.pop();
                if lowlink[v_node] == index[v_node] {
                    let scc_id = sccs.len();
                    let mut members = Vec::new();
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        comp_of[w] = scc_id;
                        members.push(w);
                        if w == v_node {
                            break;
                        }
                    }
                    sccs.push(members);
                }
                if let Some(&(parent, _)) = call_stack.last() {
                    lowlink[parent] = lowlink[parent].min(lowlink[v_node]);
                }
            }
        }
    }

    (comp_of, sccs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitset_ops_cover_multi_word_boundaries() {
        let mut a = BitSet::empty(130);
        let mut b = BitSet::empty(130);
        for r in [0, 63, 64, 129] {
            a.set(r);
        }
        for r in [63, 64, 100] {
            b.set(r);
        }
        assert_eq!(a.count(), 4);
        assert_eq!(a.first_bit(), Some(0));
        assert_eq!(a.diff_count(&b), 2);
        assert_eq!(b.diff_count(&a), 1);
        assert_eq!(a.union_count(&b), 5);
        assert!(a.intersects_excluding(&b, 63, 0)); // 64 still shared
        assert!(!a.intersects_excluding(&b, 63, 64)); // all shared excluded
        assert_eq!(a.iter_ones().collect::<Vec<_>>(), vec![0, 63, 64, 129]);
    }

    #[test]
    fn iterative_tarjan_handles_cycles_and_deep_chains() {
        // 0 -> 1 -> 2 -> 1 (cycle {1,2}), 2 -> 3
        let adj = vec![vec![1], vec![2], vec![1, 3], vec![]];
        let (comp_of, sccs) = iterative_tarjan_scc(&adj);
        assert_eq!(sccs.len(), 3);
        assert_eq!(comp_of[1], comp_of[2]);
        assert!(comp_of[3] < comp_of[1]);
        assert!(comp_of[1] < comp_of[0]);

        // Deep chain of 5,000 vertices (would blow small stacks if recursive).
        let n = 5_000usize;
        let chain: Vec<Vec<usize>> = (0..n)
            .map(|i| if i + 1 < n { vec![i + 1] } else { Vec::new() })
            .collect();
        let (c, comps) = iterative_tarjan_scc(&chain);
        assert_eq!(comps.len(), n);
        for i in 0..n - 1 {
            assert!(c[i + 1] < c[i]);
        }
    }
}
