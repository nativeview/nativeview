use super::*;

#[test]
fn cross_slot_plugin_ownership_protects_other_slot_attrs() {
    use nativeview_store::{NvTable, TableSlot};
    use crate::{WebSystemCommitCtx, WebTableSystem};

    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.owner_a", storage = "sparse")]
    struct OwnerA {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.owner_b", storage = "sparse")]
    struct OwnerB {
        #[effect(paint)]
        v: u32,
    }

    struct SysA;
    impl WebTableSystem for SysA {
        fn slot(&self) -> TableSlot { OwnerA::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            if store.row::<OwnerA>(node).v() == 1 {
                ctx.set_attr(node, "data-shared", "a");
            } else {
                ctx.remove_attr(node, "data-shared");
            }
        }
    }
    struct SysB;
    impl WebTableSystem for SysB {
        fn slot(&self) -> TableSlot { OwnerB::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            if store.row::<OwnerB>(node).v() == 1 {
                ctx.set_attr(node, "data-shared", "b");
            } else {
                ctx.remove_attr(node, "data-shared");
            }
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    web.register_table_system(SysA);
    web.register_table_system(SysB);

    // Order 1: SysB commits first, then SysA overwrites both, then SysA removes/clears -> SysB's exact values restore!
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<OwnerB>(n).v(1);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<OwnerA>(n).v(1);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(web.renderer().plugin_attrs(n), &[("data-shared".to_string(), "a".to_string())]);

    {
        let mut tx = store.tx();
        tx.edit::<OwnerA>(n).v(2);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[("data-shared".to_string(), "b".to_string())],
        "removing attr from SysA must restore SysB's exact value"
    );

    // Order 2: SysA sets again, then SysB detaches -> SysA's exact values restore!
    {
        let mut tx = store.tx();
        tx.edit::<OwnerA>(n).v(1);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.detach::<OwnerB>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(web.renderer().plugin_attrs(n), &[("data-shared".to_string(), "a".to_string())]);

    // Detaching SysA too cleans everything.
    {
        let mut tx = store.tx();
        tx.detach::<OwnerA>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert!(web.renderer().plugin_attrs(n).is_empty());
}

#[test]
fn three_plugin_write_sequence_precedence_and_non_owner_guard() {
    use nativeview_store::{NvTable, TableSlot};
    use crate::{WebSystemCommitCtx, WebTableSystem};

    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.seq_a", storage = "sparse")]
    struct SeqA {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.seq_b", storage = "sparse")]
    struct SeqB {
        #[effect(paint)]
        v: u32,
    }
    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "web.test.seq_c", storage = "sparse")]
    struct SeqC {
        #[effect(paint)]
        v: u32,
    }

    struct SysSeqA;
    impl WebTableSystem for SysSeqA {
        fn slot(&self) -> TableSlot { SeqA::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            match store.row::<SeqA>(node).v() {
                1 => {
                    ctx.set_attr(node, "data-shared", "a");
                    ctx.set_attr(node, "aria-label", "plugin-a-label");
                }
                2 => {
                    ctx.set_attr(node, "data-shared", "a2");
                }
                3 => {
                    ctx.set_attr(node, "data-k1", "a1");
                    ctx.set_attr(node, "data-k2", "a2");
                }
                _ => {
                    ctx.remove_attr(node, "data-shared");
                    ctx.remove_attr(node, "aria-label");
                }
            }
        }
    }
    struct SysSeqB;
    impl WebTableSystem for SysSeqB {
        fn slot(&self) -> TableSlot { SeqB::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            match store.row::<SeqB>(node).v() {
                1 => {
                    ctx.set_attr(node, "data-shared", "b");
                }
                2 => {
                    // Non-owner removal attempts on another plugin's attrs.
                    ctx.remove_attr(node, "data-shared");
                    ctx.remove_attr(node, "aria-label");
                    ctx.remove_attr(node, "data-unowned");
                }
                3 => {
                    ctx.set_attr(node, "data-k1", "b1");
                    ctx.set_attr(node, "data-k2", "b2");
                }
                4 => {
                    ctx.retain_slot_attrs(node, |k| k == "data-k1");
                }
                5 => {
                    ctx.retain_slot_attrs(node, |_| false);
                }
                _ => {}
            }
        }
    }
    struct SysSeqC;
    impl WebTableSystem for SysSeqC {
        fn slot(&self) -> TableSlot { SeqC::slot() }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _: u32) {
            match store.row::<SeqC>(node).v() {
                1 => {
                    ctx.set_attr(node, "data-shared", "c");
                }
                2 => {
                    ctx.set_attr(node, "data-shared", "c2");
                }
                3 => {
                    ctx.set_attr(node, "data-k1", "c1");
                }
                _ => {
                    ctx.remove_attr(node, "data-shared");
                }
            }
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut web = WebBackend::new();
    web.register_table_system(SysSeqA);
    web.register_table_system(SysSeqB);
    web.register_table_system(SysSeqC);

    // 1. A writes "a" + "aria-label", C writes "c"; non-owner B remove_attr
    //    must leave both plugin-owned attrs and C's live values completely untouched.
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<SeqA>(n).v(1);
        tx.commit_into(&mut changes);
        n
    };
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqC>(n).v(1);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqB>(n).v(2);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "c".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ],
        "non-owner B remove_attr must leave C's data-shared and A's aria-label exact and leak-free"
    );

    // 2. Real 3-plugin max-seq tiebreak (all three live: A < B < C):
    //    detaching C must restore B (NOT registry-first A!), then detaching B restores A.
    {
        let mut tx = store.tx();
        tx.edit::<SeqB>(n).v(1);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqC>(n).v(2);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "c2".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ]
    );

    {
        let mut tx = store.tx();
        tx.detach::<SeqC>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "b".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ],
        "detaching C with A < B < C must restore B (max seq), not registry-first A"
    );

    // 3. Non-registry write order (B < A2 < C): detaching C must restore A2 (max seq), not B!
    {
        let mut tx = store.tx();
        tx.edit::<SeqA>(n).v(2);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqC>(n).v(1);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "c".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ]
    );
    {
        let mut tx = store.tx();
        tx.detach::<SeqC>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "a2".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ],
        "detaching C with B < A2 < C must restore A2 (max seq), not B"
    );

    // Detaching older owner B must leave newer owner A2 intact; detaching A cleans everything.
    {
        let mut tx = store.tx();
        tx.detach::<SeqB>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n),
        &[
            ("data-shared".to_string(), "a2".to_string()),
            ("aria-label".to_string(), "plugin-a-label".to_string()),
        ]
    );
    {
        let mut tx = store.tx();
        tx.detach::<SeqA>(n);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert!(web.renderer().plugin_attrs(n).is_empty());

    // 4. `retain_slot_attrs` across 3 plugins (A < B < C on data-k1, A < B on data-k2):
    let n2 = {
        let mut tx = store.tx();
        let n2 = tx.create();
        tx.set_children(NodeId::ROOT, &[n, n2]);
        tx.edit::<SeqA>(n2).v(3);
        tx.commit_into(&mut changes);
        n2
    };
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqB>(n2).v(3);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    {
        let mut tx = store.tx();
        tx.edit::<SeqC>(n2).v(3);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n2),
        &[
            ("data-k1".to_string(), "c1".to_string()),
            ("data-k2".to_string(), "b2".to_string()),
        ]
    );

    // B retains only data-k1 -> drops data-k2 (restores A's "a2"), leaves data-k1 ("c1") intact.
    {
        let mut tx = store.tx();
        tx.edit::<SeqB>(n2).v(4);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n2),
        &[
            ("data-k1".to_string(), "c1".to_string()),
            ("data-k2".to_string(), "a2".to_string()),
        ]
    );

    // B drops data-k1 too -> C is newer than B, so data-k1 MUST stay "c1" (not regress to "a1")!
    {
        let mut tx = store.tx();
        tx.edit::<SeqB>(n2).v(5);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n2),
        &[
            ("data-k1".to_string(), "c1".to_string()),
            ("data-k2".to_string(), "a2".to_string()),
        ]
    );

    // Detaching C restores A's "a1".
    {
        let mut tx = store.tx();
        tx.detach::<SeqC>(n2);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).unwrap();
    assert_eq!(
        web.renderer().plugin_attrs(n2),
        &[
            ("data-k1".to_string(), "a1".to_string()),
            ("data-k2".to_string(), "a2".to_string()),
        ]
    );
}
