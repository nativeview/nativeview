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

/// A view with something that scrolls, in a parent.
struct Page {
    mount: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    parent: NodeId,
    view: NodeId,
    scrollers: [NodeId; 2],
}

impl Page {
    fn new(name: &str) -> Self {
        let mount = make_mount_container(name);
        let mut backend = WebBackend::mount_into(mount.clone());
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let [parent, view] = [(); 2].map(|()| tx.create());
        let scrollers = [(); 2].map(|()| {
            let [scroller, content] = [(); 2].map(|()| tx.create());
            tx.edit::<Layout>(scroller).width(Length::points(200.0)).height(Length::points(100.0)).flex_direction(FlexDirection::Column);
            tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
            tx.edit::<Layout>(content).height(Length::points(1_000.0)).flex_shrink(0.0);
            tx.set_children(scroller, &[content]);
            scroller
        });
        tx.set_children(view, &scrollers);
        tx.set_children(parent, &[view]);
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.commit_into(&mut changes);
        backend.commit(&store, &changes).expect("mounted");
        let page = Self { mount, backend, store, parent, view, scrollers };
        page.element(0).set_scroll_top(300);
        page.element(1).set_scroll_top(200);
        page
    }

    fn commit(&mut self, change: impl FnOnce(&mut nativeview_store::Transaction<'_>)) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        change(&mut tx);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
    }

    fn element(&self, at: usize) -> web_sys::Element {
        query_node(&self.mount, self.scrollers[at]).expect("scroller")
    }

    fn offsets(&self) -> [i32; 2] {
        [0, 1].map(|at| self.element(at).scroll_top())
    }
}

#[wasm_bindgen_test]
fn a_container_comes_back_also_when_the_old_parent_leaves_first() {
    for remove_old in [true, false] {
        let mut page = Page::new("nv-wasm-dom-moved-scroll-order");
        let (parent, view) = (page.parent, page.view);
        page.commit(|tx| {
            let next = tx.create();
            tx.set_children(NodeId::ROOT, &[next]);
            tx.set_children(next, &[view]);
            if remove_old {
                tx.remove(parent);
            }
        });
        assert_eq!(page.offsets(), [300, 200], "remove_old: {remove_old}");
    }
}

#[wasm_bindgen_test]
fn a_request_for_a_container_that_is_nowhere_wins_when_it_comes_back() {
    let mut page = Page::new("nv-wasm-dom-moved-scroll-request");
    let (view, [asked, _]) = (page.view, page.scrollers);
    page.commit(|tx| tx.detach_child(view));
    page.commit(|tx| {
        tx.edit::<Scroll>(asked).requested_scroll_y(Some(50.0)).requested_scroll_seq(1);
    });
    page.commit(|tx| {
        tx.edit::<Layout>(view).width(Length::points(210.0));
    });
    page.commit(|tx| tx.append_child(NodeId::ROOT, view));
    assert_eq!(page.offsets(), [50, 200]);
}

#[wasm_bindgen_test]
fn nested_scrollers_keep_both_axes_across_a_move() {
    let mut page = Page::new("nv-wasm-dom-moved-scroll-nested");
    let (parent, view, outer) = (page.parent, page.view, page.scrollers[0]);
    let mut inner = NodeId::ROOT;
    page.commit(|tx| {
        let [sc, content] = [(); 2].map(|()| tx.create());
        tx.edit::<Layout>(sc).width(Length::points(120.0)).height(Length::points(80.0)).flex_shrink(0.0).flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Both);
        tx.edit::<Layout>(content).width(Length::points(900.0)).height(Length::points(900.0)).flex_shrink(0.0);
        tx.set_children(sc, &[content]);
        tx.append_child(outer, sc);
        inner = sc;
    });
    let inner_el = query_node(&page.mount, inner).expect("inner");
    inner_el.set_scroll_top(70);
    inner_el.set_scroll_left(33);
    page.commit(|tx| {
        let next = tx.create();
        tx.set_children(NodeId::ROOT, &[next]);
        tx.set_children(next, &[view]);
        tx.remove(parent);
    });
    let inner_el = query_node(&page.mount, inner).expect("inner");
    assert_eq!((page.offsets()[0], inner_el.scroll_top(), inner_el.scroll_left()), (300, 70, 33));
}

/// Safari has no `moveBefore`.
#[wasm_bindgen_test]
fn another_order_keeps_every_place_in_a_browser_that_cannot_move_elements() {
    struct RestoreMoveBefore;
    impl Drop for RestoreMoveBefore {
        fn drop(&mut self) {
            let _ = js_sys::eval("if ('nvMoveBefore' in window) { Element.prototype.moveBefore = window.nvMoveBefore; delete window.nvMoveBefore; }");
            nativeview_backend_web::caps::reset_web_caps_cache();
        }
    }
    for can_move in [true, false] {
        let _restore = (!can_move).then(|| {
            js_sys::eval("window.nvMoveBefore = Element.prototype.moveBefore; delete Element.prototype.moveBefore;").expect("eval");
            RestoreMoveBefore
        });
        nativeview_backend_web::caps::reset_web_caps_cache();
        let mut page = Page::new("nv-wasm-dom-moved-scroll-siblings");
        let (view, [first, second]) = (page.view, page.scrollers);
        page.commit(|tx| tx.set_children(view, &[second, first]));
        let offsets = page.offsets();
        drop(_restore);
        assert_eq!(offsets, [300, 200], "moveBefore: {can_move}");
    }
}
