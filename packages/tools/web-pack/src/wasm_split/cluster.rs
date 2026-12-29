//! Multi-route shared-chunk subset grouping, DAG-preserving budget merging (`min_shared_bytes`
//! and `max_shared_chunks`), and deterministic topological ordering.

use std::collections::{BTreeMap, BTreeSet};

use super::bitset::BitSet;
use super::graph_helpers::resolve_obj_shared_deps;
use super::ops::FuncSummary;
use super::table_slots::TableSlotAnalysis;
use super::{SplitError, SplitOptions};

/// Upper bound before exact all-pairs agglomerative merging switches to fast adjacent-topo
/// pre-reduction so pathological high-cardinality route subsets stay O(K log K).
const EXACT_MERGE_LIMIT: usize = 128;

/// One finalized shared chunk group in topological instantiation order (dependencies first).
#[derive(Debug, Clone)]
pub(crate) struct SharedCluster {
    /// Original global function indices belonging to this shared chunk (sorted ascending).
    pub funcs: Vec<u32>,
    /// Shared `elem[0]` table slots `(slot_idx, orig_func_idx)` sorted by `slot_idx`.
    pub slots: Vec<(u32, u32)>,
    /// Shared static `DataObject` indices belonging to this shared chunk (sorted ascending).
    pub objs: Vec<usize>,
    /// Union of route indices referencing items in this cluster.
    pub routes: BitSet,
}

/// Result of shared subset clustering.
pub(crate) struct ClusterOutcome {
    /// Finalized shared clusters in deterministic topological instantiation order (`dep < user`).
    pub clusters: Vec<SharedCluster>,
    /// `true` when `opts.min_shared_bytes > 0` and total shared bytes fell below the threshold
    /// (caller should keep these tiny items in Primary instead of emitting a tiny shared chunk).
    pub fallback_to_primary: bool,
}

/// Shared item inputs collected by `graph.rs` prior to clustering.
pub(crate) struct SharedCandidates<'a> {
    pub num_imp_funcs: u32,
    pub funcs: Vec<(u32, usize, BitSet)>,
    pub slots: Vec<(u32, u32, BitSet)>,
    pub objs: Vec<(usize, usize, BitSet)>,
    pub summaries: &'a [FuncSummary],
    pub analysis: Option<&'a TableSlotAnalysis>,
}

struct Node {
    routes: BitSet,
    funcs: Vec<u32>,
    slots: Vec<(u32, u32)>,
    objs: Vec<usize>,
    est_bytes: usize,
    alive: bool,
    /// Directed dependency edges `u -> v` (`v` must be instantiated before `u`).
    out_edges: BTreeSet<usize>,
    /// Reverse edges `v <- u` (`u` depends on `v`).
    in_edges: BTreeSet<usize>,
}

type ClusterSortKey = (u32, u32, usize);
type MergeCandidate = (u64, usize, ClusterSortKey, ClusterSortKey, usize, usize);

impl Node {
    /// Deterministic tie-breaker key based on the minimum contained item identity.
    fn sort_key(&self) -> ClusterSortKey {
        let min_fn = self.funcs.iter().copied().min().unwrap_or(u32::MAX);
        let min_slot = self.slots.iter().map(|&(s, _)| s).min().unwrap_or(u32::MAX);
        let min_obj = self.objs.iter().copied().min().unwrap_or(usize::MAX);
        (min_fn, min_slot, min_obj)
    }
}

/// Groups eligible multi-route shared items by exact reachable route subset, merges small or
/// excess groups while strictly preserving DAG acyclicity, and returns finalized shared clusters
/// in deterministic topological instantiation order.
pub(crate) fn plan_shared_clusters(
    candidates: SharedCandidates<'_>,
    opts: &SplitOptions,
) -> Result<ClusterOutcome, SplitError> {
    if candidates.funcs.is_empty() && candidates.slots.is_empty() && candidates.objs.is_empty() {
        return Ok(ClusterOutcome {
            clusters: Vec::new(),
            fallback_to_primary: false,
        });
    }
    if opts.max_shared_chunks == 0 {
        return Ok(ClusterOutcome {
            clusters: Vec::new(),
            fallback_to_primary: true,
        });
    }

    // 1. Group items with identical reachable route bitsets into deterministic initial DAG nodes.
    let mut by_routes: BTreeMap<BitSet, usize> = BTreeMap::new();
    let mut nodes: Vec<Node> = Vec::new();
    let get_or_create = |map: &mut BTreeMap<BitSet, usize>, nodes: &mut Vec<Node>, r: BitSet| {
        if let Some(&idx) = map.get(&r) {
            idx
        } else {
            let idx = nodes.len();
            map.insert(r.clone(), idx);
            nodes.push(Node {
                routes: r,
                funcs: Vec::new(),
                slots: Vec::new(),
                objs: Vec::new(),
                est_bytes: 0,
                alive: true,
                out_edges: BTreeSet::new(),
                in_edges: BTreeSet::new(),
            });
            idx
        }
    };

    let mut func_owner: BTreeMap<u32, usize> = BTreeMap::new();
    let mut slot_owner: BTreeMap<u32, usize> = BTreeMap::new();
    let mut obj_owner: BTreeMap<usize, usize> = BTreeMap::new();
    let mut total_est_bytes = 0usize;

    for (orig_fn, body_bytes, routes) in candidates.funcs {
        let g = get_or_create(&mut by_routes, &mut nodes, routes);
        nodes[g].funcs.push(orig_fn);
        nodes[g].est_bytes = nodes[g].est_bytes.saturating_add(body_bytes);
        total_est_bytes = total_est_bytes.saturating_add(body_bytes);
        func_owner.insert(orig_fn, g);
    }
    for (slot, target_fn, routes) in candidates.slots {
        let g = get_or_create(&mut by_routes, &mut nodes, routes);
        nodes[g].slots.push((slot, target_fn));
        nodes[g].est_bytes = nodes[g].est_bytes.saturating_add(4);
        total_est_bytes = total_est_bytes.saturating_add(4);
        slot_owner.insert(slot, g);
    }
    for (obj_id, byte_len, routes) in candidates.objs {
        let g = get_or_create(&mut by_routes, &mut nodes, routes);
        nodes[g].objs.push(obj_id);
        nodes[g].est_bytes = nodes[g].est_bytes.saturating_add(byte_len);
        total_est_bytes = total_est_bytes.saturating_add(byte_len);
        obj_owner.insert(obj_id, g);
    }

    if opts.min_shared_bytes > 0 && total_est_bytes < opts.min_shared_bytes {
        return Ok(ClusterOutcome {
            clusters: Vec::new(),
            fallback_to_primary: true,
        });
    }

    // 2. Build inter-cluster dependency DAG edges (`src -> dst` means `dst` must instantiate first).
    let add_edge = |nodes: &mut [Node], src: usize, dst: usize| {
        if src != dst {
            nodes[src].out_edges.insert(dst);
            nodes[dst].in_edges.insert(src);
        }
    };
    let mut obj_dep_memo: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&orig_fn, &src_g) in &func_owner {
        let def_idx = (orig_fn - candidates.num_imp_funcs) as usize;
        for &callee in &candidates.summaries[def_idx].called_funcs {
            if let Some(&dst_g) = func_owner.get(&callee) {
                add_edge(&mut nodes, src_g, dst_g);
            }
        }
        if let Some(a) = candidates.analysis {
            for &slot in &a.func_direct_slots[def_idx] {
                if let Some(&dst_g) = slot_owner.get(&slot) {
                    add_edge(&mut nodes, src_g, dst_g);
                }
            }
            for &obj_id in &a.func_data_refs[def_idx] {
                for dst_g in
                    resolve_obj_shared_deps(&mut obj_dep_memo, obj_id, a, &obj_owner, &slot_owner)
                {
                    add_edge(&mut nodes, src_g, dst_g);
                }
            }
        }
    }
    for (&slot, &src_g) in &slot_owner {
        if let Some(a) = candidates.analysis
            && let Some(&target_fn) = a.slot_to_func.get(&slot)
            && let Some(&dst_g) = func_owner.get(&target_fn)
        {
            add_edge(&mut nodes, src_g, dst_g);
        }
    }
    if let Some(a) = candidates.analysis {
        for (&obj_id, &src_g) in &obj_owner {
            let obj = &a.data_objects[obj_id];
            for &slot in &obj.slots {
                if let Some(&dst_g) = slot_owner.get(&slot) {
                    add_edge(&mut nodes, src_g, dst_g);
                }
            }
            for &next_obj in &obj.refs {
                for dst_g in
                    resolve_obj_shared_deps(&mut obj_dep_memo, next_obj, a, &obj_owner, &slot_owner)
                {
                    add_edge(&mut nodes, src_g, dst_g);
                }
            }
        }
    }

    let mut alive_count = nodes.len();

    // 3. Fast pre-reduction when initial cluster cardinality exceeds `EXACT_MERGE_LIMIT`:
    //    adjacent pairs in topological order are guaranteed cycle-free, so greedily merging
    //    lowest-waste disjoint adjacent pairs reduces cardinality in O(K log K) total time.
    let target_pre = opts.max_shared_chunks.max(EXACT_MERGE_LIMIT);
    while alive_count > target_pre {
        let topo = topo_order(&nodes, alive_count)?;
        let mut pair_scores: Vec<(u64, usize, usize)> = Vec::with_capacity(topo.len().saturating_sub(1));
        for w in topo.windows(2) {
            let (a, b) = (w[0], w[1]);
            pair_scores.push((merge_waste(&nodes[a], &nodes[b]), a, b));
        }
        pair_scores.sort_unstable();
        let mut touched = vec![false; nodes.len()];
        let mut merged_any = false;
        for (_, a, b) in pair_scores {
            if alive_count <= target_pre {
                break;
            }
            if touched[a] || touched[b] || !nodes[a].alive || !nodes[b].alive {
                continue;
            }
            merge_into(&mut nodes, a, b);
            touched[a] = true;
            touched[b] = true;
            alive_count -= 1;
            merged_any = true;
        }
        if !merged_any {
            break;
        }
    }

    // 4. Phase A: absorb clusters smaller than `opts.min_shared_bytes` into their lowest-waste
    //    cycle-free partner.
    if opts.min_shared_bytes > 0 {
        while alive_count > 1 {
            let smallest_tiny = (0..nodes.len())
                .filter(|&i| nodes[i].alive && nodes[i].est_bytes < opts.min_shared_bytes)
                .min_by_key(|&i| (nodes[i].est_bytes, nodes[i].sort_key()));
            let Some(a) = smallest_tiny else {
                break;
            };
            let (reach_out, reach_in) = compute_dag_reachability(&nodes, alive_count)?;
            let best_partner = (0..nodes.len())
                .filter(|&b| {
                    b != a
                        && nodes[b].alive
                        && !would_create_cycle(&reach_out, &reach_in, a, b)
                })
                .min_by_key(|&b| {
                    (
                        merge_waste(&nodes[a], &nodes[b]),
                        nodes[a].routes.union_count(&nodes[b].routes),
                        nodes[b].sort_key(),
                    )
                });
            let Some(b) = best_partner else {
                break;
            };
            let (keep, drop_idx) = if a < b { (a, b) } else { (b, a) };
            merge_into(&mut nodes, keep, drop_idx);
            alive_count -= 1;
        }
    }

    // 5. Phase B: enforce `opts.max_shared_chunks` via exact DAG-preserving lowest-waste merges.
    while alive_count > opts.max_shared_chunks {
        let (reach_out, reach_in) = compute_dag_reachability(&nodes, alive_count)?;
        let alive_ids: Vec<usize> = (0..nodes.len()).filter(|&i| nodes[i].alive).collect();
        let mut best: Option<MergeCandidate> = None;
        for (ai, &a) in alive_ids.iter().enumerate() {
            let key_a = nodes[a].sort_key();
            for &b in &alive_ids[ai + 1..] {
                if would_create_cycle(&reach_out, &reach_in, a, b) {
                    continue;
                }
                let waste = merge_waste(&nodes[a], &nodes[b]);
                let union_r = nodes[a].routes.union_count(&nodes[b].routes);
                let cand = (waste, union_r, key_a, nodes[b].sort_key(), a, b);
                if best.as_ref().is_none_or(|cur| cand < *cur) {
                    best = Some(cand);
                }
            }
        }
        let Some((_, _, _, _, a, b)) = best else {
            return Err(SplitError::Encode(
                "internal error: DAG cluster merge found no cycle-free pair".to_owned(),
            ));
        };
        merge_into(&mut nodes, a, b);
        alive_count -= 1;
    }

    // 6. Emit final clusters in deterministic topological instantiation order (dependencies first).
    let order = topo_order(&nodes, alive_count)?;
    let mut clusters = Vec::with_capacity(order.len());
    for idx in order {
        let node = &mut nodes[idx];
        node.funcs.sort_unstable();
        node.slots.sort_unstable_by_key(|&(s, _)| s);
        node.objs.sort_unstable();
        clusters.push(SharedCluster {
            funcs: std::mem::take(&mut node.funcs),
            slots: std::mem::take(&mut node.slots),
            objs: std::mem::take(&mut node.objs),
            routes: node.routes.clone(),
        });
    }

    Ok(ClusterOutcome {
        clusters,
        fallback_to_primary: false,
    })
}

/// Expected redundant byte transfer cost across routes if clusters `a` and `b` are merged:
/// `|R_b \ R_a| * bytes_a + |R_a \ R_b| * bytes_b`.
#[inline]
fn merge_waste(a: &Node, b: &Node) -> u64 {
    let extra_for_a = (b.routes.diff_count(&a.routes) as u64).saturating_mul(a.est_bytes as u64);
    let extra_for_b = (a.routes.diff_count(&b.routes) as u64).saturating_mul(b.est_bytes as u64);
    extra_for_a.saturating_add(extra_for_b)
}

#[inline]
fn would_create_cycle(reach_out: &[BitSet], reach_in: &[BitSet], a: usize, b: usize) -> bool {
    reach_out[a].intersects_excluding(&reach_in[b], a, b)
        || reach_out[b].intersects_excluding(&reach_in[a], a, b)
}

fn merge_into(nodes: &mut [Node], keep: usize, drop_idx: usize) {
    let drop_routes = nodes[drop_idx].routes.clone();
    let drop_funcs = std::mem::take(&mut nodes[drop_idx].funcs);
    let drop_slots = std::mem::take(&mut nodes[drop_idx].slots);
    let drop_objs = std::mem::take(&mut nodes[drop_idx].objs);
    let drop_bytes = nodes[drop_idx].est_bytes;
    let drop_out: Vec<usize> = std::mem::take(&mut nodes[drop_idx].out_edges)
        .into_iter()
        .collect();
    let drop_in: Vec<usize> = std::mem::take(&mut nodes[drop_idx].in_edges)
        .into_iter()
        .collect();
    nodes[drop_idx].alive = false;

    nodes[keep].routes.union_assign(&drop_routes);
    nodes[keep].funcs.extend(drop_funcs);
    nodes[keep].slots.extend(drop_slots);
    nodes[keep].objs.extend(drop_objs);
    nodes[keep].est_bytes = nodes[keep].est_bytes.saturating_add(drop_bytes);
    nodes[keep].out_edges.remove(&drop_idx);
    nodes[keep].in_edges.remove(&drop_idx);

    for dst in drop_out {
        nodes[dst].in_edges.remove(&drop_idx);
        if dst != keep && nodes[dst].alive {
            nodes[keep].out_edges.insert(dst);
            nodes[dst].in_edges.insert(keep);
        }
    }
    for src in drop_in {
        nodes[src].out_edges.remove(&drop_idx);
        if src != keep && nodes[src].alive {
            nodes[src].out_edges.insert(keep);
            nodes[keep].in_edges.insert(src);
        }
    }
}

/// Deterministic Kahn topological order over alive nodes (`dst` before `src` when `src -> dst`).
fn topo_order(nodes: &[Node], alive_count: usize) -> Result<Vec<usize>, SplitError> {
    let mut rem_deps: Vec<usize> = nodes.iter().map(|n| n.out_edges.len()).collect();
    let mut ready: BTreeSet<((u32, u32, usize), usize)> = BTreeSet::new();
    for (i, node) in nodes.iter().enumerate() {
        if node.alive && rem_deps[i] == 0 {
            ready.insert((node.sort_key(), i));
        }
    }

    let mut order = Vec::with_capacity(alive_count);
    while let Some((_, u)) = ready.pop_first() {
        order.push(u);
        for &dependent in &nodes[u].in_edges {
            if !nodes[dependent].alive {
                continue;
            }
            rem_deps[dependent] = rem_deps[dependent].saturating_sub(1);
            if rem_deps[dependent] == 0 {
                ready.insert((nodes[dependent].sort_key(), dependent));
            }
        }
    }

    if order.len() != alive_count {
        return Err(SplitError::Encode(
            "internal error: cycle detected in shared chunk dependency DAG".to_owned(),
        ));
    }
    Ok(order)
}

/// Computes transitive `reach_out` (all dependencies of `u`) and `reach_in` (all dependents of `u`)
/// in `O((K + E) * ceil(K / 64))` time using the current topological order.
fn compute_dag_reachability(
    nodes: &[Node],
    alive_count: usize,
) -> Result<(Vec<BitSet>, Vec<BitSet>), SplitError> {
    let n = nodes.len();
    let order = topo_order(nodes, alive_count)?;
    let mut reach_out: Vec<BitSet> = (0..n).map(|_| BitSet::empty(n)).collect();
    let mut reach_in: Vec<BitSet> = (0..n).map(|_| BitSet::empty(n)).collect();

    // Dependencies come first in `order`, so forward pass computes `reach_out`.
    for &u in &order {
        let mut acc = BitSet::empty(n);
        for &dst in &nodes[u].out_edges {
            if nodes[dst].alive {
                acc.set(dst);
                acc.union_assign(&reach_out[dst]);
            }
        }
        reach_out[u] = acc;
    }

    // Reverse pass computes `reach_in`.
    for &u in order.iter().rev() {
        let mut acc = BitSet::empty(n);
        for &src in &nodes[u].in_edges {
            if nodes[src].alive {
                acc.set(src);
                acc.union_assign(&reach_in[src]);
            }
        }
        reach_in[u] = acc;
    }

    Ok((reach_out, reach_in))
}
