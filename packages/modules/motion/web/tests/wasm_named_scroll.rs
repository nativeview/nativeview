//! Live headless-Chrome check of tracks that follow a scroll container by its name: a node outside of the container moves with
//! it on a `ScrollTimeline`, or by a listener in a browser without one, and can change to another container.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs"
//!   cargo test -p nativeview-motion-web --target wasm32-unknown-unknown --test wasm_named_scroll`

#![cfg(target_arch = "wasm32")]

use nativeview_abi::{Key64, NodeId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_motion::{write_scroll_animations, write_scroll_name, ScrollAnimationSpec, ScrollDrivenProperty, ScrollTimelineSource};
use nativeview_motion_web::MotionWebSystem;
use nativeview_store::{ChangeSet, Length, NodeStore, Transaction};
use nativeview_tables::tables::{register_core_tables, Layout, Scroll, ScrollAxes};
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const TEXT: Key64 = Key64::of("text");
const OTHER: Key64 = Key64::of("other");

async fn frames() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = web_sys::window().expect("window").set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 80);
    });
    let _ = JsFuture::from(promise).await;
}

fn eval(js: &str) -> wasm_bindgen::JsValue {
    js_sys::eval(js).expect("eval")
}

fn follow(name: Key64) -> ScrollAnimationSpec {
    ScrollAnimationSpec::from_to(ScrollDrivenProperty::TranslateY, ScrollTimelineSource::named(name, -100.0..900.0), 100.0, -900.0)
}

/// Two texts, and a node outside of both.
struct Page {
    container: web_sys::Element,
    backend: WebBackend,
    store: NodeStore,
    texts: [NodeId; 2],
    follower: NodeId,
    rest: f64,
}

impl Page {
    fn new() -> Self {
        register_core_tables();
        let doc = web_sys::window().expect("window").document().expect("document");
        let container = doc.create_element("div").expect("div");
        container.set_attribute("style", "position:absolute;left:0;top:0;width:400px;height:400px;display:flex").expect("style");
        doc.body().expect("body").append_child(&container).expect("dom");
        let mut backend = WebBackend::mount_into(container.clone());
        backend.register_table_system(MotionWebSystem::new());
        let mut page = Self { container, backend, store: NodeStore::new(), texts: [NodeId::ROOT; 2], follower: NodeId::ROOT, rest: 0.0 };
        (page.texts, page.follower) = page.commit(|tx| {
            let follower = tx.create();
            tx.edit::<Layout>(follower).width(Length::points(50.0)).height(Length::points(50.0));
            let texts = [TEXT, OTHER].map(|name| {
                let scroller = tx.create();
                tx.edit::<Layout>(scroller).width(Length::points(100.0)).height(Length::points(200.0));
                tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
                write_scroll_name(tx, scroller, Some(name));
                let text = tx.create();
                tx.edit::<Layout>(text).width(Length::points(100.0)).height(Length::points(1_000.0)).flex_shrink(0.0);
                tx.set_children(scroller, &[text]);
                scroller
            });
            tx.set_children(NodeId::ROOT, &[follower, texts[0], texts[1]]);
            (texts, follower)
        });
        page.rest = page.element(page.follower).get_bounding_client_rect().top();
        page
    }

    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        self.backend.commit(&self.store, &changes).expect("commit");
        out
    }

    fn element(&self, id: NodeId) -> web_sys::Element {
        self.container.query_selector(&format!("[data-nv-id=\"{}\"]", id.raw())).expect("query").expect("element")
    }

    #[track_caller]
    fn assert_shift(&self, want: f64, why: &str) {
        let shift = self.element(self.follower).get_bounding_client_rect().top() - self.rest;
        assert!((shift - want).abs() < 0.6, "{why}: {shift} instead of {want}");
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.container.remove();
    }
}

async fn follows_and_changes() {
    let mut page = Page::new();
    let (follower, [text, other]) = (page.follower, page.texts);
    page.element(text).set_scroll_top(60);
    page.element(other).set_scroll_top(200);
    page.commit(|tx| write_scroll_animations(tx, follower, &[follow(TEXT)]));
    frames().await;
    page.assert_shift(-60.0, "the text was already scrolled");
    page.element(text).set_scroll_top(130);
    frames().await;
    page.assert_shift(-130.0, "the text was scrolled");
    page.commit(|tx| write_scroll_animations(tx, follower, &[follow(OTHER)]));
    frames().await;
    page.assert_shift(-200.0, "it follows the other one");
    page.commit(|tx| {
        write_scroll_name(tx, other, None);
        write_scroll_name(tx, text, Some(OTHER));
    });
    frames().await;
    page.assert_shift(-130.0, "the name has moved");
    page.commit(|tx| write_scroll_animations(tx, follower, &[]));
    frames().await;
    page.assert_shift(0.0, "it follows nothing");
    page.element(text).set_scroll_top(20);
    frames().await;
    page.assert_shift(0.0, "nothing is left behind");
}

#[wasm_bindgen_test]
async fn a_node_outside_of_a_container_follows_it_and_changes_to_another_one() {
    follows_and_changes().await;
    eval("window.__nvTimeline = window.ScrollTimeline; delete window.ScrollTimeline;");
    follows_and_changes().await;
    eval("window.ScrollTimeline = window.__nvTimeline;");
}
