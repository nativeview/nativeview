//! Real headless-Chrome `wasm32` integration tests for `WebBackend` live DOM sync,
//! LIS keyed child diffing, top-down structural SSR hydration, delegated DOM events,
//! composite fast-lane updates, and scoped island isolation.
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_dom`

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

/// A click without the browser's own press focus, as in Safari.
fn click_without_focus(el: &web_sys::Element, detail: i32) {
    let window = web_sys::window().expect("window");
    let event = web_sys::MouseEvent::new("click").expect("event");
    event.init_mouse_event_with_can_bubble_arg_and_cancelable_arg_and_view_arg_and_detail_arg(
        "click", true, true, Some(&window), detail,
    );
    el.dispatch_event(&event).expect("dispatch");
}

#[wasm_bindgen_test]
fn a_pressed_button_has_focus_also_where_the_browser_gives_it_none() {
    let container = make_mount_container("nv-wasm-dom-press-focus");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    let (button, keeper, other) = {
        let mut tx = store.tx();
        let nodes = [tx.create(), tx.create(), tx.create()];
        for node in nodes {
            tx.edit::<Interaction>(node).focusable(true).listen(InteractionEvent::Press);
        }
        tx.edit::<Interaction>(nodes[1]).keep_focus_on_press(true);
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
        (nodes[0], nodes[1], nodes[2])
    };
    backend.commit(&store, &changes).expect("mount");
    let element = |id| query_node(&container, id).expect("mounted");
    let document = web_sys::window().and_then(|w| w.document()).expect("document");
    let has_focus = |id| document.active_element().is_some_and(|active| active.is_same_node(Some(&element(id))));
    let blur = || {
        let active = document.active_element().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
        let _ = active.expect("an element").blur();
    };

    blur();
    click_without_focus(&element(button), 1);
    assert!(has_focus(button), "a press gives focus");

    blur();
    click_without_focus(&element(button), 0);
    assert!(!has_focus(button), "a click by script does not");

    click_without_focus(&element(keeper), 1);
    assert!(!has_focus(keeper), "`keep_focus_on_press` keeps focus where it was");

    let _ = element(other).dyn_into::<web_sys::HtmlElement>().expect("html").focus();
    click_without_focus(&element(button), 1);
    assert!(has_focus(other), "focus that was put somewhere else stays there");

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_maintain_scroll_vertical_zero_top_scrolled_chrome_no_double_adjust_and_no_echo() {
    let container = make_mount_container("nv-wasm-dom-maintain-v");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)))
            .listen(ScrollEvent::Scroll);
        let mut items = Vec::new();
        for i in 0..20 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("Row {i}"));
            items.push(n);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };
    backend.commit(&store, &changes).expect("initial commit");

    let sc_el = query_node(&container, scroller).expect("scroller el");
    assert_eq!(sc_el.scroll_top(), 0);

    // 1. `scrollTop == 0` prepend: original item 0 stays visually locked at top, scrollTop advances by 100.
    let anchor0 = items[0];
    let anchor0_el = query_node(&container, anchor0).expect("anchor0 el");
    let vis_before = anchor0_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    {
        let mut tx = store.tx();
        let mut head = Vec::new();
        for i in 0..2 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("Pre {i}"));
            head.push(n);
        }
        head.extend_from_slice(&items);
        items = head;
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prepend at scrollTop == 0");
    let vis_after = anchor0_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    assert!(
        (vis_after - vis_before).abs() <= 1.0,
        "scrollTop==0 prepend must preserve visual top: before={vis_before}, after={vis_after}"
    );
    assert!(
        (sc_el.scroll_top() - 100).abs() <= 1,
        "scrollTop==0 prepend must advance scrollTop to 100, got {}",
        sc_el.scroll_top()
    );

    // Verify programmatic scroll guard suppresses echo scroll event at the newly written offset.
    let ev = web_sys::Event::new("scroll").expect("scroll event");
    let _ = sc_el.dispatch_event(&ev);
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    assert!(
        !batch
            .events()
            .iter()
            .any(|e| e.node == scroller && e.event == ScrollEvent::Scroll.event_id()),
        "maintainVisibleContentPosition compensation must not echo ScrollEvent::Scroll"
    );

    // 2. Scrolled prepend with Chrome `overflow-anchor: auto`: must advance by 1x (120px), NOT 2x!
    sc_el.scroll_to_with_x_and_y(0.0, 220.0);
    let _ = sc_el.get_bounding_client_rect();
    let mid_anchor = items[6];
    let mid_el = query_node(&container, mid_anchor).expect("mid anchor");
    let mid_vis_before = mid_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    {
        let mut tx = store.tx();
        let mut head = Vec::new();
        for i in 0..3 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(40.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("Older {i}"));
            head.push(n);
        }
        head.extend_from_slice(&items);
        items = head;
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("scrolled prepend");
    let mid_vis_after = mid_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    assert!(
        (mid_vis_after - mid_vis_before).abs() <= 1.0,
        "scrolled prepend must not double-adjust: before={mid_vis_before}, after={mid_vis_after}, scrollTop={}",
        sc_el.scroll_top()
    );
    assert!(
        (sc_el.scroll_top() - 340).abs() <= 1,
        "scrolled prepend should move scrollTop 220 -> 340 (no double adjust), got {}",
        sc_el.scroll_top()
    );

    // 3. RN #58912 partial-anchor resize: scroll so items[8] (top=340, height=40) is partially above viewport
    //    (scrollTop=360 => top=-20, bottom=+20) and items[9] is right below it at visual top=20.
    sc_el.scroll_to_with_x_and_y(0.0, 360.0);
    let partial_item = items[8];
    let below_item = items[9];
    let below_el = query_node(&container, below_item).expect("below item");
    let below_vis_before = below_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(partial_item).height(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("partial anchor grow");
    let below_vis_after = below_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    assert!(
        (below_vis_after - below_vis_before).abs() <= 1.0,
        "partial-above anchor grow must pin content below it: before={below_vis_before}, after={below_vis_after}"
    );
    assert!(
        (sc_el.scroll_top() - 420).abs() <= 1,
        "partial-above anchor +60 grow must move scrollTop 360 -> 420, got {}",
        sc_el.scroll_top()
    );

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_maintain_scroll_same_frame_enable_min_index_threshold_and_explicit_seek() {
    let container = make_mount_container("nv-wasm-dom-maintain-opts");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (scroller, header, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        let hdr = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        tx.edit::<Visual>(sc).opacity(0.95);
        tx.edit::<Layout>(hdr)
            .width(Length::points(300.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(hdr).text("Header");
        let mut items = vec![hdr];
        for i in 0..10 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("Item {i}"));
            items.push(n);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, hdr, items)
    };
    backend.commit(&store, &changes).expect("initial commit");

    let sc_el = query_node(&container, scroller).expect("scroller el");
    let first_item = items[1];
    let first_el = query_node(&container, first_item).expect("first item el");
    let vis_before = first_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();

    // 1. Same-frame enable + header growth (`min_index_for_visible = 1` skips header at index 0!).
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(1)));
        tx.edit::<Layout>(header).height(Length::points(95.0));
        tx.commit_into(&mut changes);
    }
    backend
        .commit(&store, &changes)
        .expect("same-frame enable + header grow");
    let vis_after = first_el.get_bounding_client_rect().top() - sc_el.get_bounding_client_rect().top();
    assert!(
        (vis_after - vis_before).abs() <= 1.0,
        "same-frame enable + header grow must pin item[1]: before={vis_before}, after={vis_after}"
    );
    assert!(
        (sc_el.scroll_top() - 55).abs() <= 1,
        "header +55px growth must advance scrollTop to 55, got {}",
        sc_el.scroll_top()
    );

    // 2. `autoscroll_to_top_threshold`: within threshold snaps back to 0; beyond anchors normally.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).set_maintain_visible_content_position(Some(
            MaintainVisibleContentPosition::new(0).autoscroll_to_top_threshold(20.0),
        ));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("set threshold");
    sc_el.scroll_to_with_x_and_y(0.0, 10.0);
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(head).text("New Top");
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prepend within threshold");
    assert_eq!(
        sc_el.scroll_top(),
        0,
        "prepend within autoscroll_to_top_threshold must snap scrollTop to 0"
    );

    sc_el.scroll_to_with_x_and_y(0.0, 120.0);
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(60.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prepend beyond threshold");
    assert!(
        (sc_el.scroll_top() - 180).abs() <= 1,
        "prepend beyond threshold must advance scrollTop 120 -> 180, got {}",
        sc_el.scroll_top()
    );

    // 3. Explicit `requested_scroll_seq` seek takes precedence over anchor compensation.
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(70.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.edit::<Scroll>(scroller)
            .requested_scroll_y(Some(25.0))
            .requested_scroll_seq(1);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("explicit seek");
    assert!(
        (sc_el.scroll_top() - 25).abs() <= 1,
        "explicit requested_scroll_seq must override anchor compensation, got {}",
        sc_el.scroll_top()
    );

    // 4. Composite-only mutation on a maintained container must hit composite fast lane
    //    and set inline `overflow-anchor: auto` via CSSOM.
    let hits_before = backend.composite_fast_lane_hits();
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(scroller).opacity(0.8);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("composite fast lane");
    assert!(backend.composite_fast_lane_hits() > hits_before);

    // 5. Detaching `Scroll` clears inline `overflow-anchor`.
    let html_sc = sc_el.dyn_ref::<web_sys::HtmlElement>().expect("HtmlElement");
    assert_eq!(
        html_sc.style().get_property_value("overflow-anchor").as_deref(),
        Ok("auto")
    );
    {
        let mut tx = store.tx();
        tx.detach::<Scroll>(scroller);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("detach scroll");
    assert_eq!(
        html_sc.style().get_property_value("overflow-anchor").as_deref(),
        Ok(""),
        "detaching Scroll must remove inline overflow-anchor"
    );

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
fn dom_maintain_scroll_rtl_horizontal_and_ssr_hydration() {
    // Part A: Live Chrome RTL horizontal scroll anchoring (`scrollLeft <= 0`).
    let container = make_mount_container("nv-wasm-dom-maintain-rtl");
    container.set_attribute("dir", "rtl").expect("ambient DOM direction");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let (scroller, mut items) = {
        let mut tx = store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Horizontal)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut items = Vec::new();
        for i in 0..10 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(100.0))
                .height(Length::points(100.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("RTL {i}"));
            items.push(n);
        }
        tx.set_children(sc, &items);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        (sc, items)
    };
    backend.commit(&store, &changes).expect("mount RTL scroller");

    let sc_el = query_node(&container, scroller).expect("RTL scroller el");
    assert_eq!(sc_el.scroll_left(), 0);
    let item0_el = query_node(&container, items[0]).expect("RTL item 0");
    let right_before = item0_el.get_bounding_client_rect().right() - sc_el.get_bounding_client_rect().right();

    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(60.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(head).text("RTL New");
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("RTL prepend at scrollLeft == 0");
    let right_after = item0_el.get_bounding_client_rect().right() - sc_el.get_bounding_client_rect().right();
    assert!(
        (right_after - right_before).abs() <= 1.0,
        "RTL prepend must preserve visual right edge: before={right_before}, after={right_after}"
    );
    assert!(
        (sc_el.scroll_left() - (-60)).abs() <= 1,
        "RTL prepend must advance scrollLeft to -60, got {}",
        sc_el.scroll_left()
    );

    // RTL autoscroll_to_top_threshold snaps back to 0 when within threshold of right leading edge.
    {
        let mut tx = store.tx();
        tx.edit::<Scroll>(scroller).set_maintain_visible_content_position(Some(
            MaintainVisibleContentPosition::new(0).autoscroll_to_top_threshold(20.0),
        ));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("enable RTL threshold");
    sc_el.scroll_to_with_x_and_y(-10.0, 0.0);
    {
        let mut tx = store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(50.0))
            .height(Length::points(100.0))
            .flex_shrink(0.0);
        items.insert(0, head);
        tx.set_children(scroller, &items);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("RTL prepend within threshold");
    assert_eq!(
        sc_el.scroll_left(),
        0,
        "RTL prepend within autoscroll threshold must snap scrollLeft to 0"
    );

    drop(backend);
    container.remove();

    // Part B: SSR hydration adopts `maintainVisibleContentPosition` container and anchors prepends.
    let hyd_container = make_mount_container("nv-wasm-dom-maintain-ssr");
    let mut h_store = NodeStore::new();
    let mut h_changes = ChangeSet::default();
    let (h_sc, mut h_items) = {
        let mut tx = h_store.tx();
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(300.0))
            .height(Length::points(180.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(sc)
            .axes(ScrollAxes::Vertical)
            .set_maintain_visible_content_position(Some(MaintainVisibleContentPosition::new(0)));
        let mut kids = Vec::new();
        for i in 0..8 {
            let n = tx.create();
            tx.edit::<Layout>(n)
                .width(Length::points(300.0))
                .height(Length::points(50.0))
                .flex_shrink(0.0);
            tx.edit::<TextContent>(n).text(&format!("SSR {i}"));
            kids.push(n);
        }
        tx.set_children(sc, &kids);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut h_changes);
        (sc, kids)
    };
    let ssr = WebBackend::new().render_ssr(&h_store);
    hyd_container.set_inner_html(&format!(
        "<style data-nv-ssr>{}{}</style>{}",
        ssr.base_css, ssr.style_css, ssr.html
    ));
    let mut live = WebBackend::hydrate_into(hyd_container.clone());
    live.commit(&h_store, &h_changes).expect("hydrate commit");
    assert!(live.hydration_report().hydrated);

    let h_sc_el = query_node(&hyd_container, h_sc).expect("hydrated scroller");
    {
        let mut tx = h_store.tx();
        let head = tx.create();
        tx.edit::<Layout>(head)
            .width(Length::points(300.0))
            .height(Length::points(55.0))
            .flex_shrink(0.0);
        tx.edit::<TextContent>(head).text("Post-hydrate head");
        h_items.insert(0, head);
        tx.set_children(h_sc, &h_items);
        tx.commit_into(&mut h_changes);
    }
    live.commit(&h_store, &h_changes).expect("post-hydrate prepend");
    assert!(
        (h_sc_el.scroll_top() - 55).abs() <= 1,
        "hydrated maintainVisibleContentPosition scroller must anchor prepends (scrollTop=55), got {}",
        h_sc_el.scroll_top()
    );

    drop(live);
    hyd_container.remove();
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

#[path = "wasm_dom/scroll_probe.rs"]
mod scroll_probe;
