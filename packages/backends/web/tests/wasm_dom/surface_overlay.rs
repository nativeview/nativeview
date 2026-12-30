//! An open overlay without an anchor that stands at the insets of its surface, wherever the surface is in the page. The
//! same checks run in a browser with CSS anchor positioning and in one without, see `wasm_old_browser.rs`.

use super::{make_mount_container, query_node};
use nativeview_abi::NodeId;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Layout, Overlay, OverlayFlags, OverlayLayer, Position};
use wasm_bindgen_test::wasm_bindgen_test;

/// Insets in the order left, top, right, bottom.
type Insets = [Length; 4];
const AUTO: Length = Length::AUTO;

/// A surface of 400 by 300 with one overlay in it.
struct Page {
    container: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    overlay: NodeId,
}

impl Page {
    fn new(id: &str, at: [f32; 2], insets: Insets, size: [Length; 2]) -> Self {
        let container = make_mount_container(id);
        let mut page = Self {
            backend: WebBackend::mount_into(container.clone()),
            container,
            store: NodeStore::new(),
            overlay: NodeId::NULL,
        };
        page.surface_at(at);
        let mut tx = page.store.tx();
        page.overlay = tx.create();
        tx.set_children(NodeId::ROOT, &[page.overlay]);
        tx.edit::<Overlay>(page.overlay).layer(OverlayLayer::Hint).options(OverlayFlags::OPEN);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        page.backend.commit(&page.store, &changes).expect("the first commit");
        page.place(insets, size);
        page
    }

    fn surface_at(&self, [x, y]: [f32; 2]) {
        let style = format!("position:absolute;left:{x}px;top:{y}px;width:400px;height:300px");
        self.container.set_attribute("style", &style).expect("style");
    }

    fn place(&mut self, [left, top, right, bottom]: Insets, [width, height]: [Length; 2]) {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        tx.edit::<Layout>(self.overlay)
            .position(Position::Absolute)
            .inset_left(left)
            .inset_top(top)
            .inset_right(right)
            .inset_bottom(bottom)
            .width(width)
            .height(height);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("a commit");
    }

    /// Left, top, width and height of the overlay in the window.
    fn rect(&self) -> [f64; 4] {
        let rect = query_node(&self.container, self.overlay).expect("the overlay").get_bounding_client_rect();
        [rect.left(), rect.top(), rect.width(), rect.height()].map(f64::round)
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.container.remove();
    }
}

#[wasm_bindgen_test]
fn an_overlay_stands_at_the_insets_of_its_surface() {
    let pt = Length::points;
    let box_of = [pt(80.0), pt(40.0)];
    let mut page = Page::new("nv-overlay-insets", [100.0, 50.0], [AUTO; 4], box_of);
    assert_eq!(page.rect(), [100.0, 50.0, 80.0, 40.0], "without insets");
    for (name, insets, size, expected) in [
        ("left and top", [pt(10.0), pt(20.0), AUTO, AUTO], box_of, [110.0, 70.0, 80.0, 40.0]),
        ("right and bottom", [AUTO, AUTO, pt(10.0), pt(20.0)], box_of, [410.0, 290.0, 80.0, 40.0]),
        ("outside", [pt(-30.0), pt(-20.0), AUTO, AUTO], box_of, [70.0, 30.0, 80.0, 40.0]),
        ("between two", [pt(10.0), pt(20.0), pt(30.0), pt(40.0)], [AUTO; 2], [110.0, 70.0, 360.0, 240.0]),
        ("percent", [Length::percent(25.0), Length::percent(50.0), AUTO, AUTO], box_of, [200.0, 200.0, 80.0, 40.0]),
        ("as wide as half", [AUTO; 4], [Length::percent(50.0), pt(40.0)], [100.0, 50.0, 200.0, 40.0]),
        ("right again", [AUTO, AUTO, pt(0.0), pt(0.0)], box_of, [420.0, 310.0, 80.0, 40.0]),
    ] {
        page.place(insets, size);
        assert_eq!(page.rect(), expected, "{name}");
    }
}

#[wasm_bindgen_test]
fn each_overlay_belongs_to_its_own_surface() {
    let pt = Length::points;
    let at = [pt(5.0), pt(5.0), AUTO, AUTO];
    let size = [pt(20.0), pt(20.0)];
    let first = Page::new("nv-overlay-first", [10.0, 20.0], at, size);
    let second = Page::new("nv-overlay-second", [450.0, 200.0], at, size);
    let rects = [first.rect(), second.rect()];
    assert_eq!(rects, [[15.0, 25.0, 20.0, 20.0], [455.0, 205.0, 20.0, 20.0]]);
}

#[wasm_bindgen_test]
fn it_follows_the_surface_and_closes() {
    let pt = Length::points;
    let mut page = Page::new("nv-overlay-follows", [10.0, 20.0], [pt(0.0), pt(0.0), AUTO, AUTO], [pt(20.0); 2]);
    page.surface_at([60.0, 90.0]);
    let resize = web_sys::Event::new("resize").expect("an event");
    let _ = web_sys::window().expect("window").dispatch_event(&resize);
    assert_eq!(page.rect(), [60.0, 90.0, 20.0, 20.0]);

    let mut changes = ChangeSet::default();
    let mut tx = page.store.tx();
    tx.edit::<Overlay>(page.overlay).options(OverlayFlags::NONE);
    tx.commit_into(&mut changes);
    page.backend.commit(&page.store, &changes).expect("a commit");
    assert_eq!(page.rect(), [0.0; 4]);

    // As an ordinary box of the surface, nothing is left of the position it had as an overlay.
    let mut tx = page.store.tx();
    tx.detach::<Overlay>(page.overlay);
    tx.commit_into(&mut changes);
    page.backend.commit(&page.store, &changes).expect("a commit");
    page.surface_at([5.0, 5.0]);
    assert_eq!(page.rect(), [5.0, 5.0, 20.0, 20.0]);
}
