//! Overview layout tests: non-overlap invariant, parent enclosure, byte-for-byte determinism,
//! empty/single/disconnected/dense graphs, broken hierarchies (parent cycles, dangling parents),
//! hexagonal packing stability, force solver edge cases, and LOD cluster edge bundling.

use nativeview_graph_layout::force::{self, ForceParams, Link, max_overlap};
use nativeview_graph_layout::{
    Adjacency, EdgeKind, Forest, Graph, NodeIndex, OverviewLayout, OverviewParams, Pt, bundles,
    encode, layout_digest, overview, pack,
};

const KIND_A: EdgeKind = EdgeKind::new(1);
const KIND_B: EdgeKind = EdgeKind::new(2);

/// Builds a synthetic 3-level hierarchy: `roots` roots, each with `mids` mid-clusters, each with
/// `leaves` leaves, plus deterministic cross-cluster edges of two kinds.
fn synthetic(roots: usize, mids: usize, leaves: usize) -> Graph {
    let mut g = Graph::new();
    let mut all_leaves = Vec::new();
    for r in 0..roots {
        let rid = g.add_node_ordered(None, r as u64);
        for m in 0..mids {
            let mid = g.add_node_ordered(Some(rid), m as u64);
            for l in 0..leaves {
                let lid = g.add_node_ordered(Some(mid), l as u64);
                all_leaves.push(lid);
            }
        }
    }
    if !all_leaves.is_empty() {
        for (i, &a) in all_leaves.iter().enumerate() {
            let b = all_leaves[(i * 7 + 3) % all_leaves.len()];
            g.add_edge(a, b, KIND_A);
            if i % 5 == 0 {
                g.add_edge(b, a, KIND_B);
            }
        }
    }
    g
}

fn check_overview(g: &Graph, f: &Forest, l: &OverviewLayout, p: &OverviewParams) {
    assert_eq!(l.pos.len(), g.node_count());
    assert_eq!(l.radius.len(), g.node_count());
    for (i, (q, r)) in l.pos.iter().zip(&l.radius).enumerate() {
        assert!(
            q.is_finite() && r.is_finite() && *r > 0.0,
            "node {i} invalid geometry: {q:?} r={r}"
        );
    }

    let groups = f
        .children
        .iter()
        .map(Vec::as_slice)
        .chain(core::iter::once(f.roots.as_slice()));
    for kids in groups {
        let pos: Vec<Pt> = kids.iter().map(|&k| l.pos[k.index()]).collect();
        let rad: Vec<f32> = kids.iter().map(|&k| l.radius[k.index()]).collect();
        let pad = if kids.iter().all(|&k| f.is_leaf(k)) {
            p.leaf_gap
        } else {
            0.0
        };
        let worst = max_overlap(&pos, &rad, pad);
        let scale = rad.iter().copied().fold(1.0_f32, f32::max);
        assert!(
            worst <= 1e-3 * scale,
            "siblings overlap by {worst} (pad {pad}, scale {scale})"
        );
    }

    for (c, parent) in f.parent.iter().enumerate() {
        if let Some(pa) = parent {
            let reach = l.pos[c].dist(l.pos[pa.index()]) + l.radius[c];
            assert!(
                reach <= l.radius[pa.index()] - p.cluster_pad + 1e-2,
                "child {c} exceeds parent {pa}: {reach} > {}",
                l.radius[pa.index()]
            );
        }
    }
}

#[test]
fn every_node_is_placed_inside_its_parent_without_overlap() {
    let params = OverviewParams::default();
    for (r, m, n) in [
        (1, 1, 1),
        (1, 1, 0),
        (3, 4, 5),
        (2, 30, 12),
        (1, 120, 3),
        (5, 1, 170),
    ] {
        let g = synthetic(r, m, n);
        let f = Forest::new(&g);
        let l = overview(&g, &f, &params);
        check_overview(&g, &f, &l, &params);
    }
}

#[test]
fn byte_for_byte_determinism_and_seed_sensitivity() {
    let a = synthetic(3, 20, 9);
    let b = synthetic(3, 20, 9);
    let params = OverviewParams::default();
    let la = overview(&a, &Forest::new(&a), &params);
    let lb = overview(&b, &Forest::new(&b), &params);

    assert_eq!(encode("snap", &la), encode("snap", &lb));
    assert_eq!(layout_digest(&la), layout_digest(&lb));

    let mut alt = params;
    alt.force.seed ^= 1;
    let lc = overview(&a, &Forest::new(&a), &alt);
    assert_ne!(encode("snap", &la), encode("snap", &lc));
    assert_ne!(layout_digest(&la), layout_digest(&lc));
}

#[test]
fn empty_single_and_disconnected_graphs() {
    let params = OverviewParams::default();

    // Empty graph
    let empty = Graph::new();
    let fe = Forest::new(&empty);
    let le = overview(&empty, &fe, &params);
    assert!(le.pos.is_empty());
    assert!(le.radius.is_empty());
    check_overview(&empty, &fe, &le, &params);

    // Single node
    let mut single = Graph::new();
    single.add_node(None);
    let fs = Forest::new(&single);
    let ls = overview(&single, &fs, &params);
    assert_eq!(ls.pos, [Pt::ZERO]);
    assert_eq!(ls.radius, [params.leaf_radius]);
    check_overview(&single, &fs, &ls, &params);

    // Disconnected forest with isolated nodes + separate clusters
    let mut disc = Graph::new();
    let c0 = disc.add_node(None);
    let _c0_a = disc.add_node(Some(c0));
    let _c0_b = disc.add_node(Some(c0));
    let c1 = disc.add_node(None);
    let _c1_a = disc.add_node(Some(c1));
    let _iso0 = disc.add_node(None);
    let _iso1 = disc.add_node(None);
    let fd = Forest::new(&disc);
    let ld = overview(&disc, &fd, &params);
    check_overview(&disc, &fd, &ld, &params);
}

#[test]
fn parent_cycles_self_parents_and_dangling_parents_become_roots() {
    let mut g = Graph::from_parts(
        vec![
            Some(NodeIndex::new(1)),   // 0 -> 1 (3-cycle)
            Some(NodeIndex::new(2)),   // 1 -> 2
            Some(NodeIndex::new(0)),   // 2 -> 0
            Some(NodeIndex::new(0)),   // 3 -> 0 (child under cycle)
            Some(NodeIndex::new(999)), // 4 -> dangling
            Some(NodeIndex::new(5)),   // 5 -> self
        ],
        vec![0; 6],
        vec![NodeIndex::new(3)],
        vec![NodeIndex::new(4)],
        vec![KIND_A],
    );
    // Dangling edge should also be skipped safely
    g.add_edge(NodeIndex::new(3), NodeIndex::new(42), KIND_A);

    let f = Forest::new(&g);
    let mut roots: Vec<u32> = f.roots.iter().map(|ix| ix.raw()).collect();
    roots.sort_unstable();
    assert_eq!(roots, [0, 1, 2, 4, 5]);
    assert_eq!(f.parent[3], Some(NodeIndex::new(0)));
    assert_eq!(f.depth[3], 1);

    let params = OverviewParams::default();
    let l = overview(&g, &f, &params);
    check_overview(&g, &f, &l, &params);
}

#[test]
fn hex_packing_never_overlaps_and_preserves_prefixes() {
    for n in [0, 1, 2, 7, 19, 20, 100, 333, 1000] {
        let pts = pack::hex(n, 1.0, 0.5);
        assert_eq!(pts.len(), n);
        if n > 0 {
            assert_eq!(pts[0], Pt::ZERO);
        }
        let r = vec![1.0; n];
        assert!(max_overlap(&pts, &r, 0.5) < 1e-4, "n = {n}");
        if n > 1 {
            assert_eq!(pack::hex(n - 1, 1.0, 0.5), pts[..n - 1]);
        }
    }
}

#[test]
fn force_layout_handles_coincident_degenerate_and_unlinked_circles() {
    let r = vec![3.0, 3.0, 0.5, 10.0, 1.0];
    let links = [
        Link {
            a: 0,
            b: 1,
            w: 5.0,
        },
        Link {
            a: 1,
            b: 3,
            w: 1.0,
        },
    ];
    let fp = ForceParams::default();
    let pos = force::layout(&r, &links, &fp);
    assert!(max_overlap(&pos, &r, fp.padding) < 1e-3);
    assert!(pos[0].dist(pos[1]) <= r[0] + r[1] + fp.link_gap + 4.0);

    // 60 coincident circles separate in 2D well within 500 passes
    let mut same = vec![Pt::new(1.0, 1.0); 60];
    let r60 = vec![1.0; 60];
    let mut passes = 0;
    while force::collide(&mut same, &r60, 0.0, 1.0) {
        passes += 1;
        assert!(passes < 500, "60 coincident circles did not separate");
    }
    assert!(max_overlap(&same, &r60, 0.0) < 1e-3);

    // 4-circle sweep-and-prune counterexample (buffered delta resolves pair (1, 3) in one pass)
    let mut four = vec![
        Pt::new(0.0, 0.0),
        Pt::new(0.5, 10.0),
        Pt::new(1.0, 0.0),
        Pt::new(2.0, 10.0),
    ];
    let r4 = [2.0, 1.0, 1.0, 1.0];
    assert!(force::collide(&mut four, &r4, 0.0, 1.0));
    assert!(four[1].dist(four[3]) >= 2.0 - 1e-4);

    // Degenerate radii & links never produce NaN
    let bad_r = vec![1.0, f32::NAN, -2.0, 3.0];
    let bad_links = [
        Link {
            a: 0,
            b: 1,
            w: 0.0,
        },
        Link {
            a: 1,
            b: 2,
            w: f32::NAN,
        },
        Link {
            a: 0,
            b: 0,
            w: 5.0,
        },
        Link {
            a: 0,
            b: 99,
            w: 1.0,
        },
    ];
    let out = force::layout(&bad_r, &bad_links, &fp);
    assert!(out.iter().all(|p| p.is_finite()));

    // Extreme coordinate span stays finite
    let fast_fp = ForceParams {
        iterations: 5,
        ..ForceParams::default()
    };
    let huge = vec![1e38_f32, 1.0, 1.0];
    let out_huge = force::layout(&huge, &[], &fast_fp);
    assert!(out_huge.iter().all(|p| p.is_finite()));

    // Many unlinked circles + one linked pair resolve cleanly via rim pull
    let mut many_r = vec![2.0; 32];
    many_r[0] = 6.0;
    many_r[1] = 6.0;
    let many_pos = force::layout(
        &many_r,
        &[Link {
            a: 0,
            b: 1,
            w: 3.0,
        }],
        &fp,
    );
    assert!(max_overlap(&many_pos, &many_r, fp.padding) < 1e-2);
}

#[test]
fn mixed_leaf_cluster_siblings_and_adjacency_skip_dangling() {
    let mut g = Graph::new();
    let root = g.add_node(None);
    let sub = g.add_node(Some(root));
    let leaf_direct = g.add_node(Some(root));
    let leaf_nested = g.add_node(Some(sub));
    g.add_edge(leaf_direct, leaf_nested, KIND_A);
    g.add_edge(leaf_direct, NodeIndex::new(999), KIND_A);

    let f = Forest::new(&g);
    let params = OverviewParams::default();
    let l = overview(&g, &f, &params);
    check_overview(&g, &f, &l, &params);

    let adj = Adjacency::new(&g);
    assert_eq!(adj.of(leaf_direct).len(), 1);
    assert!(adj.of(leaf_direct)[0].out && adj.of(leaf_direct)[0].other == leaf_nested);
    assert!(!adj.of(leaf_nested)[0].out && adj.of(leaf_nested)[0].other == leaf_direct);
}

#[test]
fn lod_bundles_aggregate_inter_cluster_edges() {
    let g = synthetic(2, 3, 4);
    let f = Forest::new(&g);
    let b = bundles(&g, &f);
    let total: u32 = b.iter().map(|x| x.count).sum();
    let between = g
        .edges()
        .filter(|(_, e)| f.cluster(e.from) != f.cluster(e.to))
        .count();
    assert_eq!(total as usize, between);
    assert!(
        b.windows(2)
            .all(|w| (w[0].from, w[0].to, w[0].kind) < (w[1].from, w[1].to, w[1].kind))
    );
    assert!(
        b.iter()
            .all(|x| x.from != x.to && !f.is_leaf(x.from) && !f.is_leaf(x.to))
    );
}
