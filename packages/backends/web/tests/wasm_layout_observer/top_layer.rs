//! An open overlay and what is in it report where they are shown in the surface, the space of the
//! pointer, however far the pane and the page around them are scrolled (as native hosts do).

use super::*;
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer, Position};

const PANE_SCROLL: i32 = 120;
const PAGE_SCROLL: f64 = 90.0;

fn element(container: &web_sys::Element, node: NodeId) -> web_sys::Element {
    container.query_selector(&format!("[data-nv-id=\"{}\"]", node.raw())).expect("query").expect("element")
}

fn place_of(events: &[(NodeId, f32, f32, f32, f32)], node: NodeId) -> [f32; 2] {
    let event = events.iter().rev().find(|event| event.0 == node).expect("a layout event");
    [event.1, event.2]
}

#[wasm_bindgen_test]
async fn an_open_overlay_reports_where_it_is_shown_in_a_scrolled_pane_and_page() {
    let window = web_sys::window().expect("window");
    let container = make_mount_container("nv-wasm-lo-top-layer");
    container
        .set_attribute("style", "position:relative;margin:150px 0 3000px 30px;width:400px;height:300px")
        .expect("style");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let pt = Length::points;
    let (pane, row, card, action) = {
        let mut tx = store.tx();
        let (pane, row, card, action) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[pane]);
        tx.set_children(pane, &[row, card]);
        tx.set_children(card, &[action]);
        tx.edit::<Layout>(pane).width(pt(400.0)).height(pt(200.0));
        tx.edit::<Scroll>(pane).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(row)
            .width(pt(380.0))
            .height(pt(900.0))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::NONE);
        tx.edit::<Layout>(card)
            .position(Position::Absolute)
            .inset_left(pt(40.0))
            .inset_top(pt(70.0))
            .width(pt(160.0))
            .height(pt(80.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(action)
            .margin_left(pt(12.0))
            .margin_top(pt(9.0))
            .width(pt(50.0))
            .height(pt(20.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.commit_into(&mut changes);
        (pane, row, card, action)
    };
    backend.commit(&store, &changes).expect("mount");
    element(&container, pane).set_scroll_top(PANE_SCROLL);
    window.scroll_to_with_x_and_y(0.0, PAGE_SCROLL);
    wait_frames(3).await;
    assert_eq!(element(&container, pane).scroll_top(), PANE_SCROLL, "the pane scrolls");
    assert_eq!(window.scroll_y().expect("scrollY"), PAGE_SCROLL, "the page scrolls");
    let _ = drain_layout_events(&mut backend);

    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    tx.edit::<Overlay>(card).options(OverlayFlags::OPEN);
    tx.edit::<Layout>(row).height(pt(950.0));
    tx.commit_into(&mut changes);
    backend.commit(&store, &changes).expect("open");
    wait_frames(3).await;
    let events = drain_layout_events(&mut backend);

    let surface = container.get_bounding_client_rect();
    for (name, node) in [("the overlay", card), ("a control in it", action)] {
        let shown = element(&container, node).get_bounding_client_rect();
        let expected = [shown.left() - surface.left(), shown.top() - surface.top()].map(|v| v as f32);
        let [x, y] = place_of(&events, node);
        assert!(
            (x - expected[0]).abs() <= 1.0 && (y - expected[1]).abs() <= 1.0,
            "{name} is shown at {expected:?} but reports {:?}",
            [x, y]
        );
    }
    let [_, y] = place_of(&events, row);
    assert!(y.abs() <= 1.0, "a row of the pane still counts from its content, got {y}");

    window.scroll_to_with_x_and_y(0.0, 0.0);
    drop(backend);
    container.remove();
}
