//! Store identity (`NodeStore::instance_id`) and the change records of still-live children that
//! leave their parent.

use nativeview_abi::table::effect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn effects_of(c: &ChangeSet, id: NodeId) -> Option<u8> {
    c.touched.iter().position(|&t| t == id).map(|i| c.effects[i])
}

#[test]
fn every_store_has_a_unique_nonzero_identity_even_at_the_same_address() {
    let mut store = Box::new(NodeStore::new());
    let (addr, first) = (std::ptr::from_ref::<NodeStore>(&store), store.instance_id());
    assert_ne!(first, 0);
    *store = NodeStore::new();
    assert_eq!(std::ptr::from_ref::<NodeStore>(&store), addr, "replaced in place");
    assert_ne!(store.instance_id(), first, "an in-place replacement is another store");
    assert_ne!(NodeStore::replica().instance_id(), NodeStore::replica().instance_id());
}

#[test]
fn children_dropped_by_set_children_or_detach_child_are_touched() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let [a, b, c, d] = [(); 4].map(|_| tx.create());
    tx.set_children(NodeId::ROOT, &[a, b, c, d]);
    tx.commit_into(&mut ChangeSet::default());

    // `b` is dropped from the list, `c` moves inside it, `a` stays.
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.set_children(NodeId::ROOT, &[a, c, d]);
    tx.commit_into(&mut changes);
    assert_eq!(store.parent(b), None);
    let fx = effects_of(&changes, b).expect("dropped child is touched");
    assert_eq!(fx & (effect::LAYOUT | effect::PAINT), effect::LAYOUT | effect::PAINT);
    for kept in [a, c, d] {
        assert_eq!(effects_of(&changes, kept), None, "{kept:?} only stayed");
    }

    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.detach_child(d);
    tx.commit_into(&mut changes);
    assert_eq!(store.parent(d), None);
    assert!(effects_of(&changes, d).is_some(), "detach_child touches the child");
    assert_eq!(store.children(NodeId::ROOT), &[a, c]);
}

#[test]
fn connected_tracks_root_reachability_across_attach_detach_move_and_remove() {
    let mut store = NodeStore::new();
    assert!(store.is_live(NodeId::ROOT));
    assert!(store.is_connected(NodeId::ROOT));
    assert!(!store.is_connected(NodeId::NULL));

    // Newly created non-root nodes start live but disconnected, even when linked to each other.
    let (branch, mid, leaf, sibling) = {
        let mut tx = store.tx();
        let branch = tx.create();
        let mid = tx.create();
        let leaf = tx.create();
        let sibling = tx.create();
        tx.set_children(branch, &[mid]);
        tx.set_children(mid, &[leaf]);
        assert!(tx.store().is_live(branch) && !tx.store().is_connected(branch));
        assert!(tx.store().is_live(mid) && !tx.store().is_connected(mid));
        assert!(tx.store().is_live(leaf) && !tx.store().is_connected(leaf));
        tx.commit_into(&mut ChangeSet::default());
        (branch, mid, leaf, sibling)
    };
    for n in [branch, mid, leaf, sibling] {
        assert!(store.is_live(n));
        assert!(!store.is_connected(n));
    }

    // Attaching `branch` under ROOT connects the entire subtree recursively.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[branch, sibling]);
        tx.commit_into(&mut ChangeSet::default());
    }
    for n in [NodeId::ROOT, branch, mid, leaf, sibling] {
        assert!(store.is_connected(n), "{n:?} should be connected");
    }

    // Detaching `branch` keeps the whole subtree live but clears `is_connected` recursively.
    {
        let mut tx = store.tx();
        tx.detach_child(branch);
        tx.commit_into(&mut ChangeSet::default());
    }
    assert!(store.is_connected(NodeId::ROOT));
    assert!(store.is_connected(sibling));
    for n in [branch, mid, leaf] {
        assert!(store.is_live(n), "{n:?} stays live after detach");
        assert!(!store.is_connected(n), "{n:?} must be disconnected after detach");
    }

    // Re-attaching via `insert_child` restores `is_connected` recursively.
    {
        let mut tx = store.tx();
        tx.insert_child(sibling, 0, branch);
        tx.commit_into(&mut ChangeSet::default());
    }
    for n in [branch, mid, leaf, sibling] {
        assert!(store.is_connected(n), "{n:?} must reconnect on insert_child");
    }

    // Promoting `mid` directly onto `sibling` while dropping `branch` keeps `mid` and `leaf`
    // connected while disconnecting `branch`.
    {
        let mut tx = store.tx();
        tx.set_children(sibling, &[mid]);
        tx.commit_into(&mut ChangeSet::default());
    }
    assert!(store.is_live(branch) && !store.is_connected(branch));
    assert!(store.is_connected(mid) && store.is_connected(leaf));

    // Moving a connected subtree into a disconnected parent disconnects the entire subtree.
    {
        let mut tx = store.tx();
        tx.insert_child(branch, 0, mid);
        tx.commit_into(&mut ChangeSet::default());
    }
    for n in [branch, mid, leaf] {
        assert!(store.is_live(n) && !store.is_connected(n));
    }

    // Re-attach then remove: removed nodes are neither live nor connected, and slot reuse starts disconnected.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[sibling, branch]);
        tx.commit_into(&mut ChangeSet::default());
    }
    assert!(store.is_connected(branch) && store.is_connected(mid) && store.is_connected(leaf));
    {
        let mut tx = store.tx();
        tx.remove(branch);
        tx.commit_into(&mut ChangeSet::default());
    }
    for n in [branch, mid, leaf] {
        assert!(!store.is_live(n));
        assert!(!store.is_connected(n));
    }
    let recycled = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.commit_into(&mut ChangeSet::default());
        n
    };
    assert!(store.is_live(recycled));
    assert!(!store.is_connected(recycled));
}

#[test]
fn wire_round_trip_preserves_connected_flags() {
    use nativeview_store::wire::{WireDecoder, WireEncoder};

    let mut src = NodeStore::new();
    let mut rep = NodeStore::replica();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    let mut rep_changes = ChangeSet::default();
    let mut buf = Vec::new();

    // Frame 1: mix of connected subtree and detached live subtree.
    let (conn_parent, conn_child, det_parent, det_child) = {
        let mut tx = src.tx();
        let cp = tx.create();
        let cc = tx.create();
        let dp = tx.create();
        let dc = tx.create();
        tx.set_children(cp, &[cc]);
        tx.set_children(dp, &[dc]);
        tx.set_children(NodeId::ROOT, &[cp]);
        tx.commit_into(&mut changes);
        (cp, cc, dp, dc)
    };
    enc.encode(&src, &changes, &mut buf);
    {
        let mut tx = rep.tx();
        dec.apply(&mut tx, &buf).expect("frame 1");
        tx.commit_into(&mut rep_changes);
    }
    for n in [NodeId::ROOT, conn_parent, conn_child, det_parent, det_child] {
        assert_eq!(rep.is_connected(n), src.is_connected(n), "frame 1 mismatch for {n:?}");
    }
    assert!(rep.is_connected(NodeId::ROOT));
    assert!(rep.is_connected(conn_parent) && rep.is_connected(conn_child));
    assert!(!rep.is_connected(det_parent) && !rep.is_connected(det_child));

    // Frame 2: swap which subtree is connected under ROOT.
    {
        let mut tx = src.tx();
        tx.set_children(NodeId::ROOT, &[det_parent]);
        tx.commit_into(&mut changes);
    }
    buf.clear();
    enc.encode(&src, &changes, &mut buf);
    {
        let mut tx = rep.tx();
        dec.apply(&mut tx, &buf).expect("frame 2");
        tx.commit_into(&mut rep_changes);
    }
    for n in [NodeId::ROOT, conn_parent, conn_child, det_parent, det_child] {
        assert_eq!(rep.is_connected(n), src.is_connected(n), "frame 2 mismatch for {n:?}");
    }
    assert!(!rep.is_connected(conn_parent) && !rep.is_connected(conn_child));
    assert!(rep.is_connected(det_parent) && rep.is_connected(det_child));

    // Keyframe encode_full into a brand-new replica preserves exact connectivity.
    let mut full_rep = NodeStore::replica();
    let mut full_dec = WireDecoder::default();
    buf.clear();
    enc.encode_full(&src, &mut buf);
    {
        let mut tx = full_rep.tx();
        full_dec.apply(&mut tx, &buf).expect("keyframe");
        tx.commit_into(&mut rep_changes);
    }
    for n in [NodeId::ROOT, conn_parent, conn_child, det_parent, det_child] {
        assert_eq!(full_rep.is_connected(n), src.is_connected(n), "keyframe mismatch for {n:?}");
    }
}

#[test]
fn deep_chain_beyond_max_tree_depth_propagates_connected_and_roundtrips_wire() {
    use nativeview_store::wire::{WireDecoder, WireEncoder};

    const CHAIN_LEN: usize = 520;
    let mut src = NodeStore::new();
    let mut rep = NodeStore::replica();
    let mut enc = WireEncoder::default();
    let mut dec = WireDecoder::default();
    let mut changes = ChangeSet::default();
    let mut rep_changes = ChangeSet::default();
    let mut buf = Vec::new();

    // Build a 520-node disconnected chain (> MAX_TREE_DEPTH = 512), then attach at ROOT.
    let chain: Vec<NodeId> = {
        let mut tx = src.tx();
        let nodes: Vec<NodeId> = (0..CHAIN_LEN).map(|_| tx.create()).collect();
        for w in nodes.windows(2) {
            tx.set_children(w[0], &[w[1]]);
        }
        for &n in &nodes {
            assert!(!tx.store().is_connected(n), "unattached chain must stay disconnected");
        }
        tx.set_children(NodeId::ROOT, &[nodes[0]]);
        tx.commit_into(&mut changes);
        nodes
    };
    for (depth, &n) in chain.iter().enumerate() {
        assert!(src.is_connected(n), "depth {depth} must be connected after attach");
    }

    enc.encode(&src, &changes, &mut buf);
    {
        let mut tx = rep.tx();
        dec.apply(&mut tx, &buf).expect("deep attach frame");
        tx.commit_into(&mut rep_changes);
    }
    for (depth, &n) in chain.iter().enumerate() {
        assert!(rep.is_connected(n), "replica depth {depth} must be connected after attach");
    }

    // Detach the chain root: all 520 nodes (including depths >= 512) must become disconnected.
    {
        let mut tx = src.tx();
        tx.detach_child(chain[0]);
        tx.commit_into(&mut changes);
    }
    for (depth, &n) in chain.iter().enumerate() {
        assert!(src.is_live(n), "depth {depth} must stay live on detach");
        assert!(!src.is_connected(n), "depth {depth} must be disconnected after detach");
    }

    buf.clear();
    enc.encode(&src, &changes, &mut buf);
    {
        let mut tx = rep.tx();
        dec.apply(&mut tx, &buf).expect("deep detach frame");
        tx.commit_into(&mut rep_changes);
    }
    for (depth, &n) in chain.iter().enumerate() {
        assert!(rep.is_live(n), "replica depth {depth} must stay live on detach");
        assert!(!rep.is_connected(n), "replica depth {depth} must be disconnected after detach");
    }

    // Re-attach and verify keyframe encode_full parity across the full 520-node depth.
    {
        let mut tx = src.tx();
        tx.insert_child(NodeId::ROOT, 0, chain[0]);
        tx.commit_into(&mut changes);
    }
    for (depth, &n) in chain.iter().enumerate() {
        assert!(src.is_connected(n), "depth {depth} must reconnect on re-attach");
    }
    let mut full_rep = NodeStore::replica();
    let mut full_dec = WireDecoder::default();
    buf.clear();
    enc.encode_full(&src, &mut buf);
    {
        let mut tx = full_rep.tx();
        full_dec.apply(&mut tx, &buf).expect("deep keyframe");
        tx.commit_into(&mut rep_changes);
    }
    for (depth, &n) in chain.iter().enumerate() {
        assert!(full_rep.is_connected(n), "keyframe replica depth {depth} must be connected");
    }
}

#[test]
fn root_cannot_be_reparented_via_set_children_or_insert_child() {
    let mut store = NodeStore::new();
    let (detached_parent, connected_parent, child) = {
        let mut tx = store.tx();
        let dp = tx.create();
        let cp = tx.create();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[cp]);
        tx.commit_into(&mut ChangeSet::default());
        (dp, cp, c)
    };

    {
        let mut tx = store.tx();
        assert!(!tx.try_set_children(detached_parent, &[NodeId::ROOT]));
        assert!(!tx.try_set_children(detached_parent, &[child, NodeId::ROOT]));
        assert!(!tx.try_set_children(connected_parent, &[NodeId::ROOT]));
        assert!(!tx.try_set_children(NodeId::ROOT, &[NodeId::ROOT]));
        tx.set_children(detached_parent, &[NodeId::ROOT]);
        tx.insert_child(detached_parent, 0, NodeId::ROOT);
        tx.append_child(detached_parent, NodeId::ROOT);
        tx.insert_child(connected_parent, 0, NodeId::ROOT);
        tx.insert_child(NodeId::ROOT, 0, NodeId::ROOT);
        tx.commit_into(&mut ChangeSet::default());
    }

    assert_eq!(store.parent(NodeId::ROOT), None);
    assert!(store.is_connected(NodeId::ROOT));
    assert!(store.children(detached_parent).is_empty());
    assert!(store.children(connected_parent).is_empty());
    assert!(!store.is_connected(detached_parent));
    assert!(!store.is_connected(child));
    assert_eq!(store.children(NodeId::ROOT), &[connected_parent]);
}

/// A host may have to look after a view that it shows somewhere else next.
#[test]
fn a_node_that_was_shown_and_leaves_its_parent_is_named() {
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut tx = store.tx();
    let [left, right, view, inner, hidden] = [(); 5].map(|()| tx.create());
    tx.set_children(view, &[inner]);
    tx.set_children(left, &[view]);
    tx.set_children(NodeId::ROOT, &[left, right]);
    tx.commit_into(&mut changes);
    assert_eq!(changes.moved, [], "all of it is new");
    let mut step = |f: &dyn Fn(&mut nativeview_store::Transaction<'_>)| {
        let mut tx = store.tx();
        f(&mut tx);
        tx.commit_into(&mut changes);
        changes.moved.clone()
    };
    assert_eq!(step(&|tx| tx.set_children(right, &[view])), [view], "by the list of another parent");
    assert_eq!(step(&|tx| tx.append_child(left, view)), [view], "one by one");
    assert_eq!(step(&|tx| tx.set_children(NodeId::ROOT, &[right, left])), [], "another order is no other parent");
    assert_eq!(step(&|tx| tx.insert_child(NodeId::ROOT, 0, left)), []);
    assert_eq!(step(&|tx| tx.set_children(left, &[])), [view], "nowhere");
    assert_eq!(step(&|tx| tx.append_child(right, view)), [], "it was not shown");
    assert_eq!(step(&|tx| tx.detach_child(view)), [view]);
    assert_eq!(step(&|tx| tx.append_child(hidden, view)), [], "from nowhere to nowhere");
    assert_eq!(step(&|_| {}), []);
}

/// The order in which a program changes the tree says nothing about what was shown.
#[test]
fn a_node_is_named_also_when_what_is_around_it_has_left_before() {
    let moves: [(&str, fn(&mut nativeview_store::Transaction<'_>, NodeId, NodeId, NodeId)); 4] = [
        ("the new parent first", |tx, new, view, _| {
            tx.set_children(new, &[view]);
            tx.set_children(NodeId::ROOT, &[new]);
        }),
        ("the old parent first", |tx, new, view, _| {
            tx.set_children(NodeId::ROOT, &[new]);
            tx.set_children(new, &[view]);
        }),
        ("the old parent first, then one by one", |tx, new, view, old| {
            tx.detach_child(old);
            tx.append_child(NodeId::ROOT, new);
            tx.append_child(new, view);
        }),
        ("the old parent first, and the view waits in between", |tx, new, view, old| {
            tx.set_children(NodeId::ROOT, &[new]);
            tx.set_children(old, &[]);
            tx.append_child(new, view);
        }),
    ];
    for (name, change) in moves {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let [old, inner, view] = [(); 3].map(|()| tx.create());
        tx.set_children(old, &[view]);
        tx.set_children(view, &[inner]);
        tx.set_children(NodeId::ROOT, &[old]);
        tx.commit_into(&mut changes);
        let mut tx = store.tx();
        let new = tx.create();
        let added = tx.create();
        tx.append_child(old, added);
        change(&mut tx, new, view, old);
        tx.append_child(new, added);
        tx.remove(old);
        tx.commit_into(&mut changes);
        assert_eq!(changes.moved, [view], "{name}: {:?}", changes.moved);
        assert!(!changes.moved.contains(&inner), "{name}: it has the same parent");
        assert!(!changes.moved.contains(&added), "{name}: it is new");
    }
}
