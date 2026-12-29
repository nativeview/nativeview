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

#[test]
fn aria_hidden_until_found_visibility_hidden_inert_and_nested_lists_renumber_cleanly() {
    use nativeview_tables::tables::{Interaction, Visibility, Visual};

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let list = tx.create();
    tx.set_children(NodeId::ROOT, &[list]);
    tx.edit::<Accessibility>(list).role(Some(AriaRole::List)).ordered(true);
    let (a, _) = item(&mut tx, "Alpha");
    let (b, _) = item(&mut tx, "Beta");
    let (c, _) = item(&mut tx, "Gamma");
    let (d, _) = item(&mut tx, "Delta");
    let (e, _) = item(&mut tx, "Epsilon");
    let (f, _) = item(&mut tx, "Zeta");
    tx.set_children(list, &[a, b, c, d, e, f]);

    // Hide b via aria-hidden, c via until_found, d via visibility:hidden, e via inert.
    tx.edit::<Accessibility>(b).hidden(true);
    tx.edit::<Accessibility>(c).until_found(true);
    tx.edit::<Visual>(d).visibility(Visibility::Hidden);
    tx.edit::<Interaction>(e).inert(true);

    // Nested list inside `a` counts independently (with its own aria-hidden item).
    let nested = tx.create();
    tx.edit::<Accessibility>(nested).role(Some(AriaRole::List));
    let (na, _) = item(&mut tx, "Sub A");
    let (nb, _) = item(&mut tx, "Sub B hidden");
    let (nc, _) = item(&mut tx, "Sub C");
    tx.edit::<Accessibility>(nb).hidden(true);
    tx.set_children(nested, &[na, nb, nc]);
    tx.append_child(a, nested);
    tx.commit_into(&mut changes);

    let mut bridge = AccessKitTreeBridge::new();
    bridge.activate();
    let geo = MapGeo::new(1.0);
    let full = bridge.build_full_tree_update(&store, &geo, "App");

    // Only `a` and `f` are visible in outer list -> 0/2 and 1/2.
    for hidden in [b, c, d, e, nb] {
        assert!(node(&full, &bridge, hidden).is_none(), "hidden item {hidden:?} must be omitted");
    }
    let an = node(&full, &bridge, a).expect("a");
    let fn_ = node(&full, &bridge, f).expect("f");
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(2)));
    assert_eq!((fn_.position_in_set(), fn_.size_of_set()), (Some(1), Some(2)));

    // Nested list counts independently -> na = 0/2, nc = 1/2.
    let nan = node(&full, &bridge, na).expect("na");
    let ncn = node(&full, &bridge, nc).expect("nc");
    assert_eq!((nan.position_in_set(), nan.size_of_set()), (Some(0), Some(2)));
    assert_eq!((ncn.position_in_set(), ncn.size_of_set()), (Some(1), Some(2)));

    // Unhide `b` (aria-hidden -> false): outer list updates to 0/3, 1/3, 2/3.
    let mut tx = store.tx();
    tx.edit::<Accessibility>(b).hidden(false);
    tx.commit_into(&mut changes);
    let delta = bridge.sync_changes(&store, &changes, &geo, "App", false).expect("renumber");
    let an = node(&delta, &bridge, a).expect("a updated");
    let bn = node(&delta, &bridge, b).expect("b entered");
    let fn_ = node(&delta, &bridge, f).expect("f updated");
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(3)));
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(3)));
    assert_eq!((fn_.position_in_set(), fn_.size_of_set()), (Some(2), Some(3)));

    // Unhide `d` via incremental `Visual::visibility(Visibility::Visible)`:
    // must NOT be dropped as composite-only; must renumber all visible siblings to 0..4 / 4!
    let mut tx = store.tx();
    tx.edit::<Visual>(d).visibility(Visibility::Visible);
    tx.commit_into(&mut changes);
    let delta2 = bridge
        .sync_changes(&store, &changes, &geo, "App", false)
        .expect("incremental Visual::visibility(Visible) must emit TreeUpdate");
    let an = node(&delta2, &bridge, a).expect("a updated");
    let bn = node(&delta2, &bridge, b).expect("b updated");
    let dn = node(&delta2, &bridge, d).expect("d entered");
    let fn_ = node(&delta2, &bridge, f).expect("f updated");
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(4)));
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(4)));
    assert_eq!((dn.position_in_set(), dn.size_of_set()), (Some(2), Some(4)));
    assert_eq!((fn_.position_in_set(), fn_.size_of_set()), (Some(3), Some(4)));

    // Re-hide `d` via incremental `Visual::visibility(Visibility::Hidden)`:
    // must omit `d` and renumber back to 0..3 / 3!
    let mut tx = store.tx();
    tx.edit::<Visual>(d).visibility(Visibility::Hidden);
    tx.commit_into(&mut changes);
    let delta3 = bridge
        .sync_changes(&store, &changes, &geo, "App", false)
        .expect("incremental Visual::visibility(Hidden) must emit TreeUpdate");
    assert!(node(&delta3, &bridge, d).is_none(), "re-hidden d omitted");
    let an = node(&delta3, &bridge, a).expect("a re-updated");
    let bn = node(&delta3, &bridge, b).expect("b re-updated");
    let fn_ = node(&delta3, &bridge, f).expect("f re-updated");
    assert_eq!((an.position_in_set(), an.size_of_set()), (Some(0), Some(3)));
    assert_eq!((bn.position_in_set(), bn.size_of_set()), (Some(1), Some(3)));
    assert_eq!((fn_.position_in_set(), fn_.size_of_set()), (Some(2), Some(3)));
}
