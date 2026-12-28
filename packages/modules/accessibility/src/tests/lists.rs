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

#[test]
fn media_and_state_hidden_items_excluded_from_accesskit_set_position() {
    struct CascadedGeo {
        hidden: std::collections::HashSet<NodeId>,
    }
    impl crate::geometry::A11yGeometryProvider for CascadedGeo {
        fn layout_rect(&self, _id: NodeId) -> Option<nativeview_engine::LayoutRect> { None }
        fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
            self.hidden.contains(&id)
                || store.try_row::<Layout>(id).is_some_and(|l| l.display() == Display::None)
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    let (a, _) = item(&mut tx, "a");
    let (b, _) = item(&mut tx, "b");
    let (c, _) = item(&mut tx, "c");
    tx.set_children(list, &[a, b, c]);
    tx.commit_into(&mut changes);

    // Hide `b` only via cascaded geometry (`@media` / state rule), leaving `Layout::display` untouched.
    let mut geo = CascadedGeo { hidden: [b].into_iter().collect() };
    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let full = bridge.build_full_tree_update(&store, &geo, "App");
    assert!(node(&full, &bridge, b).is_none(), "cascaded-hidden item is omitted");
    let an = node(&full, &bridge, a).unwrap();
    let cn = node(&full, &bridge, c).unwrap();
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(2)));
    assert_eq!((cn.position_in_set(), cn.size_of_set()), (Some(1), Some(2)));

    // Unhiding `b` via cascade + passing dirty list/siblings triggers structural sync & renumbers.
    geo.hidden.clear();
    changes = ChangeSet::default();
    let delta = bridge
        .sync_changes_with_dirty(&store, &changes, &geo, "App", &[list, a, b, c], false)
        .expect("update after unhide");
    let bn = node(&delta, &bridge, b).expect("b enters tree");
    let cn = node(&delta, &bridge, c).expect("c renumbered");
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(3)));
    assert_eq!((cn.position_in_set(), cn.size_of_set()), (Some(2), Some(3)));
}

#[test]
fn partial_set_semantics_falls_back_to_computed_list_field() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    let (a, _) = item(&mut tx, "a");
    let (b, _) = item(&mut tx, "b");
    let (c, _) = item(&mut tx, "c");
    tx.set_children(list, &[a, b, c]);
    // Override only `pos_in_set` on `a` (set_size = 0 -> computed 3).
    tx.edit::<crate::SetSemantics>(a).pos_in_set(5);
    // Override only `set_size` on `b` (pos_in_set = 0 -> computed 2 -> AccessKit 1).
    tx.edit::<crate::SetSemantics>(b).set_size(10);
    // Neither field set on `c` (both 0 -> computed 3 of 3 -> AccessKit 2 of 3).
    tx.edit::<crate::SetSemantics>(c);
    tx.commit_into(&mut changes);

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = MapGeo::new(1.0);
    let full = bridge.build_full_tree_update(&store, &geo, "App");
    let an = node(&full, &bridge, a).unwrap();
    let bn = node(&full, &bridge, b).unwrap();
    let cn = node(&full, &bridge, c).unwrap();
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(4), Some(3)));
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(10)));
    assert_eq!((cn.position_in_set(), cn.size_of_set()), (Some(2), Some(3)));
}
