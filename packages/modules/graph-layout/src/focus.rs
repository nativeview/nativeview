//! Deterministic layered (Sugiyama) k-hop focus layout around a node with edge-kind filtering.
//!
//! Pipeline:
//! 1. Collect the bounded k-hop neighbourhood ([`crate::adjacency::neighbourhood`]) and its induced
//!    admitted edges.
//! 2. Break cycles deterministically via iterative DFS (sources first, then BFS order).
//! 3. Assign layers via longest path, then tighten source-only nodes toward their targets.
//! 4. Insert dummy waypoints for multi-layer edges and minimize crossings via barycenter sweeps.
//! 5. Assign left-to-right coordinates (layer -> X, rank -> Y), wrapping wide layers into
//!    sub-columns so high-degree hubs stay compact and overlap-free.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::adjacency::{Adjacency, neighbourhood};
use crate::geom::Pt;
use crate::types::{EdgeIndex, EdgeKind, NodeIndex};

/// Parameters controlling the k-hop layered focus layout.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusParams {
    /// Maximum undirected BFS hop distance included around the focus node.
    pub hops: u32,
    /// Maximum number of nodes admitted into the neighbourhood before truncation.
    pub cap: usize,
    /// Circle radius assigned to each node in the focus view.
    pub node_radius: f32,
    /// Horizontal distance between consecutive layers.
    pub layer_gap: f32,
    /// Vertical distance between sibling centres in a layer.
    pub node_gap: f32,
    /// Maximum effective node count per sub-column before wrapping a layer.
    pub max_per_col: usize,
}

impl Default for FocusParams {
    fn default() -> Self {
        Self {
            hops: 1,
            cap: 200,
            node_radius: 1.0,
            layer_gap: 28.0,
            node_gap: 4.5,
            max_per_col: 24,
        }
    }
}

/// One routed edge in a [`FocusLayout`].
#[derive(Clone, Debug, PartialEq)]
pub struct FocusEdge {
    /// Original edge index in the [`crate::Graph`].
    pub edge: EdgeIndex,
    /// Category tag of the edge.
    pub kind: EdgeKind,
    /// Source index into [`FocusLayout::nodes`].
    pub from: usize,
    /// Target index into [`FocusLayout::nodes`].
    pub to: usize,
    /// `true` when reversed during layering to break a cycle.
    pub reversed: bool,
    /// Polyline from `from` to `to` (at least 2 points; intermediate points are dummy waypoints).
    pub points: Vec<Pt>,
}

/// Layered k-hop focus layout result.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusLayout {
    /// Focal node around which the neighbourhood was collected.
    pub focus: NodeIndex,
    /// Graph node indices in this view (index `0` is always `focus` when non-empty).
    pub nodes: Vec<NodeIndex>,
    /// Assigned Sugiyama layer per node (parallel to `nodes`).
    pub layer: Vec<u32>,
    /// World position per node (parallel to `nodes`).
    pub pos: Vec<Pt>,
    /// Circle radius per node (parallel to `nodes`).
    pub radius: Vec<f32>,
    /// Induced admitted edges among `nodes`, sorted by [`FocusEdge::edge`].
    pub edges: Vec<FocusEdge>,
    /// `true` when `cap` cut the neighbourhood short.
    pub truncated: bool,
}

#[derive(Clone, Copy)]
struct RawEdge {
    edge: EdgeIndex,
    kind: EdgeKind,
    from: usize,
    to: usize,
}

/// Computes a deterministic layered Sugiyama focus layout around `start` along edges accepted by
/// `take(edge_index, edge_kind)`.
pub fn focus(
    adj: &Adjacency,
    start: NodeIndex,
    params: &FocusParams,
    take: impl Fn(EdgeIndex, EdgeKind) -> bool,
) -> FocusLayout {
    if start.index() >= adj.len() {
        return FocusLayout {
            focus: start,
            nodes: Vec::new(),
            layer: Vec::new(),
            pos: Vec::new(),
            radius: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        };
    }

    let nb = neighbourhood(adj, start, params.hops, params.cap.max(1), &take);
    let nodes = nb.nodes;
    let n = nodes.len();
    let local: HashMap<NodeIndex, usize> = nodes.iter().enumerate().map(|(i, &ix)| (ix, i)).collect();

    // Collect induced edges via adjacency (O(sum deg)), sorted by EdgeIndex for determinism.
    let mut raw = Vec::new();
    for (u, &ix) in nodes.iter().enumerate() {
        for a in adj.of(ix) {
            if !a.out || !take(a.edge, a.kind) {
                continue;
            }
            if let Some(&v) = local.get(&a.other) {
                raw.push(RawEdge {
                    edge: a.edge,
                    kind: a.kind,
                    from: u,
                    to: v,
                });
            }
        }
    }
    raw.sort_unstable_by_key(|e| e.edge);

    // Deduplicated non-self directed edges for Sugiyama layering.
    let mut pairs: Vec<(usize, usize)> = raw
        .iter()
        .filter(|e| e.from != e.to)
        .map(|e| (e.from, e.to))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();

    let reversed_set = break_cycles(n, &pairs);
    let mut dag: Vec<(usize, usize)> = pairs
        .iter()
        .map(|&(u, v)| {
            if reversed_set.contains(&(u, v)) {
                (v, u)
            } else {
                (u, v)
            }
        })
        .collect();
    dag.sort_unstable();
    dag.dedup();

    let layer = assign_layers(n, &dag);
    let num_layers = layer.iter().copied().max().map_or(1, |m| m as usize + 1);

    // Insert dummy vertices for edges spanning > 1 layer.
    let mut total_v = n;
    let mut v_layer = layer.clone();
    let mut chains: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let mut layered_edges: Vec<(usize, usize)> = Vec::new();
    for &(u, v) in &dag {
        let lu = layer[u];
        let lv = layer[v];
        let mut chain = vec![u];
        if lv > lu + 1 {
            for l in (lu + 1)..lv {
                let d = total_v;
                total_v += 1;
                v_layer.push(l);
                chain.push(d);
            }
        }
        chain.push(v);
        for w in chain.windows(2) {
            layered_edges.push((w[0], w[1]));
        }
        chains.insert((u, v), chain);
    }

    let mut ranks: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
    for (v, &l) in v_layer.iter().enumerate() {
        ranks[l as usize].push(v);
    }

    minimize_crossings(&mut ranks, total_v, &layered_edges);

    let nr = if params.node_radius.is_finite() && params.node_radius > 0.0 {
        params.node_radius
    } else {
        1.0
    };
    let mut radius = vec![nr; n];
    if !radius.is_empty() {
        radius[0] = nr * 1.25;
    }
    let all_pos = assign_coords(&ranks, total_v, &radius, params);
    let pos = all_pos[..n].to_vec();

    let edges = raw
        .into_iter()
        .map(|e| {
            if e.from == e.to {
                let c = pos[e.from];
                let r = radius[e.from];
                let points = vec![
                    c,
                    Pt::new(c.x, c.y - r * 2.5),
                    Pt::new(c.x + r * 2.5, c.y - r * 2.5),
                    Pt::new(c.x + r * 2.5, c.y),
                    c,
                ];
                return FocusEdge {
                    edge: e.edge,
                    kind: e.kind,
                    from: e.from,
                    to: e.to,
                    reversed: false,
                    points,
                };
            }
            let rev = reversed_set.contains(&(e.from, e.to));
            let key = if rev { (e.to, e.from) } else { (e.from, e.to) };
            let mut points: Vec<Pt> = chains
                .get(&key)
                .map(|ch| ch.iter().map(|&v| all_pos[v]).collect())
                .unwrap_or_else(|| vec![all_pos[key.0], all_pos[key.1]]);
            if rev {
                points.reverse();
            }
            FocusEdge {
                edge: e.edge,
                kind: e.kind,
                from: e.from,
                to: e.to,
                reversed: rev,
                points,
            }
        })
        .collect();

    FocusLayout {
        focus: start,
        nodes,
        layer,
        pos,
        radius,
        edges,
        truncated: nb.truncated,
    }
}

/// Deterministic iterative DFS cycle-breaking returning back-edges `(u, v)` to reverse.
fn break_cycles(n: usize, pairs: &[(usize, usize)]) -> HashSet<(usize, usize)> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for &(u, v) in pairs {
        out[u].push(v);
        indeg[v] += 1;
    }
    let mut order: Vec<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    order.extend((0..n).filter(|&i| indeg[i] > 0));

    let mut state = vec![0u8; n];
    let mut reversed = HashSet::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in order {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        stack.push((root, 0));
        while let Some((u, idx)) = stack.last_mut() {
            let u = *u;
            if *idx < out[u].len() {
                let v = out[u][*idx];
                *idx += 1;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => {
                        reversed.insert((u, v));
                    }
                    _ => {}
                }
            } else {
                state[u] = 2;
                stack.pop();
            }
        }
    }
    reversed
}

/// Longest-path layering on a DAG, followed by tightening source-only nodes toward their targets.
fn assign_layers(n: usize, dag: &[(usize, usize)]) -> Vec<u32> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indeg = vec![0usize; n];
    for &(u, v) in dag {
        out[u].push(v);
        indeg[v] += 1;
    }
    let mut queue: VecDeque<usize> = (0..n).filter(|&i| indeg[i] == 0).collect();
    let mut topo = Vec::with_capacity(n);
    let mut layer = vec![0u32; n];
    while let Some(u) = queue.pop_front() {
        topo.push(u);
        for &v in &out[u] {
            layer[v] = layer[v].max(layer[u] + 1);
            indeg[v] -= 1;
            if indeg[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    let mut orig_in = vec![0usize; n];
    for &(_, v) in dag {
        orig_in[v] += 1;
    }
    for &u in topo.iter().rev() {
        if orig_in[u] == 0
            && !out[u].is_empty()
            && let Some(min_to) = out[u].iter().map(|&v| layer[v]).min()
        {
            layer[u] = min_to.saturating_sub(1);
        }
    }
    let min_l = layer.iter().copied().min().unwrap_or(0);
    if min_l > 0 {
        for l in &mut layer {
            *l -= min_l;
        }
    }
    layer
}

/// Barycenter crossing minimization (alternating forward and backward sweeps).
fn minimize_crossings(ranks: &mut [Vec<usize>], total_v: usize, edges: &[(usize, usize)]) {
    if ranks.len() <= 1 {
        return;
    }
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); total_v];
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); total_v];
    for &(u, v) in edges {
        down[u].push(v);
        up[v].push(u);
    }
    let mut pos = vec![0usize; total_v];
    for r in ranks.iter() {
        for (idx, &v) in r.iter().enumerate() {
            pos[v] = idx;
        }
    }

    for iter in 0..12 {
        if iter % 2 == 0 {
            for rank in ranks.iter_mut().skip(1) {
                sort_layer(rank, &up, &pos);
                for (idx, &v) in rank.iter().enumerate() {
                    pos[v] = idx;
                }
            }
        } else {
            let last = ranks.len() - 1;
            for rank in ranks[..last].iter_mut().rev() {
                sort_layer(rank, &down, &pos);
                for (idx, &v) in rank.iter().enumerate() {
                    pos[v] = idx;
                }
            }
        }
    }
}

fn sort_layer(layer: &mut [usize], neighbours: &[Vec<usize>], pos: &[usize]) {
    let mut keyed: Vec<(f32, usize, usize)> = layer
        .iter()
        .enumerate()
        .map(|(cur, &v)| {
            let nb = &neighbours[v];
            let bary = if nb.is_empty() {
                cur as f32
            } else {
                nb.iter().map(|&w| pos[w] as f32).sum::<f32>() / nb.len() as f32
            };
            (bary, cur, v)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (slot, (_, _, v)) in layer.iter_mut().zip(keyed) {
        *slot = v;
    }
}

/// Assigns world coordinates (layer -> X, rank -> Y), wrapping oversized layers into sub-columns.
fn assign_coords(
    ranks: &[Vec<usize>],
    total_v: usize,
    real_radii: &[f32],
    params: &FocusParams,
) -> Vec<Pt> {
    let real_n = real_radii.len();
    let max_r = real_radii.iter().copied().fold(0.0_f32, f32::max).max(0.5);
    let node_gap = if params.node_gap.is_finite() && params.node_gap > 0.0 {
        params.node_gap
    } else {
        4.5
    };
    let layer_gap = (if params.layer_gap.is_finite() && params.layer_gap > 0.0 {
        params.layer_gap
    } else {
        28.0
    })
    .max(max_r * 2.5 + 1.0);
    let pad = (node_gap * 0.2).max(0.5);
    let mut pos = vec![Pt::ZERO; total_v];
    let max_col = params.max_per_col.max(1);
    let sub_dx = (max_r * 2.0 + pad).max(node_gap).max(layer_gap * 0.35);
    let mut cursor_x = 0.0_f32;
    let mut layer_x = Vec::with_capacity(ranks.len());

    for r in ranks {
        let weight: f32 = r
            .iter()
            .map(|&v| if v < real_n { 1.0 } else { 0.32 })
            .sum();
        let cols = if weight > max_col as f32 {
            (weight / max_col as f32).ceil() as usize
        } else {
            1
        };
        let cols = cols.min(r.len().max(1));
        let band_w = (cols.saturating_sub(1)) as f32 * sub_dx;
        layer_x.push((cursor_x, cols, band_w));
        cursor_x += band_w + layer_gap;
    }

    let total_w = (cursor_x - layer_gap).max(0.0);
    let shift_x = -total_w * 0.5;

    let rad = |v: usize| if v < real_n { real_radii[v] } else { 0.0 };
    for (l, r) in ranks.iter().enumerate() {
        let (base_x, cols, _) = layer_x[l];
        let per_col = r.len().div_ceil(cols).max(1);
        for col in 0..cols {
            let start = col * per_col;
            let end = (start + per_col).min(r.len());
            if start >= end {
                break;
            }
            let slice = &r[start..end];
            let mut ys = Vec::with_capacity(slice.len());
            let mut cursor_y = 0.0_f32;
            for (k, &v) in slice.iter().enumerate() {
                if k > 0 {
                    let prev = slice[k - 1];
                    let prev_real = prev < real_n;
                    let cur_real = v < real_n;
                    let base_step = match (prev_real, cur_real) {
                        (true, true) => node_gap,
                        (false, false) => node_gap * 0.32,
                        _ => node_gap * 0.65,
                    };
                    let min_step = if prev_real || cur_real {
                        rad(prev) + rad(v) + pad
                    } else {
                        base_step
                    };
                    cursor_y += base_step.max(min_step);
                }
                ys.push(cursor_y);
            }
            let mid_y = cursor_y * 0.5;
            let x = base_x + shift_x + col as f32 * sub_dx;
            for (&v, y) in slice.iter().zip(ys) {
                pos[v] = Pt::new(x, y - mid_y);
            }
        }
    }

    pos
}
