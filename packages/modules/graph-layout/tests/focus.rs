//! Focus Sugiyama layout and shortest-path tests: isolated nodes, cycles, self-loops, multi-layer
//! waypoint routing, high-degree hubs, edge-kind filtering, determinism, and directed/undirected
//! shortest paths.

use std::collections::HashSet;

use nativeview_graph_layout::force::max_overlap;
use nativeview_graph_layout::{
    Adjacency, EdgeKind, FocusLayout, FocusParams, Graph, NodeIndex, focus, neighbourhood,
    shortest_path,
};

const KIND_1: EdgeKind = EdgeKind::new(1);
const KIND_2: EdgeKind = EdgeKind::new(2);

fn check_focus(fl: &FocusLayout) {
    assert!(!fl.nodes.is_empty());
    assert_eq!(fl.nodes[0], fl.focus);
    assert_eq!(fl.pos.len(), fl.nodes.len());
    assert_eq!(fl.radius.len(), fl.nodes.len());
    assert_eq!(fl.layer.len(), fl.nodes.len());

    let uniq: HashSet<NodeIndex> = fl.nodes.iter().copied().collect();
    assert_eq!(uniq.len(), fl.nodes.len(), "focus nodes must be unique");

    for (i, (p, r)) in fl.pos.iter().zip(&fl.radius).enumerate() {
        assert!(
            p.is_finite() && r.is_finite() && *r > 0.0,
            "node {i}: {p:?} r={r}"
        );
    }

    let worst = max_overlap(&fl.pos, &fl.radius, 0.0);
    assert!(worst <= 1e-3, "focus nodes overlap by {worst}");
    assert!(
        fl.edges.windows(2).all(|w| w[0].edge < w[1].edge),
        "focus edges must be sorted by EdgeIndex"
    );

    for e in &fl.edges {
        assert!(e.points.len() >= 2);
        assert_eq!(e.points[0], fl.pos[e.from]);
        assert_eq!(e.points.last().copied(), Some(fl.pos[e.to]));
        if e.from != e.to && !e.reversed {
            assert!(
                fl.layer[e.to] > fl.layer[e.from],
                "non-reversed edge must go forward in layers"
            );
            assert_eq!(
                e.points.len(),
                (fl.layer[e.to] - fl.layer[e.from]) as usize + 1
            );
        }
        assert!(e.points.iter().all(|pt| pt.is_finite()));
    }
}

#[test]
fn isolated_node_zero_hops_and_oob() {
    let mut g = Graph::new();
    let solo = g.add_node(None);
    let _other = g.add_node(None);
    let adj = Adjacency::new(&g);

    let fl = focus(&adj, solo, &FocusParams::default(), |_, _| true);
    check_focus(&fl);
    assert_eq!(fl.nodes, [solo]);
    assert_eq!(fl.layer, [0]);
    assert!(fl.edges.is_empty());
    assert!(!fl.truncated);

    let fl0 = focus(
        &adj,
        solo,
        &FocusParams {
            hops: 0,
            ..FocusParams::default()
        },
        |_, _| true,
    );
    check_focus(&fl0);
    assert_eq!(fl0.nodes, [solo]);

    let nb0 = neighbourhood(&adj, solo, 2, 0, |_, _| true);
    assert!(nb0.nodes.is_empty() && nb0.truncated);

    let oob = NodeIndex::new(999);
    assert!(neighbourhood(&adj, oob, 2, 10, |_, _| true).nodes.is_empty());
    assert!(shortest_path(&adj, oob, solo, false, |_, _| true).is_none());
    assert!(focus(&adj, oob, &FocusParams::default(), |_, _| true).nodes.is_empty());
}

#[test]
fn large_radius_and_multi_layer_two_cycle_do_not_overlap() {
    let mut g = Graph::new();
    let a = g.add_node(None);
    let b = g.add_node(None);
    let c = g.add_node(None);
    let d = g.add_node(None);
    g.add_edge(a, b, KIND_1);
    g.add_edge(b, c, KIND_1);
    g.add_edge(a, c, KIND_1);
    g.add_edge(c, a, KIND_1);
    g.add_edge(a, d, KIND_1);
    let adj = Adjacency::new(&g);

    let params = FocusParams {
        hops: 3,
        node_radius: 4.0,
        node_gap: 3.0,
        layer_gap: 5.0,
        ..FocusParams::default()
    };
    let fl = focus(&adj, a, &params, |_, _| true);
    check_focus(&fl);
    assert_eq!(fl.nodes.len(), 4);
    assert_eq!(fl.edges.len(), 5);
}

#[test]
fn cycles_and_self_loops_lay_out_deterministically() {
    let mut g = Graph::new();
    let a = g.add_node(None);
    let b = g.add_node(None);
    let c = g.add_node(None);
    let d = g.add_node(None);
    g.add_edge(a, b, KIND_1);
    g.add_edge(b, c, KIND_1);
    g.add_edge(c, a, KIND_1);
    g.add_edge(b, b, KIND_1);
    g.add_edge(c, d, KIND_2);
    g.add_edge(d, c, KIND_2);
    let adj = Adjacency::new(&g);

    let params = FocusParams {
        hops: 3,
        ..FocusParams::default()
    };
    let fl1 = focus(&adj, a, &params, |_, _| true);
    let fl2 = focus(&adj, a, &params, |_, _| true);
    check_focus(&fl1);
    assert_eq!(fl1, fl2);
    assert_eq!(fl1.nodes.len(), 4);
    assert_eq!(fl1.edges.len(), 6);
    assert!(fl1.edges.iter().any(|e| e.reversed));
    assert!(fl1.edges.iter().any(|e| e.from == e.to && e.points.len() > 2));

    // Edge-kind filter excludes KIND_2 -> d is unreachable
    let filtered = focus(&adj, a, &params, |_, kind| kind == KIND_1);
    check_focus(&filtered);
    assert_eq!(filtered.nodes.len(), 3);
    assert!(filtered.edges.iter().all(|e| e.kind == KIND_1));
}

#[test]
fn multi_layer_edge_gets_dummy_waypoints() {
    let mut g = Graph::new();
    let n0 = g.add_node(None);
    let n1 = g.add_node(None);
    let n2 = g.add_node(None);
    let n3 = g.add_node(None);
    g.add_edge(n0, n1, KIND_1);
    g.add_edge(n1, n2, KIND_1);
    g.add_edge(n2, n3, KIND_1);
    g.add_edge(n0, n3, KIND_1);
    let adj = Adjacency::new(&g);

    let fl = focus(
        &adj,
        n0,
        &FocusParams {
            hops: 3,
            ..FocusParams::default()
        },
        |_, _| true,
    );
    check_focus(&fl);
    assert_eq!(fl.nodes.len(), 4);
    let long = fl
        .edges
        .iter()
        .find(|e| e.points.len() > 2)
        .expect("long edge routed with dummy waypoints");
    assert_eq!(long.points.len(), 4);
}

#[test]
fn high_degree_hub_wraps_without_overlap_and_caps_cleanly() {
    let mut g = Graph::new();
    let hub = g.add_node(None);
    for i in 0..250 {
        let leaf = g.add_node(None);
        if i % 2 == 0 {
            g.add_edge(leaf, hub, KIND_1);
        } else {
            g.add_edge(hub, leaf, KIND_2);
        }
    }
    let adj = Adjacency::new(&g);

    let full = focus(
        &adj,
        hub,
        &FocusParams {
            hops: 1,
            cap: 500,
            ..FocusParams::default()
        },
        |_, _| true,
    );
    check_focus(&full);
    assert_eq!(full.nodes.len(), 251);
    assert!(!full.truncated);

    let capped = focus(
        &adj,
        hub,
        &FocusParams {
            hops: 1,
            cap: 60,
            ..FocusParams::default()
        },
        |_, _| true,
    );
    check_focus(&capped);
    assert_eq!(capped.nodes.len(), 60);
    assert!(capped.truncated);
}

#[test]
fn shortest_path_directed_undirected_and_filtered() {
    let mut g = Graph::new();
    let a = g.add_node(None);
    let b = g.add_node(None);
    let c = g.add_node(None);
    let d = g.add_node(None);
    let iso = g.add_node(None);
    g.add_edge(a, b, KIND_1);
    g.add_edge(c, b, KIND_1);
    g.add_edge(c, d, KIND_2);
    let adj = Adjacency::new(&g);

    let self_p = shortest_path(&adj, a, a, true, |_, _| true).expect("trivial self path");
    assert_eq!(self_p.len(), 1);
    assert_eq!(self_p[0].node, a);
    assert_eq!(self_p[0].edge, None);

    assert!(shortest_path(&adj, a, d, true, |_, _| true).is_none());

    let undir = shortest_path(&adj, a, d, false, |_, _| true).expect("undirected path");
    let seq: Vec<NodeIndex> = undir.iter().map(|s| s.node).collect();
    assert_eq!(seq, [a, b, c, d]);
    assert!(undir[0].edge.is_none());
    assert!(undir[1..].iter().all(|s| s.edge.is_some()));

    assert!(shortest_path(&adj, a, d, false, |_, kind| kind == KIND_1).is_none());
    assert!(shortest_path(&adj, a, iso, false, |_, _| true).is_none());

    let nb = neighbourhood(&adj, a, 3, 100, |_, kind| kind == KIND_1);
    assert_eq!(nb.nodes, [a, b, c]);
}
