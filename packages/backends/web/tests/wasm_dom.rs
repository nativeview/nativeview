//! Real headless-Chrome `wasm32` integration tests for `WebBackend` live DOM sync,
//! LIS keyed child diffing, top-down structural SSR hydration, delegated DOM events,
//! composite fast-lane updates, and scoped island isolation.
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_dom`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::{EventBatchBuf, InteractionEvent, NodeId, ScrollEvent};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore, Rgba};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRelations, FlexDirection, Interaction,
    Layout, MaintainVisibleContentPosition, Scroll, ScrollAxes, TextContent, Visual,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

fn make_mount_container(id: &str) -> web_sys::Element {
    register_core_tables();
    let doc = web_sys::window()
        .expect("window")
        .document()
        .expect("document");
    if let Some(existing) = doc.get_element_by_id(id) {
        existing.remove();
    }
    let root = doc.create_element("div").expect("create div");
    root.set_id(id);
    doc.body()
        .expect("body")
        .append_child(&root)
        .expect("append mount root");
    root
}

fn query_node(root: &web_sys::Element, id: NodeId) -> Option<web_sys::Element> {
    root.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw()))
        .expect("querySelector")
}

#[wasm_bindgen_test]
fn dom_mount_composite_fast_lane_and_unmount() {
    let container = make_mount_container("nv-wasm-dom-mount");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let box_id = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<TextContent>(n).text("Hello Chrome");
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Visual>(n)
            .background(Rgba::rgb(12, 34, 56))
            .opacity(0.75);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial commit");

    let el = query_node(&container, box_id).expect("mounted element");
    assert_eq!(el.text_content().as_deref(), Some("Hello Chrome"));
    assert!(
        !el.class_name().is_empty(),
        "Hybrid CSS class must be applied on mounted element"
    );

    // Composite-only opacity update must hit the composite fast lane without rebuilding classes.
    let before_hits = backend.composite_fast_lane_hits();
    let before_rebuilds = backend.full_style_rebuilds();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(box_id).opacity(0.4);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("opacity update");
    assert!(
        backend.composite_fast_lane_hits() > before_hits,
        "opacity-only change must hit composite fast lane"
    );
    assert_eq!(
        backend.full_style_rebuilds(),
        before_rebuilds,
        "composite-only update must not trigger full style rebuild"
    );

    // Removing the node must detach it from the live DOM.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(box_id);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove commit");
    assert!(query_node(&container, box_id).is_none());

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_lis_keyed_child_reorder_preserves_element_identities() {
    let container = make_mount_container("nv-wasm-dom-lis");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (list_id, items) = {
        let mut tx = store.tx();
        let list = tx.create();
        let a = tx.create();
        let b = tx.create();
        let c = tx.create();
        let d = tx.create();
        let e = tx.create();
        for (id, label) in [(a, "A"), (b, "B"), (c, "C"), (d, "D"), (e, "E")] {
            tx.edit::<TextContent>(id).text(label);
        }
        tx.set_children(list, &[a, b, c, d, e]);
        tx.set_children(NodeId::ROOT, &[list]);
        tx.commit_into(&mut changes);
        (list, [a, b, c, d, e])
    };
    backend.commit(&store, &changes).expect("mount list");

    let original_els: Vec<web_sys::Element> = items
        .iter()
        .map(|&id| query_node(&container, id).expect("item element"))
        .collect();

    // Reorder [a, b, c, d, e] -> [d, a, e, c, b] and assert DOM order + identical DOM nodes.
    let reordered = [items[3], items[0], items[4], items[2], items[1]];
    {
        let mut tx = store.tx();
        tx.set_children(list_id, &reordered);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("reorder list");

    let list_el = query_node(&container, list_id).expect("list element");
    let children = list_el.child_nodes();
    assert_eq!(children.length(), 5);
    let expected_indices = [3usize, 0, 4, 2, 1];
    for (dom_pos, &orig_idx) in expected_indices.iter().enumerate() {
        let actual = children.item(dom_pos as u32).expect("child at pos");
        assert!(
            actual.is_same_node(Some(original_els[orig_idx].as_ref())),
            "reordered child at {dom_pos} must reuse original DOM element {orig_idx}"
        );
    }

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_ssr_hydration_adopts_existing_elements_without_mismatches() {
    let container = make_mount_container("nv-wasm-dom-hydrate");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (title_id, body_id) = {
        let mut tx = store.tx();
        let title = tx.create();
        let body = tx.create();
        tx.edit::<TextContent>(title).text("Hydrated Title");
        tx.edit::<TextContent>(body).text("Server Body");
        tx.edit::<Visual>(title).background(Rgba::rgb(20, 40, 80));
        tx.set_children(NodeId::ROOT, &[title, body]);
        tx.commit_into(&mut changes);
        (title, body)
    };

    // 1. Render SSR HTML on the server side and inject it into the live browser container.
    let ssr_backend = WebBackend::new();
    let ssr = ssr_backend.render_ssr(&store);
    container.set_inner_html(&ssr.html);

    let ssr_title = query_node(&container, title_id).expect("SSR title node");
    let ssr_body = query_node(&container, body_id).expect("SSR body node");
    assert_eq!(ssr_title.text_content().as_deref(), Some("Hydrated Title"));

    // 2. Hydrate in place and confirm zero replaced nodes + identical DOM element adoption.
    let mut live = WebBackend::hydrate_into(container.clone());
    live.commit(&store, &changes).expect("hydrate commit");
    let report = live.hydration_report();
    assert!(report.hydrated, "hydration must complete: {report:?}");
    assert_eq!(
        report.replaced_nodes, 0,
        "hydration must adopt SSR DOM with 0 replaced nodes: {report:?}"
    );
    assert!(
        report.adopted_nodes >= 2,
        "must adopt hydrated nodes: {report:?}"
    );

    let adopted_title = query_node(&container, title_id).expect("adopted title");
    let adopted_body = query_node(&container, body_id).expect("adopted body");
    assert!(adopted_title.is_same_node(Some(ssr_title.as_ref())));
    assert!(adopted_body.is_same_node(Some(ssr_body.as_ref())));

    // 3. Subsequent reactive mutation updates the adopted SSR element directly.
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(body_id)
            .text("Updated After Hydration");
        tx.commit_into(&mut changes);
    }
    live.commit(&store, &changes)
        .expect("post-hydration update");
    assert_eq!(
        ssr_body.text_content().as_deref(),
        Some("Updated After Hydration")
    );

    drop(live);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_delegated_press_event_and_scoped_island_ids() {
    let container = make_mount_container("nv-wasm-dom-events");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone()).with_id_scope("island-7");

    let btn_id = {
        let mut tx = store.tx();
        let btn = tx.create();
        tx.edit::<TextContent>(btn).text("Tap Me");
        tx.set_resource(
            btn,
            Accessibility::RELATIONS,
            Some(&AriaRelations {
                controls: "panel-1".into(),
                labelled_by: "heading-1".into(),
                ..AriaRelations::default()
            }),
        );
        tx.edit::<Interaction>(btn).listen(InteractionEvent::Press);
        tx.set_children(NodeId::ROOT, &[btn]);
        tx.commit_into(&mut changes);
        btn
    };
    backend.commit(&store, &changes).expect("mount button");

    let btn_el = query_node(&container, btn_id).expect("button element");
    assert_eq!(
        btn_el.get_attribute("aria-controls").as_deref(),
        Some("island-7--panel-1"),
        "island scope must prefix aria-controls IDREF"
    );
    assert_eq!(
        btn_el.get_attribute("aria-labelledby").as_deref(),
        Some("island-7--heading-1"),
        "island scope must prefix aria-labelledby IDREF"
    );

    btn_el
        .dyn_ref::<web_sys::HtmlElement>()
        .expect("HtmlElement")
        .click();

    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    assert!(
        batch
            .events()
            .iter()
            .any(|ev| ev.node == btn_id && ev.event == InteractionEvent::Press.event_id()),
        "delegated click must emit Press event for button NodeId"
    );

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn scrollsnapchange_dispatches_scroll_snap_event_lazily() {
    let container = make_mount_container("nv-scroll-snap-test");
    let mut backend = WebBackend::mount_into(container.clone());
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (scroller, child) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let child = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .paging(true)
            .listen(ScrollEvent::Snap);
        tx.edit::<Layout>(child)
            .width(Length::points(900.0))
            .height(Length::points(200.0))
            .flex_shrink(0.0);
        tx.set_children(sc, &[child]);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, child)
    };
    backend.commit(&store, &changes).expect("mount snap scroller");
    let sc_el = query_node(&container, scroller).expect("scroller el");
    let child_el = query_node(&container, child).expect("child el");
    sc_el.set_scroll_left(300);

    // Non-bubbling scrollsnapchange on inner child must NOT misattribute to outer scroller.
    let inner_ev = web_sys::Event::new("scrollsnapchange").expect("inner scrollsnapchange");
    let _ = child_el.dispatch_event(&inner_ev);
    let mut inner_batch = EventBatchBuf::new();
    backend.drain_events(&mut inner_batch);
    assert!(
        inner_batch.as_validated().iter().all(|e| e.scroll_event() != Some(ScrollEvent::Snap)),
        "nested child scrollsnapchange must not misattribute to outer listening container"
    );

    let snap_ev = web_sys::Event::new("scrollsnapchange").expect("scrollsnapchange");
    let _ = sc_el.dispatch_event(&snap_ev);
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    let found = batch.as_validated().iter().find(|e| {
        e.node() == scroller && e.scroll_event() == Some(ScrollEvent::Snap)
    });
    let ev = found.expect("scrollsnapchange must emit ScrollEvent::Snap");
    assert_eq!(ev.x(), sc_el.scroll_left() as f32);

    drop(backend);
    container.remove();
}

#[path = "wasm_dom/scroll_anchor.rs"]
mod scroll_anchor;

#[path = "wasm_dom/scroll_probe.rs"]
mod scroll_probe;

#[path = "wasm_dom/focus.rs"]
mod focus;

#[path = "wasm_dom/decorations.rs"]
mod decorations;

#[path = "wasm_dom/hit_outset.rs"]
mod hit_outset;

#[path = "wasm_dom/keys_outside.rs"]
mod keys_outside;

#[path = "wasm_dom/menu_requests.rs"]
mod menu_requests;

#[path = "wasm_dom/press_modifiers.rs"]
mod press_modifiers;

#[path = "wasm_dom/surface_overlay.rs"]
mod surface_overlay;

#[path = "wasm_dom/moved_scroll.rs"]
mod moved_scroll;
