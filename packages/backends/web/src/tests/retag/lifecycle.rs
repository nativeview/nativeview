use super::*;

#[test]
fn retag_lifecycle_detaches_before_mirror_replay_and_gates_unchanged_sync_in_o1() {
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.retag_detach", storage = "sparse")]
    struct RetagDetach {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.retag_canvas", storage = "sparse")]
    struct RetagCanvas {
        #[effect(paint)]
        ops: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.retag_changed", storage = "sparse")]
    struct RetagChanged {
        #[effect(paint)]
        v: u32,
    }

    struct DetachSys;
    impl WebTableSystem for DetachSys {
        fn slot(&self) -> TableSlot { RetagDetach::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, node: NodeId, _: u32) {
            ctx.set_attr(node, "data-webview", "1");
            ctx.set_inner_html(node, "<p>stale</p>".into());
        }
    }
    struct CanvasSys;
    impl WebTableSystem for CanvasSys {
        fn slot(&self) -> TableSlot { RetagCanvas::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            let ops = store.row::<RetagCanvas>(node).ops();
            ctx.set_attr(node, "data-nv-draw-ops", &ops.to_string());
        }
    }
    struct ChangedSys;
    impl WebTableSystem for ChangedSys {
        fn slot(&self) -> TableSlot { RetagChanged::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            let v = store.row::<RetagChanged>(node).v();
            ctx.set_attr(node, "data-changed", &format!("v{v}"));
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut renderer = WebStoreRenderer::new()
        .with_table_system(DetachSys)
        .with_table_system(CanvasSys)
        .with_table_system(ChangedSys);

    // Frame 1: attach all 3 plugins onto `n`.
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<RetagDetach>(n).v(1);
        tx.edit::<RetagCanvas>(n).ops(3);
        tx.edit::<RetagChanged>(n).v(1);
        tx.commit_into(&mut changes);
        n
    };
    renderer.commit(&store, &changes).unwrap();

    // Frame 2: same-frame retag where RetagDetach detaches, RetagChanged mutates, and RetagCanvas
    // remains attached & unchanged.
    {
        let mut tx = store.tx();
        tx.detach::<RetagDetach>(n);
        tx.edit::<RetagChanged>(n).v(2);
        tx.commit_into(&mut changes);
    }
    let mut live: HashMap<NodeId, MockEl> = HashMap::default();
    live.insert(n, MockEl::default());
    let mut synced_slots: Vec<(TableSlot, NodeId)> = Vec::new();
    renderer.commit_plugins_active_with(
        &store,
        &changes,
        None,
        #[cfg(target_arch = "wasm32")]
        None,
        Some(&live),
        &[n],
        |sys, nid, _, _| synced_slots.push((sys.slot(), nid)),
    );

    let el = live.get(&n).unwrap();
    let replayed = el.attrs.borrow();
    // 1) Detached plugin's attr and innerHTML MUST NOT touch the fresh retagged element.
    assert!(
        !replayed.iter().any(|(k, _)| k == "data-webview"),
        "detached plugin must be purged before mirror replay: {replayed:?}"
    );
    assert!(
        el.inner_html.borrow().is_empty(),
        "detached plugin innerHTML must not be replayed onto fresh retagged element"
    );
    // Remaining attached plugins' mirrors WERE replayed.
    assert!(replayed.iter().any(|(k, v)| k == "data-nv-draw-ops" && v == "3"));
    // Step 2 committed RetagChanged to v2 in the authoritative mirror.
    assert_eq!(
        renderer.plugin_attrs(n),
        &[
            ("data-nv-draw-ops".to_string(), "3".to_string()),
            ("data-changed".to_string(), "v2".to_string()),
        ]
    );
    // 2) Step 2b sync ran ONCE for unchanged RetagCanvas, and SKIPPED RetagChanged (committed in Step 2)
    //    and RetagDetach (detached in Step 1).
    assert_eq!(
        synced_slots,
        vec![(RetagCanvas::slot(), n)],
        "only unchanged attached plugins must run sync_retagged_element"
    );

    // Frame 3: consecutive retag frame where RetagCanvas mutates and RetagChanged (which was
    // committed in Frame 2) is unchanged -> proves `retag_committed_scratch.clear()` resets per frame!
    {
        let mut tx = store.tx();
        tx.edit::<RetagCanvas>(n).ops(7);
        tx.commit_into(&mut changes);
    }
    let mut live3: HashMap<NodeId, MockEl> = HashMap::default();
    live3.insert(n, MockEl::default());
    synced_slots.clear();
    renderer.commit_plugins_active_with(
        &store,
        &changes,
        None,
        #[cfg(target_arch = "wasm32")]
        None,
        Some(&live3),
        &[n],
        |sys, nid, _, _| synced_slots.push((sys.slot(), nid)),
    );
    assert_eq!(
        synced_slots,
        vec![(RetagChanged::slot(), n)],
        "consecutive retag frame must clear prior scratch so unchanged RetagChanged syncs once and changed RetagCanvas is skipped"
    );
    assert!(
        live3
            .get(&n)
            .unwrap()
            .attrs
            .borrow()
            .iter()
            .any(|(k, v)| k == "data-changed" && v == "v2"),
        "Frame 3 mirror replay must copy RetagChanged's v2 onto fresh retagged element"
    );
    assert_eq!(
        renderer.plugin_attrs(n),
        &[
            ("data-nv-draw-ops".to_string(), "7".to_string()),
            ("data-changed".to_string(), "v2".to_string()),
        ]
    );
}
