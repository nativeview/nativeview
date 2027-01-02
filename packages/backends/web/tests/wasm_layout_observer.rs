//! Real headless-Chrome `wasm32` integration tests for `WebBackend`'s lazy shared
//! `ResizeObserver` (`LayoutEvent::Layout`): zero-idle-observer, root exclusion, border-box sizing,
//! dynamic content/dimension growth, element retagging, and immediate disconnect on unsubscribe,
//! unmount, and `reset()`.
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-backend-web --target wasm32-unknown-unknown --test wasm_layout_observer`

#![cfg(target_arch = "wasm32")]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, NodeId};
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, Layout, Scroll, ScrollAxes, TextContent, Visual,
};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[path = "wasm_layout_observer/inline.rs"]
mod inline;
#[path = "wasm_layout_observer/scroll_and_coords.rs"]
mod scroll_and_coords;
#[path = "wasm_layout_observer/top_layer.rs"]
mod top_layer;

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

async fn next_animation_frame() {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let win = web_sys::window().expect("window");
        let cb = Closure::once_into_js(move || {
            let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
        });
        let _ = win.request_animation_frame(cb.unchecked_ref());
    });
    let _ = JsFuture::from(promise).await;
}

async fn wait_frames(n: usize) {
    for _ in 0..n {
        next_animation_frame().await;
    }
}

fn drain_layout_events(backend: &mut WebBackend) -> Vec<(NodeId, f32, f32, f32, f32)> {
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    batch
        .as_validated()
        .iter()
        .filter(|e| e.layout_event() == Some(LayoutEvent::Layout))
        .map(|e| (e.node(), e.x(), e.y(), e.width(), e.height()))
        .collect()
}

fn drain_all_layout_events(
    backend: &mut WebBackend,
) -> Vec<(NodeId, LayoutEvent, f32, f32, f32, f32)> {
    let mut batch = EventBatchBuf::new();
    backend.drain_events(&mut batch);
    batch
        .as_validated()
        .iter()
        .filter_map(|e| {
            let kind = e.layout_event()?;
            Some((e.node(), kind, e.x(), e.y(), e.width(), e.height()))
        })
        .collect()
}

#[wasm_bindgen_test]
async fn layout_observer_stays_idle_without_non_root_subscribers() {
    let container = make_mount_container("nv-wasm-lo-idle");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    assert!(!backend.has_layout_observer());
    assert_eq!(backend.layout_observer_count(), 0);

    // Non-listening child + ROOT-only LayoutEvent::Layout must NOT wake per-node ResizeObserver.
    let child = {
        let mut tx = store.tx();
        let c = tx.create();
        tx.set_children(NodeId::ROOT, &[c]);
        tx.edit::<Layout>(NodeId::ROOT)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(c)
            .width(Length::points(180.0))
            .height(Length::points(40.0));
        tx.commit_into(&mut changes);
        c
    };
    backend.commit(&store, &changes).expect("initial commit");
    assert!(!backend.has_layout_observer(), "ROOT-only listener must keep observer idle");
    assert_eq!(backend.layout_observer_count(), 0);

    wait_frames(3).await;
    let events = drain_layout_events(&mut backend);
    assert!(events.is_empty(), "idle observer must emit zero events: {events:?}");

    // Subscribe on child -> observer wakes strictly for child (count == 1).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(child)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("subscribe child");
    assert!(backend.has_layout_observer());
    assert_eq!(backend.layout_observer_count(), 1);

    wait_frames(3).await;
    let events = drain_layout_events(&mut backend);
    assert!(
        events.iter().any(|&(id, _, _, w, h)| id == child && (w - 180.0).abs() <= 1.0 && (h - 40.0).abs() <= 1.0),
        "child must receive initial border-box LayoutEvent::Layout: {events:?}"
    );
    assert!(
        events.iter().all(|&(id, ..)| id != NodeId::ROOT),
        "per-node ResizeObserver must never duplicate ROOT_NODE_ID layout events: {events:?}"
    );

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn layout_observer_mount_growth_retag_unsubscribe_and_reset() {
    let container = make_mount_container("nv-wasm-lo-lifecycle");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    let notify_count = Rc::new(Cell::new(0u32));
    let notify_for_cb = Rc::clone(&notify_count);
    backend.set_on_event(move || {
        notify_for_cb.set(notify_for_cb.get() + 1);
    });

    // 1. Mount a <div> node with border-box padding so borderBoxSize (200x52) != contentBoxSize.
    let measured = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(200.0))
            .height(Length::points(52.0))
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_top(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("mount measured");
    let orig_el = container
        .query_selector(&format!("[data-nv-id=\"{}\"]", measured.raw()))
        .expect("query")
        .expect("orig el");
    assert_eq!(orig_el.tag_name().to_ascii_lowercase(), "div");
    assert!(backend.has_layout_observer());
    assert_eq!(backend.layout_observer_count(), 1);

    wait_frames(3).await;
    let initial = drain_layout_events(&mut backend);
    assert_eq!(initial.len(), 1, "expected 1 initial layout event, got {initial:?}");
    assert!(notify_count.get() >= 1, "on_event sink must fire when layout events queue");
    let (id, _x, _y, w0, h0) = initial[0];
    assert_eq!(id, measured);
    assert!((w0 - 200.0).abs() <= 1.0, "expected border-box width ~200, got {w0}");
    assert!((h0 - 52.0).abs() <= 1.0, "expected border-box height ~52, got {h0}");

    // 2. Unrelated composite change must NOT trigger spurious layout events.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(measured).opacity(0.6);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("composite opacity");
    wait_frames(3).await;
    let quiet = drain_layout_events(&mut backend);
    assert!(quiet.is_empty(), "composite-only change must not emit layout event: {quiet:?}");

    // 3. Dynamic size growth fires updated LayoutEvent::Layout.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(measured).height(Length::points(116.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("grow height");
    wait_frames(3).await;
    let grown = drain_layout_events(&mut backend);
    assert!(
        grown.iter().any(|&(nid, _, _, w, h)| nid == measured && (w - 200.0).abs() <= 1.0 && (h - 116.0).abs() <= 1.0),
        "growth must emit updated border-box height ~116: {grown:?}"
    );

    // 4. Retag (`div` -> `article` via Accessibility::role, then `article` -> `span` via TextContent)
    //    cleanly unobserves the replaced element and observes the fresh DOM element.
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(measured).role(Some(AriaRole::Article));
        tx.edit::<Layout>(measured)
            .width(Length::points(260.0))
            .height(Length::points(70.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("retag div -> article");
    let article_el = container
        .query_selector(&format!("[data-nv-id=\"{}\"]", measured.raw()))
        .expect("query")
        .expect("article el");
    assert_eq!(article_el.tag_name().to_ascii_lowercase(), "article");
    assert!(!article_el.is_same_node(Some(&orig_el)));
    assert_eq!(backend.layout_observer_count(), 1);
    wait_frames(3).await;
    let after_article = drain_layout_events(&mut backend);
    assert!(
        after_article.iter().any(|&(nid, _, _, w, h)| nid == measured && (w - 260.0).abs() <= 1.0 && (h - 70.0).abs() <= 1.0),
        "retagged <article> must deliver updated LayoutEvent::Layout ~260x70: {after_article:?}"
    );

    {
        let mut tx = store.tx();
        tx.detach::<Accessibility>(measured);
        tx.edit::<TextContent>(measured).text("Flex span after retag");
        tx.edit::<Layout>(measured)
            .width(Length::points(220.0))
            .height(Length::points(64.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("retag article -> span");
    let span_el = container
        .query_selector(&format!("[data-nv-id=\"{}\"]", measured.raw()))
        .expect("query")
        .expect("span el");
    assert_eq!(span_el.tag_name().to_ascii_lowercase(), "span");
    assert!(!span_el.is_same_node(Some(&article_el)));
    assert_eq!(backend.layout_observer_count(), 1);
    wait_frames(3).await;
    let after_span = drain_layout_events(&mut backend);
    assert!(
        after_span.iter().any(|&(nid, _, _, w, h)| nid == measured && (w - 220.0).abs() <= 1.0 && (h - 64.0).abs() <= 1.0),
        "retagged flex <span> must deliver updated LayoutEvent::Layout ~220x64: {after_span:?}"
    );

    // 5. Removing Layout::LISTENERS immediately disconnects the lazy ResizeObserver and stops events.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(measured).listeners(EventSet::EMPTY);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("unsubscribe");
    assert!(!backend.has_layout_observer(), "0 subscribers must immediately drop ResizeObserver");
    assert_eq!(backend.layout_observer_count(), 0);
    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(measured).text("Resized while unsubscribed");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("resize while unsubscribed");
    wait_frames(3).await;
    assert!(
        drain_layout_events(&mut backend).is_empty(),
        "unsubscribed node must receive zero layout events"
    );

    // 6. Re-subscribing activates the observer again; `reset()` immediately disconnects it.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(measured)
            .listeners(EventSet::one(LayoutEvent::Layout));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("resubscribe");
    assert!(backend.has_layout_observer());
    assert_eq!(backend.layout_observer_count(), 1);

    backend.reset();
    assert!(!backend.has_layout_observer(), "reset() must disconnect and drop ResizeObserver");
    assert_eq!(backend.layout_observer_count(), 0);

    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn resize_only_observer_skips_get_bounding_client_rect_and_disconnects() {
    let container = make_mount_container("nv-wasm-lo-resize-zero-gbr");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = WebBackend::mount_into(container.clone());

    // Spy on `Element.prototype.getBoundingClientRect` to verify zero readbacks for Resize-only nodes.
    let install_spy = js_sys::Function::new_no_args(
        r#"
        window.__nvOrigGbr = Element.prototype.getBoundingClientRect;
        window.__nvGbrCount = 0;
        Element.prototype.getBoundingClientRect = function() {
            window.__nvGbrCount += 1;
            return window.__nvOrigGbr.call(this);
        };
        "#,
    );
    let read_spy = js_sys::Function::new_no_args("return window.__nvGbrCount || 0;");
    let restore_spy = js_sys::Function::new_no_args(
        r#"
        if (window.__nvOrigGbr) {
            Element.prototype.getBoundingClientRect = window.__nvOrigGbr;
            delete window.__nvOrigGbr;
            delete window.__nvGbrCount;
        }
        "#,
    );
    let _ = install_spy.call0(&wasm_bindgen::JsValue::NULL);

    let measured = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Layout>(n)
            .width(Length::points(200.0))
            .height(Length::points(52.0))
            .padding_left(Length::points(12.0))
            .padding_right(Length::points(12.0))
            .padding_top(Length::points(8.0))
            .padding_bottom(Length::points(8.0))
            .listeners(EventSet::one(LayoutEvent::Resize));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("mount resize-only node");
    assert!(backend.has_layout_observer());
    assert_eq!(backend.layout_observer_count(), 1);

    wait_frames(3).await;
    let initial = drain_all_layout_events(&mut backend);
    let gbr_after_mount = read_spy
        .call0(&wasm_bindgen::JsValue::NULL)
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(-1.0);
    assert_eq!(
        gbr_after_mount, 0.0,
        "Resize-only initial observation must perform ZERO getBoundingClientRect calls, saw {gbr_after_mount}"
    );
    assert_eq!(initial.len(), 1, "expected 1 initial Resize event, got {initial:?}");
    let (id, kind, x, y, w, h) = initial[0];
    assert_eq!(id, measured);
    assert_eq!(kind, LayoutEvent::Resize);
    assert_eq!((x, y), (0.0, 0.0), "Resize event must carry zeroed (0, 0) origin");
    assert!((w - 200.0).abs() <= 1.0, "expected border-box width ~200, got {w}");
    assert!((h - 52.0).abs() <= 1.0, "expected border-box height ~52, got {h}");

    // Dynamic growth delivers updated Resize with ZERO getBoundingClientRect calls.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(measured).height(Length::points(96.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("grow resize-only node");
    wait_frames(3).await;
    let grown = drain_all_layout_events(&mut backend);
    let gbr_after_grow = read_spy
        .call0(&wasm_bindgen::JsValue::NULL)
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(-1.0);
    assert_eq!(
        gbr_after_grow, 0.0,
        "Resize-only growth must perform ZERO getBoundingClientRect calls, saw {gbr_after_grow}"
    );
    assert!(
        grown.iter().any(|&(nid, kind, x, y, w, h)| {
            nid == measured
                && kind == LayoutEvent::Resize
                && x == 0.0
                && y == 0.0
                && (w - 200.0).abs() <= 1.0
                && (h - 96.0).abs() <= 1.0
        }),
        "expected updated Resize ~200x96 with origin (0,0), got {grown:?}"
    );

    // Unsubscribing drops observer cleanly (1 -> 0).
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(measured).listeners(EventSet::EMPTY);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("unsubscribe resize-only node");
    assert!(!backend.has_layout_observer(), "1 -> 0 Resize unsubscribe must disconnect observer");
    assert_eq!(backend.layout_observer_count(), 0);

    let _ = restore_spy.call0(&wasm_bindgen::JsValue::NULL);
    drop(backend);
    container.remove();
}

/// A scroll container of 100 px holding two blocks, `first` (80 px) above `second` (40 px).
fn scrolling_pair(store: &mut NodeStore, changes: &mut ChangeSet) -> (NodeId, NodeId, NodeId) {
    let mut tx = store.tx();
    let (scroller, first, second) = (tx.create(), tx.create(), tx.create());
    tx.set_children(NodeId::ROOT, &[scroller]);
    tx.set_children(scroller, &[first, second]);
    tx.edit::<Layout>(scroller).width(Length::points(200.0)).height(Length::points(100.0));
    tx.edit::<Scroll>(scroller).axes(ScrollAxes::Vertical);
    for (node, height) in [(first, 80.0), (second, 240.0)] {
        tx.edit::<Layout>(node)
            .width(Length::points(180.0))
            .height(Length::points(height))
            .flex_shrink(0.0)
            .listeners(EventSet::one(LayoutEvent::Layout));
    }
    tx.commit_into(changes);
    (scroller, first, second)
}

fn y_of(events: &[(NodeId, f32, f32, f32, f32)], id: NodeId) -> Option<f32> {
    events.iter().rev().find(|e| e.0 == id).map(|e| e.2)
}

#[wasm_bindgen_test]
async fn a_node_that_is_pushed_down_reports_its_new_place() {
    let container = make_mount_container("nv-wasm-lo-pushed");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let (_, first, second) = scrolling_pair(&mut store, &mut changes);
    backend.commit(&store, &changes).expect("mount");
    wait_frames(3).await;
    let before = y_of(&drain_layout_events(&mut backend), second).expect("first measurement");

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(first).height(Length::points(130.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("grow the first");
    wait_frames(3).await;
    let events = drain_layout_events(&mut backend);
    let after = y_of(&events, second).expect("the second moved without changing its size");
    assert!((after - before - 50.0).abs() <= 1.0, "{before} -> {after}");

    wait_frames(3).await;
    assert!(drain_layout_events(&mut backend).is_empty(), "a node that rests is silent");
    drop(backend);
    container.remove();
}

#[wasm_bindgen_test]
async fn the_reported_place_does_not_depend_on_scrolling() {
    let container = make_mount_container("nv-wasm-lo-scrolled");
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let mut backend = WebBackend::mount_into(container.clone());
    let (_, first, second) = scrolling_pair(&mut store, &mut changes);
    backend.commit(&store, &changes).expect("mount");
    wait_frames(3).await;
    let before = y_of(&drain_layout_events(&mut backend), second).expect("first measurement");

    let all = container.query_selector_all("*").expect("elements");
    let scroller = (0..all.length())
        .filter_map(|index| all.item(index)?.dyn_into::<web_sys::Element>().ok())
        .find(|el| el.client_height() > 0 && el.scroll_height() > el.client_height())
        .expect("a scroller with more content than room");
    scroller.set_scroll_top(60);
    wait_frames(2).await;
    assert_eq!(scroller.scroll_top(), 60, "the container scrolls");
    let _ = drain_layout_events(&mut backend);

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(first).height(Length::points(100.0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("grow while scrolled");
    wait_frames(3).await;
    let after = y_of(&drain_layout_events(&mut backend), second).expect("moved");
    assert!((after - before - 20.0).abs() <= 1.0, "20 px further down in the content: {before} -> {after}");
    drop(backend);
    container.remove();
}

/// Runs `on_resize` inside a second `ResizeObserver` registered after `target`'s `WebBackend`
/// observer, so Blink invokes it in the same delivery pass strictly before `setTimeout(0)` runs.
async fn run_in_same_resize_pass_after_trigger(
    target: &web_sys::Element,
    trigger: impl FnOnce(),
    on_resize: impl FnOnce() + 'static,
) {
    let seen = Rc::new(Cell::new(false));
    let on_resize = Rc::new(std::cell::RefCell::new(Some(on_resize)));
    let res_slot: Rc<std::cell::RefCell<Option<js_sys::Function>>> = Rc::default();
    let h = Rc::clone(&res_slot);
    let p = js_sys::Promise::new(&mut |resolve, _| *h.borrow_mut() = Some(resolve));
    let seen_cb = Rc::clone(&seen);
    let cb = Closure::<dyn FnMut(js_sys::Array)>::new(move |_: js_sys::Array| {
        if !seen_cb.replace(true) { return; }
        if let Some(f) = on_resize.borrow_mut().take() { f(); }
        if let Some(res) = res_slot.borrow_mut().take() { let _ = res.call0(&wasm_bindgen::JsValue::NULL); }
    });
    let probe = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()).expect("probe RO");
    probe.observe(target);
    wait_frames(2).await;
    assert!(seen.get(), "probe RO must deliver initial observation");
    trigger();
    let _ = JsFuture::from(p).await;
    probe.disconnect();
}

#[wasm_bindgen_test]
async fn disconnect_before_pending_macrotask_resets_flush_and_delivers_resubscribed_node() {
    use nativeview_backend_web::microtask::debug_microtask_counts;
    use std::cell::RefCell;

    let container = make_mount_container("nv-wasm-lo-disconnect-reset");
    let store = Rc::new(RefCell::new(NodeStore::new()));
    let backend = Rc::new(RefCell::new(Some(WebBackend::mount_into(container.clone()))));
    let notify_count = Rc::new(Cell::new(0u32));
    let ncb = Rc::clone(&notify_count);
    backend.borrow_mut().as_mut().unwrap().set_on_event(move || ncb.set(ncb.get() + 1));

    let (first, second) = {
        let mut s = store.borrow_mut();
        let mut changes = ChangeSet::default();
        let mut tx = s.tx();
        let (a, b) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.edit::<Layout>(a).width(Length::points(120.0)).height(Length::points(40.0)).listeners(EventSet::one(LayoutEvent::Layout));
        tx.edit::<Layout>(b).width(Length::points(160.0)).height(Length::points(50.0));
        tx.commit_into(&mut changes);
        backend.borrow_mut().as_mut().unwrap().commit(&s, &changes).expect("mount a+b");
        (a, b)
    };
    wait_frames(3).await;
    let _ = drain_layout_events(backend.borrow_mut().as_mut().unwrap());
    assert_eq!(debug_microtask_counts(), (0, 0), "no stale pending macrotasks");

    let first_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", first.raw())).unwrap().unwrap();
    let count_at_disconnect = Rc::new(Cell::new(0u32));
    let (s_cb, b_cb, n_cb, c_cb) = (Rc::clone(&store), Rc::clone(&backend), Rc::clone(&notify_count), Rc::clone(&count_at_disconnect));
    run_in_same_resize_pass_after_trigger(
        &first_el,
        || {
            let mut s = store.borrow_mut();
            let mut changes = ChangeSet::default();
            { let mut tx = s.tx(); tx.edit::<Layout>(first).height(Length::points(90.0)); tx.commit_into(&mut changes); }
            backend.borrow_mut().as_mut().unwrap().commit(&s, &changes).expect("resize a");
        },
        move || {
            let (rp, jp) = debug_microtask_counts();
            assert!(rp >= 1 && jp >= 1, "expected pending layout macrotask before disconnect: ({rp},{jp})");
            let mut s = s_cb.borrow_mut();
            let mut changes = ChangeSet::default();
            { let mut tx = s.tx(); tx.edit::<Layout>(first).listeners(EventSet::EMPTY); tx.commit_into(&mut changes); }
            b_cb.borrow_mut().as_mut().unwrap().commit(&s, &changes).expect("disconnect final subscriber");
            assert!(!b_cb.borrow().as_ref().unwrap().has_layout_observer());
            assert_eq!(debug_microtask_counts(), (0, 0), "disconnect must cancel pending layout macrotask");
            c_cb.set(n_cb.get());
            { let mut tx = s.tx(); tx.edit::<Layout>(second).listeners(EventSet::one(LayoutEvent::Layout)); tx.commit_into(&mut changes); }
            b_cb.borrow_mut().as_mut().unwrap().commit(&s, &changes).expect("resubscribe second");
            assert!(b_cb.borrow().as_ref().unwrap().has_layout_observer());
        },
    ).await;

    wait_frames(4).await;
    assert!(notify_count.get() > count_at_disconnect.get(), "on_event must fire for resubscribed node");
    let events = drain_layout_events(backend.borrow_mut().as_mut().unwrap());
    assert!(events.iter().any(|&(id, _, _, w, h)| id == second && (w - 160.0).abs() <= 1.0 && (h - 50.0).abs() <= 1.0), "got {events:?}");

    // Dropping WebBackend while a layout macrotask is pending must cancel it so on_event never fires.
    let second_el = container.query_selector(&format!("[data-nv-id=\"{}\"]", second.raw())).unwrap().unwrap();
    let notify_before_drop = Rc::new(Cell::new(0u32));
    let (b_drop, n_snap, n_read) = (Rc::clone(&backend), Rc::clone(&notify_before_drop), Rc::clone(&notify_count));
    run_in_same_resize_pass_after_trigger(
        &second_el,
        || {
            let mut s = store.borrow_mut();
            let mut changes = ChangeSet::default();
            { let mut tx = s.tx(); tx.edit::<Layout>(second).height(Length::points(110.0)); tx.commit_into(&mut changes); }
            backend.borrow_mut().as_mut().unwrap().commit(&s, &changes).expect("resize second");
        },
        move || {
            let (rp, jp) = debug_microtask_counts();
            assert!(rp >= 1 && jp >= 1, "expected pending layout macrotask before drop: ({rp},{jp})");
            n_snap.set(n_read.get());
            drop(b_drop.borrow_mut().take());
            assert_eq!(debug_microtask_counts(), (0, 0), "drop must cancel pending layout macrotask");
        },
    ).await;

    wait_frames(4).await;
    assert_eq!(notify_count.get(), notify_before_drop.get(), "on_event must never fire after drop");
    container.remove();
}
