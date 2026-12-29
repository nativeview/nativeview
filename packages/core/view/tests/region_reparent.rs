//! End-to-end tests for [`ChildGroupTree`] O(1) reparenting, root-only `parent: NodeId` storage,
//! dynamic `ChildTarget::region` parent resolution across live control flow (`Show`, `MatchSwitch`,
//! `For`, `ForKeyedRange`, `KeepAliveSwitch`, `ErrorBoundary`), `ensure_root_from_store`, atomic
//! `try_commit_dirty_parents`, and zero-allocation steady-state reparenting (`CountingAlloc`).
#![allow(clippy::drop_non_drop)]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_reactive::{
    Signal, create_effect_with_payload_in_scope, current_scope_id, throw_ui_error, untrack,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, TextContent, register_core_tables};
use nativeview_test_support::{count_allocs, install_counting_allocator};
use nativeview_view::{
    BranchUpdate, ChildGroupTree, ChildTarget, CommitError, ErrorBoundary, For, ForKeyed,
    KeepAliveSwitch, LeafNode, MatchSwitch, MountCx, Node, NodeRef, ReactiveSurface, RegionChild,
    RegionId, ReparentError, RetainPolicy, Show, Text, View, ViewFn, with_mount_cx,
};

install_counting_allocator!();

fn find_by_test_id(store: &NodeStore, id: &str) -> Option<NodeId> {
    store.live_nodes().find(|&n| {
        store
            .try_row::<DebugId>(n)
            .is_some_and(|r| r.test_id() == id)
    })
}

fn texts_under(store: &NodeStore, parent: NodeId) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<NodeId> = store.children(parent).iter().copied().rev().collect();
    while let Some(n) = stack.pop() {
        if let Some(t) = store.try_row::<TextContent>(n) {
            out.push(t.text().to_owned());
        }
        for &c in store.children(n).iter().rev() {
            stack.push(c);
        }
    }
    out
}

struct CapturedGroup<V> {
    slot: Rc<Cell<Option<RegionId>>>,
    inner: V,
}

impl<V: View + 'static> View for CapturedGroup<V> {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let group = target.push_group(cx);
        self.slot.set(Some(group));
        let mut sub = ChildTarget::region(group, target.token_palette());
        self.inner.mount(cx, &mut sub);
    }
}

fn mount_reparent_harness<V: View + 'static>(
    build_control: impl FnOnce() -> V + 'static,
) -> (ReactiveSurface, Signal<bool>) {
    register_core_tables();
    let trigger_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let trigger_out = Rc::clone(&trigger_slot);
    let group_slot: Rc<Cell<Option<RegionId>>> = Rc::new(Cell::new(None));

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let do_reparent = Signal::new(false);
        trigger_slot.set(Some(do_reparent));
        let dst_ref = NodeRef::new();

        let grp_ref = Rc::clone(&group_slot);
        let reparent_effect = ViewFn::new(
            move |_cx: &mut MountCx<'_>, _target: &mut ChildTarget<'_>| {
                let scope = current_scope_id();
                create_effect_with_payload_in_scope(scope, move |payload| {
                    if !do_reparent.get() {
                        return;
                    }
                    untrack(|| {
                        let _ = with_mount_cx(payload, |cx| {
                            let group = grp_ref.get().expect("captured control group");
                            let dst = dst_ref.get().expect("dst container node");
                            let existing: Vec<NodeId> = cx.store().children(dst).to_vec();
                            let dst_root = cx.regions_mut().ensure_root_from_store(dst, &existing);
                            cx.regions_mut()
                                .reparent_group(group, dst_root, None)
                                .expect("reparent control group to dst");
                        });
                    });
                });
            },
        );

        Node::new()
            .test_id("root")
            .child(Node::new().test_id("src").child(CapturedGroup {
                slot: Rc::clone(&group_slot),
                inner: build_control(),
            }))
            .child(
                Node::new()
                    .test_id("dst")
                    .node_ref(dst_ref)
                    .child(Text("dst-static")),
            )
            .child(reparent_effect)
    });

    surface.reconcile(FrameId(1));
    let trigger = trigger_out.get().expect("reparent trigger");
    (surface, trigger)
}

#[test]
fn reparenting_live_show_routes_future_toggles_to_new_parent() {
    let show_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let show_out = Rc::clone(&show_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let on = Signal::new(true);
        show_sig.set(Some(on));
        Show::new(on, || Text("shown-on")).fallback(|| Text("shown-off"))
    });
    let on = show_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["shown-on"]);
    assert_eq!(texts_under(surface.store(), dst), vec!["dst-static"]);

    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "shown-on"]
    );

    surface.run_in_runtime(|| on.set(false));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "shown-off"]
    );

    surface.run_in_runtime(|| on.set(true));
    surface.reconcile(FrameId(4));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "shown-on"]
    );
}

#[test]
fn reparenting_live_match_switch_routes_future_branches_to_new_parent() {
    let mode_sig: Rc<Cell<Option<Signal<u8>>>> = Rc::new(Cell::new(None));
    let mode_out = Rc::clone(&mode_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let mode = Signal::new(0u8);
        mode_sig.set(Some(mode));
        MatchSwitch::new(move || match mode.get() {
            0 => BranchUpdate::Replace(Text("arm-0")),
            1 => BranchUpdate::Replace(Text("arm-1")),
            _ => BranchUpdate::Replace(Text("arm-other")),
        })
    });
    let mode = mode_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["arm-0"]);
    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "arm-0"]
    );

    surface.run_in_runtime(|| mode.set(1));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "arm-1"]
    );
}

#[test]
fn reparenting_live_for_and_retained_rows_routes_updates_to_new_parent() {
    let items_sig: Rc<Cell<Option<Signal<Vec<u32>>>>> = Rc::new(Cell::new(None));
    let items_out = Rc::clone(&items_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let items = Signal::new(vec![1u32, 2]);
        items_sig.set(Some(items));
        For::new(items, |x| *x, |x| Text(format!("row-{x}"))).retain(RetainPolicy::new(4))
    });
    let items = items_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["row-1", "row-2"]);
    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "row-1", "row-2"]
    );

    surface.run_in_runtime(|| items.set(vec![2, 3]));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "row-2", "row-3"]
    );

    surface.run_in_runtime(|| items.set(vec![3, 1, 2]));
    surface.reconcile(FrameId(4));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "row-3", "row-1", "row-2"]
    );
}

#[test]
fn reparenting_live_for_keyed_range_routes_window_slides_to_new_parent() {
    type RangeSignalSlot = Rc<Cell<Option<Signal<(u32, u32)>>>>;
    let range_sig: RangeSignalSlot = Rc::new(Cell::new(None));
    let range_out = Rc::clone(&range_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let range = Signal::new((0u32, 2u32));
        range_sig.set(Some(range));
        ForKeyed::range(
            move || {
                let (s, e) = range.get();
                (s as usize)..(e as usize)
            },
            |idx| Text(format!("item-{idx}")),
        )
    });
    let range = range_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["item-0", "item-1"]);
    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "item-0", "item-1"]
    );

    surface.run_in_runtime(|| range.set((1, 4)));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "item-1", "item-2", "item-3"]
    );
}

#[test]
fn reparenting_live_keep_alive_switch_routes_tab_switches_to_new_parent() {
    let tab_sig: Rc<Cell<Option<Signal<u8>>>> = Rc::new(Cell::new(None));
    let tab_out = Rc::clone(&tab_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let tab = Signal::new(0u8);
        tab_sig.set(Some(tab));
        KeepAliveSwitch::new(tab, |&k: &u8| Text(format!("tab-{k}"))).retain(RetainPolicy::new(3))
    });
    let tab = tab_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["tab-0"]);
    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "tab-0"]
    );

    surface.run_in_runtime(|| tab.set(1));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    let dst_texts = texts_under(surface.store(), dst);
    assert!(dst_texts.contains(&"tab-0".to_owned()) && dst_texts.contains(&"tab-1".to_owned()));
}

#[test]
fn reparenting_live_error_boundary_routes_fallback_to_new_parent() {
    let boom_sig: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let boom_out = Rc::clone(&boom_sig);
    let (mut surface, reparent) = mount_reparent_harness(move || {
        let boom = Signal::new(false);
        boom_sig.set(Some(boom));
        ErrorBoundary::new(
            move || {
                Show::new(boom, || {
                    throw_ui_error("reparented fault");
                    LeafNode::new()
                })
                .fallback(|| Text("healthy"))
            },
            |_report, _reset| Text("caught-fallback"),
        )
    });
    let boom = boom_out.get().unwrap();
    let src = find_by_test_id(surface.store(), "src").unwrap();
    let dst = find_by_test_id(surface.store(), "dst").unwrap();

    assert_eq!(texts_under(surface.store(), src), vec!["healthy"]);
    surface.run_in_runtime(|| reparent.set(true));
    surface.reconcile(FrameId(2));
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "healthy"]
    );

    surface.run_in_runtime(|| boom.set(true));
    surface.reconcile(FrameId(3));
    assert!(texts_under(surface.store(), src).is_empty());
    assert_eq!(
        texts_under(surface.store(), dst),
        vec!["dst-static", "caught-fallback"]
    );
}

#[test]
fn inactive_switch_branch_reparent_marks_zero_dirty_parents() {
    let mut store = NodeStore::new();
    let (parent, child_a, child_b, extra) = {
        let mut tx = store.tx();
        let (p, a, b, e) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        drop(tx);
        (p, a, b, e)
    };

    let mut tree = ChildGroupTree::new();
    let root = tree.create_root_group(parent);
    let (sw, [active_b, inactive_b]) = tree.create_child_switch(root, 0);
    let sub1 = tree.create_child_group(inactive_b);
    let sub2 = tree.create_child_group(inactive_b);
    let leaf_group = tree.create_child_group(sub1);
    tree.push_node(active_b, child_a);
    tree.push_node(leaf_group, child_b);

    {
        let mut tx = store.tx();
        tree.try_commit_dirty_parents(&mut tx).unwrap();
        drop(tx);
    }
    assert!(!tree.has_dirty_parents());
    assert_eq!(tree.active_parent(active_b), Some(parent));
    assert_eq!(tree.active_parent(inactive_b), None);
    assert_eq!(tree.root_parent(inactive_b), Some(parent));
    assert_eq!(tree.active_parent(leaf_group), None);
    assert_eq!(tree.root_parent(leaf_group), Some(parent));

    // Reparenting and pushing within an inactive switch branch marks ZERO parents dirty.
    tree.reparent_group(leaf_group, sub2, Some(0)).unwrap();
    tree.push_node(leaf_group, extra);
    assert!(!tree.has_dirty_parents());

    tree.set_switch_active(sw, 1);
    assert!(tree.has_dirty_parents());
    assert_eq!(tree.active_parent(leaf_group), Some(parent));
    {
        let mut tx = store.tx();
        assert_eq!(tree.try_commit_dirty_parents(&mut tx).unwrap(), 1);
        drop(tx);
    }
    assert_eq!(store.children(parent), &[child_b, extra]);
}

#[test]
fn detaching_survivor_before_remove_parent_root_preserves_it() {
    let mut store = NodeStore::new();
    let (old_parent, new_parent, survivor_node, doomed_node) = {
        let mut tx = store.tx();
        let (op, np, sn, dn) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[op, np]);
        drop(tx);
        (op, np, sn, dn)
    };

    let mut tree = ChildGroupTree::new();
    let old_root = tree.create_root_group(old_parent);
    let survivor = tree.create_child_group(old_root);
    let doomed = tree.create_child_group(old_root);
    tree.push_node(survivor, survivor_node);
    tree.push_node(doomed, doomed_node);

    tree.detach_group(survivor).unwrap();
    assert_eq!(tree.active_parent(survivor), None);
    assert_eq!(tree.root_parent(survivor), None);

    tree.remove_parent_root(old_parent);
    assert_eq!(tree.root_parent(doomed), None);

    let new_root = tree.create_root_group(new_parent);
    tree.reparent_group_to_end(survivor, new_root).unwrap();
    assert_eq!(tree.active_parent(survivor), Some(new_parent));

    let mut collected = Vec::new();
    tree.collect_nodes(&store, survivor, &mut collected);
    assert_eq!(collected, vec![survivor_node]);

    {
        let mut tx = store.tx();
        tree.try_commit_dirty_parents(&mut tx).unwrap();
        drop(tx);
    }
    assert_eq!(store.children(new_parent), &[survivor_node]);
}

#[test]
fn cycle_root_and_switch_branch_reparent_rejected_without_mutation() {
    let mut store = NodeStore::new();
    let (parent, n_a, n_b) = {
        let mut tx = store.tx();
        let (p, a, b) = (tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        drop(tx);
        (p, a, b)
    };

    let mut tree = ChildGroupTree::new();
    let root = tree.create_root_group(parent);
    let a = tree.create_child_group(root);
    let b = tree.create_child_group(a);
    let (sw, [b0, _b1]) = tree.create_child_switch(b, 0);
    tree.push_node(a, n_a);
    tree.push_node(b0, n_b);

    {
        let mut tx = store.tx();
        tree.try_commit_dirty_parents(&mut tx).unwrap();
        drop(tx);
    }
    assert!(!tree.has_dirty_parents());

    assert_eq!(tree.reparent_group(a, a, None), Err(ReparentError::Cycle));
    assert_eq!(tree.reparent_group(a, b, None), Err(ReparentError::Cycle));
    assert_eq!(tree.reparent_group(a, b0, None), Err(ReparentError::Cycle));
    assert_eq!(
        tree.reparent_group(root, b, None),
        Err(ReparentError::CannotReparentRoot)
    );
    assert_eq!(
        tree.detach_group(root),
        Err(ReparentError::CannotReparentRoot)
    );
    assert_eq!(
        tree.reparent_group(b0, root, None),
        Err(ReparentError::CannotReparentSwitchBranch)
    );
    assert_eq!(
        tree.reparent_group(a, sw, None),
        Err(ReparentError::InvalidOwner)
    );
    assert!(!tree.has_dirty_parents());

    let mut out = Vec::new();
    tree.collect_nodes(&store, root, &mut out);
    assert_eq!(out, vec![n_b, n_a]);
}

#[test]
fn ensure_root_from_store_preserves_direct_children_order() {
    let mut store = NodeStore::new();
    let (parent, c1, c2, c3, extra) = {
        let mut tx = store.tx();
        let (p, c1, c2, c3, extra) = (
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
        );
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[c1, c2, c3]);
        drop(tx);
        (p, c1, c2, c3, extra)
    };

    let mut tree = ChildGroupTree::new();
    let root = tree.ensure_root_from_store(parent, store.children(parent));
    assert_eq!(tree.ensure_root_from_store(parent, &[c1]), root);
    assert!(!tree.has_dirty_parents());

    let inserted = tree.create_child_group(root);
    tree.push_node(inserted, extra);
    tree.reparent_group(inserted, root, Some(1)).unwrap();

    {
        let mut tx = store.tx();
        assert_eq!(tree.try_commit_dirty_parents(&mut tx).unwrap(), 1);
        drop(tx);
    }
    assert_eq!(store.children(parent), &[c1, extra, c2, c3]);
}

#[test]
fn try_commit_dirty_parents_atomically_rejects_cycles_duplicates_and_dead_nodes() {
    let mut store = NodeStore::new();
    let (a, b, c, dead) = {
        let mut tx = store.tx();
        let (a, b, c, dead) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.set_children(a, &[c]);
        tx.remove(dead);
        drop(tx);
        (a, b, c, dead)
    };

    let mut tree = ChildGroupTree::new();
    let ra = tree.create_root_group(a);
    let rb = tree.create_root_group(b);
    tree.push_node(ra, b);
    tree.push_node(rb, a);
    {
        let mut tx = store.tx();
        assert!(matches!(
            tree.try_commit_dirty_parents(&mut tx),
            Err(CommitError::Cycle(_))
        ));
        drop(tx);
    }
    assert_eq!(store.children(a), &[c]);
    assert!(store.children(b).is_empty());

    tree.clear_region(ra);
    tree.clear_region(rb);
    tree.push_node(ra, c);
    tree.push_node(rb, dead);
    {
        let mut tx = store.tx();
        assert_eq!(
            tree.try_commit_dirty_parents(&mut tx),
            Err(CommitError::DeadNode(dead))
        );
        drop(tx);
    }
    assert_eq!(store.children(a), &[c]);
    assert!(store.children(b).is_empty());

    tree.clear_region(ra);
    tree.clear_region(rb);
    tree.push_node(ra, c);
    tree.push_node(rb, c);
    {
        let mut tx = store.tx();
        assert_eq!(
            tree.try_commit_dirty_parents(&mut tx),
            Err(CommitError::DuplicateChild(c))
        );
        drop(tx);
    }
    assert_eq!(store.children(a), &[c]);
    assert!(store.children(b).is_empty());

    // Valid acyclic parent-child inversion (a -> [b] becoming b -> [a]) commits cleanly.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[a]);
        tx.set_children(a, &[b]);
        drop(tx);
    }
    tree.clear_region(ra);
    tree.clear_region(rb);
    tree.replace_group_children(rb, &[RegionChild::Node(a)]);
    tree.replace_group_children(ra, &[]);
    {
        let mut tx = store.tx();
        assert_eq!(tree.try_commit_dirty_parents(&mut tx).unwrap(), 2);
        drop(tx);
    }
    assert!(store.children(a).is_empty());
    assert_eq!(store.children(b), &[a]);
}

#[test]
fn steady_state_reparent_and_flush_is_zero_alloc() {
    let mut store = NodeStore::new();
    let (p1, p2, n1, n2) = {
        let mut tx = store.tx();
        let (p1, p2, n1, n2) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[p1, p2]);
        drop(tx);
        (p1, p2, n1, n2)
    };

    let mut tree = ChildGroupTree::new();
    let r1 = tree.create_root_group(p1);
    let r2 = tree.create_root_group(p2);
    let g = tree.create_child_group(r1);
    tree.push_node(g, n1);
    tree.push_node(r2, n2);

    for _ in 0..4 {
        tree.reparent_group(g, r2, Some(0)).unwrap();
        {
            let mut tx = store.tx();
            tree.try_commit_dirty_parents(&mut tx).unwrap();
            drop(tx);
        }
        tree.reparent_group(g, r1, None).unwrap();
        {
            let mut tx = store.tx();
            tree.try_commit_dirty_parents(&mut tx).unwrap();
            drop(tx);
        }
    }

    let (_, pos_allocs) = count_allocs(|| {
        let boxed = Box::new(42usize);
        std::hint::black_box(&*boxed);
    });
    assert!(
        pos_allocs > 0,
        "positive control must observe heap allocation"
    );

    let (_, allocs) = count_allocs(|| {
        for _ in 0..16 {
            tree.reparent_group(g, r2, Some(0)).unwrap();
            {
                let mut tx = store.tx();
                assert_eq!(tree.try_commit_dirty_parents(&mut tx).unwrap(), 2);
                drop(tx);
            }
            tree.reparent_group(g, r1, None).unwrap();
            {
                let mut tx = store.tx();
                assert_eq!(tree.try_commit_dirty_parents(&mut tx).unwrap(), 2);
                drop(tx);
            }
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state reparent_group + try_commit_dirty_parents must allocate 0 times"
    );
}

#[test]
fn detached_group_outliving_freed_and_reused_owner_resolves_to_none() {
    let mut store = NodeStore::new();
    let (p1, p2, n_live) = {
        let mut tx = store.tx();
        let (p1, p2, n) = (tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[p1, p2]);
        (p1, p2, n)
    };

    let mut tree = ChildGroupTree::new();
    let r1 = tree.create_root_group(p1);
    let owner = tree.create_child_group(r1);
    // Detached row group pointing at `owner`, NOT appended to `owner`'s children list.
    let detached = tree.create_detached_group(owner);
    assert_eq!(tree.active_parent(detached), Some(p1));

    // Free `r1` (which frees `owner` and increments its slot generation).
    tree.remove_parent_root(p1);
    assert_eq!(tree.active_parent(detached), None);
    assert_eq!(tree.root_parent(detached), None);

    // Allocate new active groups under `p2`, recycling the freed slot index of `owner`.
    let r2 = tree.create_root_group(p2);
    let reused_a = tree.create_child_group(r2);
    let reused_b = tree.create_child_group(r2);
    tree.push_node(reused_a, n_live);
    assert_eq!(tree.active_parent(reused_a), Some(p2));
    assert_eq!(tree.active_parent(reused_b), Some(p2));

    // Stale `detached` must NEVER alias the recycled active slot under `p2`!
    assert_eq!(tree.active_parent(detached), None);
    assert_eq!(tree.root_parent(detached), None);
    assert_eq!(
        tree.reparent_group(detached, owner, None),
        Err(ReparentError::InvalidOwner)
    );
}

#[test]
fn commit_dirty_parents_commits_valid_siblings_when_one_parent_is_invalid() {
    let mut store = NodeStore::new();
    let (good_parent, bad_parent, good_child, dup_child) = {
        let mut tx = store.tx();
        let (gp, bp, gc, dc) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[gp, bp]);
        (gp, bp, gc, dc)
    };

    let mut tree = ChildGroupTree::new();
    let r_good = tree.create_root_group(good_parent);
    let r_bad = tree.create_root_group(bad_parent);
    tree.push_node(r_good, good_child);
    // Deliberate duplicate child on `bad_parent` fails whole-batch validation.
    tree.push_node(r_bad, dup_child);
    tree.push_node(r_bad, dup_child);

    let committed = {
        let mut tx = store.tx();
        tree.commit_dirty_parents(&mut tx)
    };
    assert_eq!(committed, 1, "valid sibling parent must still commit");
    assert_eq!(store.children(good_parent), &[good_child]);
    assert!(store.children(bad_parent).is_empty());
}

#[test]
fn create_root_group_reuses_existing_root_and_group_children_reject_cycles() {
    let mut store = NodeStore::new();
    let (parent, c1, c2) = {
        let mut tx = store.tx();
        let (p, c1, c2) = (tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[c1]);
        (p, c1, c2)
    };

    let mut tree = ChildGroupTree::new();
    let promoted = tree.ensure_root_from_store(parent, store.children(parent));
    assert_eq!(tree.create_root_group(parent), promoted);

    let g1 = tree.create_child_group(promoted);
    let g2 = tree.create_child_group(g1);
    tree.push_node(g2, c2);

    // Attempting to make ancestor `g1` or self `g2` a child of `g2` must be ignored cleanly.
    tree.append_group_children(g2, &[RegionChild::Group(g1), RegionChild::Group(g2)]);
    tree.replace_group_children(
        g2,
        &[
            RegionChild::Node(c2),
            RegionChild::Group(g1),
            RegionChild::Group(promoted),
        ],
    );

    let mut out = Vec::new();
    tree.collect_nodes(&store, promoted, &mut out);
    assert_eq!(out, vec![c1, c2]);
}

#[test]
fn try_commit_dirty_parents_handles_five_node_inversion_with_non_dirty_ancestor() {
    // Current store: ROOT -> U -> B -> A, ROOT -> Z (plus leaf W). `U` is NOT dirty.
    // Target batch D = {Z, A, B}: Z -> [W], A -> [B], B -> [U].
    // Target graph (ROOT -> Z -> W, A -> B -> U) is strictly acyclic and must commit atomically.
    let mut store = NodeStore::new();
    let (u, b, a, z, w) = {
        let mut tx = store.tx();
        let (u, b, a, z, w) = (
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
            tx.create(),
        );
        tx.set_children(NodeId::ROOT, &[u, z]);
        tx.set_children(u, &[b]);
        tx.set_children(b, &[a]);
        (u, b, a, z, w)
    };

    let mut tree = ChildGroupTree::new();
    let rz = tree.create_root_group(z);
    let ra = tree.create_root_group(a);
    let rb = tree.create_root_group(b);
    tree.push_node(rz, w);
    tree.push_node(ra, b);
    tree.push_node(rb, u);

    let committed = {
        let mut tx = store.tx();
        tree.try_commit_dirty_parents(&mut tx)
            .expect("valid 5-node inversion with non-dirty U must succeed")
    };
    assert_eq!(committed, 3);
    assert_eq!(store.children(z), &[w]);
    assert_eq!(store.children(a), &[b]);
    assert_eq!(store.children(b), &[u]);
    assert!(store.children(u).is_empty());
}
