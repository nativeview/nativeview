//! `maintain_visible_content_position`: rows inserted or resized above the viewport leave the
//! visible ones where they are, on both axes, in RTL and after hydration.

use super::*;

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
    let mut init_batch = EventBatchBuf::new();
    backend.drain_events(&mut init_batch);
    let init_y = init_batch
        .as_validated()
        .iter()
        .find(|e| e.node() == scroller && e.scroll_event() == Some(ScrollEvent::Scroll))
        .map(|e| e.y());
    assert!(init_y.is_some_and(|y| y.abs() <= 1.0), "initial commit must seed scroll y=0, got {init_y:?}");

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
