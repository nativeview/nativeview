use nativeview_abi::NodeId;
use nativeview_engine::{resolve_focus_recovery, snapshot_focus_anchor, FocusAnchor, FocusRecoveryResult};
use nativeview_store::{ChangeSet, NodeStore, Transaction};
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::semantics::StaticSemanticOracle;
use nativeview_tables::tables::{register_core_tables, Interaction};

/// A keyless re-render replaces the focused node's whole document subtree (a Markdown task
/// checkbox toggle rebuilding `MarkdownView`): focus moves to the replacement at the same
/// child-index path, not to the first focusable of the new subtree (the heading anchor).
#[test]
fn focus_recovery_follows_the_replacement_at_the_same_path_after_a_subtree_rebuild() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    // root -> host -> doc -> [anchor, list -> [item -> checkbox] x3]; returns (doc, checkboxes).
    let build = |tx: &mut Transaction<'_>| {
        let doc = tx.create();
        let anchor = tx.create();
        tx.edit::<Interaction>(anchor).focusable(true);
        let list = tx.create();
        let mut items = Vec::new();
        let mut boxes = Vec::new();
        for _ in 0..3 {
            let item = tx.create();
            let cb = tx.create();
            tx.edit::<Interaction>(cb).focusable(true);
            tx.set_children(item, &[cb]);
            items.push(item);
            boxes.push(cb);
        }
        tx.set_children(list, &items);
        tx.set_children(doc, &[anchor, list]);
        (doc, boxes)
    };
    let (host, old_doc, old_boxes) = {
        let mut tx = store.tx();
        let host = tx.create();
        let (doc, boxes) = build(&mut tx);
        tx.set_children(host, &[doc]);
        tx.set_children(NodeId::ROOT, &[host]);
        tx.commit_into(&mut changes);
        (host, doc, boxes)
    };

    let mut anchor = FocusAnchor::default();
    let mut scratch = Vec::with_capacity(32);
    snapshot_focus_anchor(&store, &StaticSemanticOracle, &mut anchor, Some(old_boxes[2]), FocusModality::Keyboard, &mut scratch);
    let new_boxes = {
        let mut tx = store.tx();
        let (doc, boxes) = build(&mut tx);
        tx.set_children(host, &[doc]);
        tx.remove(old_doc);
        tx.commit_into(&mut changes);
        boxes
    };
    let res = resolve_focus_recovery(&store, &StaticSemanticOracle, &mut anchor, FocusModality::Keyboard, None, None, &mut scratch);
    assert_eq!(
        res,
        FocusRecoveryResult::Moved {
            previous: Some(old_boxes[2]),
            next: new_boxes[2],
            modality: FocusModality::Programmatic,
            focus_visible: true,
        }
    );
}
