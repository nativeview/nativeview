//! Lists: items announce their position ("2 of 3") derived from their list, markers stay out of
//! the tree, explicit `SetSemantics` wins, and edits renumber.

use nativeview_tables::tables::GeneratedText;

use super::*;

fn node(update: &accesskit::TreeUpdate, bridge: &AccessKitTreeBridge, id: NodeId) -> Option<accesskit::Node> {
    let ak = bridge.encode_store_node_id(id);
    update.nodes.iter().find(|(n, _)| *n == ak).map(|(_, n)| n.clone())
}

fn item(tx: &mut nativeview_store::Transaction<'_>, label: &str) -> (NodeId, NodeId) {
    let [li, marker, text] = [(); 3].map(|_| tx.create());
    tx.set_children(li, &[marker, text]);
    tx.edit::<Accessibility>(li).role(Some(AriaRole::ListItem));
    tx.edit::<TextContent>(marker).generated(GeneratedText::ListMarker);
    tx.edit::<Accessibility>(marker).hidden(true);
    tx.edit::<TextContent>(text).text(label);
    (li, marker)
}

#[test]
fn list_items_expose_position_and_size_and_markers_stay_hidden() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    let (a, am) = item(&mut tx, "a");
    let (b, _) = item(&mut tx, "b");
    let (c, _) = item(&mut tx, "c");
    tx.set_children(list, &[a, b, c]);
    tx.edit::<crate::SetSemantics>(c).pos_in_set(9).set_size(9);
    tx.commit_into(&mut changes);

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = MapGeo::new(1.0);
    let full = bridge.build_full_tree_update(&store, &geo, "App");
    assert_eq!(node(&full, &bridge, list).unwrap().role(), Role::List);
    let an = node(&full, &bridge, a).unwrap();
    assert_eq!(an.role(), Role::ListItem);
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(3)));
    let bn = node(&full, &bridge, b).unwrap();
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(3)));
    let cn = node(&full, &bridge, c).unwrap();
    assert_eq!((cn.position_in_set(), cn.size_of_set()), (Some(8), Some(9)), "explicit SetSemantics wins");
    assert!(node(&full, &bridge, am).is_none(), "the marker is not announced");

    // Hiding an item renumbers the rest.
    let mut tx = store.tx();
    tx.edit::<Layout>(a).display(Display::None);
    tx.commit_into(&mut changes);
    let delta = bridge.sync_changes(&store, &changes, &geo, "App", false).expect("update");
    let bn = node(&delta, &bridge, b).expect("b re-emitted");
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(0), Some(2)), "b, c remain");

    // A role flip on one sibling renumbers the others through the targeted path.
    let mut tx = store.tx();
    tx.edit::<Layout>(a).display(nativeview_tables::tables::Display::Flex);
    tx.commit_into(&mut changes);
    let _ = bridge.sync_changes(&store, &changes, &geo, "App", false);
    let mut tx = store.tx();
    tx.edit::<Accessibility>(b).role(Some(AriaRole::Group));
    tx.commit_into(&mut changes);
    let delta = bridge.sync_changes(&store, &changes, &geo, "App", false).expect("update");
    let an = node(&delta, &bridge, a).expect("a re-emitted");
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(2)), "a, c remain");
}
