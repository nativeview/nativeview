//! Which element gets the pointer where a hit outset (`.nv-ho::before`) meets other elements.

use super::*;

/// The grown area of a container must not lie over what is in the container: a button in it keeps
/// its clicks, as on native hosts.
#[wasm_bindgen_test]
fn the_grown_area_of_a_container_lies_behind_its_children() {
    let container = make_mount_container("nv-wasm-hit-outset-container");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());
    let (card, child) = {
        let mut tx = store.tx();
        let (card, child) = (tx.create(), tx.create());
        tx.set_children(card, &[child]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.edit::<Layout>(card).width(Length::points(120.0)).height(Length::points(60.0));
        tx.edit::<Interaction>(card).hit_outset_top(8).hit_outset_right(8).hit_outset_bottom(8).hit_outset_left(8);
        tx.edit::<Visual>(card).background(Rgba::rgb(240, 240, 240));
        tx.edit::<Layout>(child).width(Length::points(40.0)).height(Length::points(20.0));
        tx.commit_into(&mut changes);
        (card, child)
    };
    backend.commit(&store, &changes).expect("commit");
    container.set_attribute("style", "position:fixed;left:40px;top:40px;width:120px").expect("place");

    let doc = web_sys::window().expect("window").document().expect("document");
    let (card_el, child_el) = (query_node(&container, card).expect("card"), query_node(&container, child).expect("child"));
    let hit = |x: f64, y: f64| doc.element_from_point(x as f32, y as f32);
    let is = |hit: Option<web_sys::Element>, el: &web_sys::Element| hit.is_some_and(|h| h.is_same_node(Some(el)));
    let (c, k) = (card_el.get_bounding_client_rect(), child_el.get_bounding_client_rect());
    assert!(is(hit(k.left() + 10.0, k.top() + 10.0), &child_el), "the child keeps its own box");
    assert!(is(hit(c.right() - 4.0, c.bottom() - 4.0), &card_el));
    assert!(is(hit(c.right() + 6.0, c.top() + 10.0), &card_el), "beside the card");
    assert!(!is(hit(c.right() + 10.0, c.top() + 10.0), &card_el));

    drop(backend);
    container.remove();
}

/// The sides count from the outside of the border, as on native hosts.
#[wasm_bindgen_test]
fn the_grown_area_starts_at_the_outside_of_the_border() {
    let container = make_mount_container("nv-wasm-hit-outset-border");
    container.set_attribute("style", "position:fixed;left:60px;top:60px;width:120px").expect("place");
    let doc = web_sys::window().expect("window").document().expect("document");
    for border in [0.0, 5.0] {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut backend = WebBackend::mount_into(container.clone());
        let card = {
            let mut tx = store.tx();
            let card = tx.create();
            tx.set_children(NodeId::ROOT, &[card]);
            tx.edit::<Layout>(card).width(Length::points(120.0)).height(Length::points(60.0));
            tx.edit::<Interaction>(card).hit_outset_top(4).hit_outset_right(8).hit_outset_bottom(12).hit_outset_left(16);
            tx.edit::<Visual>(card).border_width(border);
            tx.commit_into(&mut changes);
            card
        };
        backend.commit(&store, &changes).expect("commit");
        let el = query_node(&container, card).expect("card");
        let r = el.get_bounding_client_rect();
        let hit = |x: f64, y: f64| doc.element_from_point(x as f32, y as f32).is_some_and(|h| h.is_same_node(Some(&el)));
        let (x, y) = (r.left() + 60.0, r.top() + 30.0);
        for (side, reach, at) in [
            ("top", 4.0, &(|d| (x, r.top() - d)) as &dyn Fn(f64) -> (f64, f64)),
            ("right", 8.0, &|d| (r.right() + d, y)),
            ("bottom", 12.0, &|d| (x, r.bottom() + d)),
            ("left", 16.0, &|d| (r.left() - d, y)),
        ] {
            let (near, far) = (at(reach - 1.0), at(reach + 1.0));
            assert!(hit(near.0, near.1), "{side}, border {border}: inside");
            assert!(!hit(far.0, far.1), "{side}, border {border}: outside");
        }
        drop(backend);
        container.set_inner_html("");
    }
    container.remove();
}
