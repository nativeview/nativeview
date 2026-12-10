//! The replica scene: rows mirrored with real ids, structure from DOM chains, removal and reuse.

use nativeview_engine::ext::gesture::PointerPhase::{Down, Up};
use nativeview_gestures::{GestureNodeFlags as F, GestureTable, NodeGestures, TapConfig};
use nativeview_store::NodeId;

use super::{Fx, photo, taps};
use crate::{GestureScene, RowChange};

#[test]
fn rows_mirror_with_the_apps_node_ids_and_count() {
    let mut f = Fx::new();
    {
        let core = f.system.lock();
        let scene = core.scene();
        assert_eq!(scene.rows(), 3);
        assert!(
            scene
                .flags(f.card)
                .unwrap()
                .contains(F::HAS_PINCH | F::HAS_ROTATE | F::HAS_PAN_X)
        );
        assert!(
            scene
                .flags(f.button)
                .unwrap()
                .contains(F::HAS_MULTI_TAP | F::HAS_TAP)
        );
        assert_eq!(scene.flags(f.plain), None);
    }
    // Removing a subtree removes the rows inside it.
    let card = f.card;
    f.commit(|tx| tx.remove(card));
    let core = f.system.lock();
    assert_eq!(core.scene().rows(), 1);
    assert_eq!(
        core.scene().flags(f.button),
        None,
        "descendant row removed with the subtree"
    );
    assert!(core.scene().flags(f.row).is_some());
}

#[test]
fn sync_reports_graph_and_flag_changes_and_skips_identical_rows() {
    let f = Fx::new();
    let mut scene = GestureScene::default();
    assert_eq!(scene.sync(&f.store, f.card), RowChange::Graph);
    assert_eq!(scene.sync(&f.store, f.card), RowChange::None, "same row");
    let mut store = f.store;
    let mut tx = store.tx();
    let flags = tx.store().try_row::<GestureTable>(f.card).unwrap().flags();
    tx.edit::<GestureTable>(f.card)
        .flags(flags.difference(F::AUTO_TOUCH_ACTION));
    tx.commit_into(&mut Default::default());
    assert_eq!(scene.sync(&store, f.card), RowChange::Flags);
    let mut tx = store.tx();
    taps().compile().unwrap().write(&mut tx, f.card);
    tx.commit_into(&mut Default::default());
    assert_eq!(scene.sync(&store, f.card), RowChange::Graph);
    assert_eq!(scene.rows(), 1);
    let mut tx = store.tx();
    tx.detach::<GestureTable>(f.card);
    tx.commit_into(&mut Default::default());
    assert_eq!(
        scene.sync(&store, f.card),
        RowChange::Graph,
        "a detached row is a removal"
    );
    assert_eq!((scene.rows(), scene.remove(f.card)), (0, false));
}

#[test]
fn chains_link_replica_parents_and_follow_reparenting() {
    let mut f = Fx::new();
    let (card, button, row) = (f.card, f.button, f.row);
    let parents = |f: &Fx, ids: &[NodeId]| -> Vec<Option<NodeId>> {
        let core = f.system.lock();
        ids.iter()
            .map(|&n| core.scene().store().parent(n))
            .collect()
    };
    // Nest the row inside the button: a three-node chain links on the contact's down.
    f.commit(|tx| tx.append_child(button, row));
    assert_eq!(f.chain(row).ids(), [row, button, card]);
    f.touch(Down, 1, 0, [10.0, 10.0], row);
    assert_eq!(
        parents(&f, &[row, button, card]),
        [Some(button), Some(card), None]
    );
    f.touch(Up, 1, 10, [10.0, 10.0], row);
    // Move the button out of the card: the next chain makes the button a replica root.
    f.commit(|tx| tx.append_child(NodeId::ROOT, button));
    assert_eq!(f.chain(row).ids(), [row, button]);
    f.touch(Down, 2, 400, [10.0, 10.0], row);
    assert_eq!(parents(&f, &[row, button]), [Some(button), None]);
    f.touch(Up, 2, 410, [10.0, 10.0], row);
    // Invert the nesting (card inside row inside button): relinking never forms a cycle.
    f.commit(|tx| tx.append_child(row, card));
    assert_eq!(f.chain(card).ids(), [card, row, button]);
    f.touch(Down, 3, 800, [10.0, 10.0], card);
    assert_eq!(
        parents(&f, &[card, row, button]),
        [Some(row), Some(button), None]
    );
}

#[test]
fn a_removed_node_index_reused_by_a_new_node_mirrors_the_new_generation() {
    let mut f = Fx::new();
    let row = f.row;
    f.commit(|tx| tx.remove(row));
    let mut fresh = NodeId::NULL;
    f.commit(|tx| {
        fresh = tx.create();
        tx.append_child(NodeId::ROOT, fresh);
        NodeGestures::new()
            .gesture(TapConfig::new())
            .compile()
            .unwrap()
            .write(tx, fresh);
    });
    let core = f.system.lock();
    assert_eq!(core.scene().flags(row), None, "the old id stays dead");
    assert!(core.scene().flags(fresh).unwrap().contains(F::HAS_TAP));
    assert_eq!(core.scene().rows(), 3);
    drop(core);
    // A row on the root itself (the root is never removed, only its row).
    f.commit(|tx| photo().compile().unwrap().write(tx, NodeId::ROOT));
    assert_eq!(f.system.lock().scene().rows(), 4);
    f.commit(|tx| tx.detach::<GestureTable>(NodeId::ROOT));
    let core = f.system.lock();
    assert_eq!(core.scene().rows(), 3);
    assert!(core.scene().store().is_live(NodeId::ROOT));
}

#[test]
fn removing_the_roots_row_keeps_its_gesture_descendants_linked() {
    let mut f = Fx::new();
    let (card, button) = (f.card, f.button);
    f.commit(|tx| photo().compile().unwrap().write(tx, NodeId::ROOT));
    f.touch(Down, 1, 0, [100.0, 100.0], button);
    f.take();
    assert_eq!(f.system.lock().scene().store().parent(card), Some(NodeId::ROOT));
    f.commit(|tx| tx.detach::<GestureTable>(NodeId::ROOT));
    let core = f.system.lock();
    assert_eq!(core.scene().flags(NodeId::ROOT), None);
    assert_eq!(core.scene().store().parent(card), Some(NodeId::ROOT), "still linked");
    assert!(core.scene().flags(button).is_some() && !core.engine().is_idle());
}
