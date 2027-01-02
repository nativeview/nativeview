//! A container keeps its place when it moves to another parent, and when it is shown nowhere for a while. Browsers forget it.

use nativeview_tables::tables::Display;

use super::*;

#[wasm_bindgen_test]
fn a_container_that_moves_or_waits_comes_back_where_it_was() {
    let mount = make_mount_container("nv-wasm-dom-moved-scroll");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(mount.clone());
    let mut tx = store.tx();
    let [first, view, scroller, content] = [(); 4].map(|()| tx.create());
    tx.edit::<Layout>(scroller).width(Length::points(200.0)).height(Length::points(100.0)).flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    tx.edit::<Layout>(content).height(Length::points(1_000.0)).flex_shrink(0.0);
    tx.set_children(scroller, &[content]);
    tx.set_children(view, &[scroller]);
    tx.set_children(first, &[view]);
    tx.set_children(NodeId::ROOT, &[first]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("mounted");
    let el = query_node(&mount, scroller).expect("scroller");
    el.set_scroll_top(300);

    // The old parent goes in the same commit in which a new one comes.
    let mut tx = store.tx();
    let second = tx.create();
    tx.set_children(second, &[view]);
    tx.set_children(NodeId::ROOT, &[second]);
    tx.remove(first);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("moved");
    assert_eq!((el.is_connected(), el.scroll_top()), (true, 300), "in another parent");

    let mut tx = store.tx();
    tx.detach_child(view);
    tx.remove(second);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("taken out");
    assert!(!el.is_connected());
    let mut tx = store.tx();
    let third = tx.create();
    tx.set_children(third, &[view]);
    tx.set_children(NodeId::ROOT, &[third]);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("back");
    assert_eq!((el.is_connected(), el.scroll_top()), (true, 300), "after it was nowhere");

    // It moves to a parent that is not shown yet.
    let mut tx = store.tx();
    let fourth = tx.create();
    tx.edit::<Layout>(fourth).display(Display::None);
    tx.set_children(fourth, &[view]);
    tx.set_children(NodeId::ROOT, &[fourth]);
    tx.remove(third);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("hidden");
    let mut tx = store.tx();
    tx.edit::<Layout>(fourth).display(Display::Flex);
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("shown");
    assert_eq!(el.scroll_top(), 300, "once it is shown");

    // Somebody scrolls on: an old place does not come back.
    el.set_scroll_top(120);
    let mut tx = store.tx();
    tx.edit::<Layout>(content).height(Length::points(900.0));
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("changed");
    assert_eq!(el.scroll_top(), 120);
}
