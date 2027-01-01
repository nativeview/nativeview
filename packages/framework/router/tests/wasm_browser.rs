//! Real browser `wasm32` integration tests for `BrowserHistoryBackend` and `WebHistoryAdapter`.
//!
//! Run in headless Google Chrome via:
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-router --target wasm32-unknown-unknown --test wasm_browser`

#![cfg(all(target_arch = "wasm32", feature = "web-dom"))]

use std::cell::Cell;
use std::rc::Rc;

use nativeview_router::{
    BrowserHistoryBackend, EntryState, HistoryBackend, QueryParams, Routable, RouterState,
    WebHistoryAdapter,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[derive(Debug, Clone, PartialEq, Eq)]
enum DemoRoute {
    Home,
    Docs { slug: String, tab: Option<String> },
    Settings,
}

impl Routable for DemoRoute {
    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".to_owned(),
            Self::Docs { slug, tab } => match tab {
                Some(t) => format!("/docs/{slug}?tab={t}"),
                None => format!("/docs/{slug}"),
            },
            Self::Settings => "/settings".to_owned(),
        }
    }

    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        let trimmed = path.trim_end_matches('/');
        if trimmed.is_empty() || trimmed == "/" {
            return Some(Self::Home);
        }
        if trimmed == "/settings" {
            return Some(Self::Settings);
        }
        if let Some(slug) = trimmed.strip_prefix("/docs/")
            && !slug.is_empty()
            && !slug.contains('/')
        {
            return Some(Self::Docs {
                slug: slug.to_owned(),
                tab: query.get("tab").map(str::to_owned),
            });
        }
        None
    }
}

fn state(entry_id: u64) -> EntryState {
    EntryState { entry_id, position: 0, last: 0, serials: vec![entry_id] }
}

fn reset_url(backend: &mut BrowserHistoryBackend) {
    backend.replace("/", &state(1));
}

#[wasm_bindgen_test]
fn browser_history_push_replace_and_base_path_sync() {
    let mut backend = BrowserHistoryBackend::new().expect("browser window + history");
    reset_url(&mut backend);

    let origin = backend.origin().expect("real HTTP origin");
    assert!(
        origin.starts_with("http://127.0.0.1:"),
        "unexpected test origin: {origin}"
    );
    let len_before = web_sys::window()
        .expect("window")
        .history()
        .expect("history")
        .length()
        .expect("history.length");

    let mut adapter: WebHistoryAdapter<DemoRoute, _> = WebHistoryAdapter::new("/app", backend);
    let mut router = RouterState::new(DemoRoute::Home);
    let docs = DemoRoute::Docs {
        slug: "routing".to_owned(),
        tab: Some("api".to_owned()),
    };

    let pushed = router.push(docs.clone()).expect("push docs");
    assert!(adapter.sync_transition(&pushed));
    let len_after_push = web_sys::window()
        .expect("window")
        .history()
        .expect("history")
        .length()
        .expect("history.length");
    assert!(
        len_after_push >= len_before,
        "pushState must not shrink history length"
    );
    assert_eq!(adapter.backend().current_href(), "/app/docs/routing?tab=api");
    // The entry carries its identity.
    let stored = adapter.backend().current_state().expect("entry state");
    assert_eq!((stored.entry_id, stored.position), (pushed.entry_id, 1));
    assert_eq!(stored.serials, pushed.views.serials());
    // Recording the same transition again is a no-op.
    assert!(!adapter.sync_transition(&pushed));
    assert_eq!(adapter.initial_route(), Some(docs.clone()));

    assert!(adapter.sync_transition(&router.replace(DemoRoute::Settings).expect("replace")));
    assert_eq!(adapter.backend().current_href(), "/app/settings");
    assert_eq!(adapter.initial_route(), Some(DemoRoute::Settings));

    // Guard redirect during apply_initial_route must rewrite browser URL via replaceState.
    let mut guarded_router = RouterState::new(DemoRoute::Home);
    guarded_router.add_guard(nativeview_router::guard_fn(|ctx| {
        if matches!(ctx.to, DemoRoute::Settings) {
            nativeview_router::GuardDecision::Redirect(DemoRoute::Home)
        } else {
            nativeview_router::GuardDecision::Allow
        }
    }));
    let applied = adapter.apply_initial_route(&mut guarded_router);
    assert_eq!(applied, Some(DemoRoute::Home));
    assert_eq!(adapter.backend().current_href(), "/app/");

    reset_url(adapter.backend_mut());
}

#[wasm_bindgen_test]
fn browser_popstate_dispatch_and_raii_drop_teardown() {
    let window = web_sys::window().expect("window");
    let pop_count = Rc::new(Cell::new(0u32));

    {
        let mut backend = BrowserHistoryBackend::new().expect("browser history");
        reset_url(&mut backend);
        assert!(!backend.has_popstate_listener());

        let count_cb = Rc::clone(&pop_count);
        backend
            .register_popstate(move || {
                count_cb.set(count_cb.get() + 1);
            })
            .expect("register popstate");
        assert!(backend.has_popstate_listener());

        let ev = web_sys::Event::new("popstate").expect("event");
        window.dispatch_event(&ev).expect("dispatch popstate");
        assert_eq!(pop_count.get(), 1);

        // Re-registering must detach the previous closure (no duplicate callbacks).
        let count_cb2 = Rc::clone(&pop_count);
        backend
            .register_popstate(move || {
                count_cb2.set(count_cb2.get() + 10);
            })
            .expect("re-register popstate");
        let ev2 = web_sys::Event::new("popstate").expect("event");
        window.dispatch_event(&ev2).expect("dispatch popstate 2");
        assert_eq!(pop_count.get(), 11);
    }

    // After Drop, dispatching popstate must NOT invoke the detached callback.
    let ev3 = web_sys::Event::new("popstate").expect("event");
    window.dispatch_event(&ev3).expect("dispatch popstate after drop");
    assert_eq!(pop_count.get(), 11);
}

#[wasm_bindgen_test]
fn browser_popstate_syncs_router_and_anchor_scroll_and_link_interception() {
    let window = web_sys::window().expect("window");
    let doc = window.document().expect("document");
    let body = doc.body().expect("body");

    let anchor_el = doc.create_element("div").expect("create div");
    anchor_el.set_id("router-test-anchor");
    body.append_child(&anchor_el).expect("append anchor");

    let mut backend = BrowserHistoryBackend::new().expect("browser history");
    reset_url(&mut backend);
    let origin = backend.origin().expect("origin");

    assert!(backend.scroll_to_anchor("router-test-anchor"));
    assert!(backend.scroll_to_anchor("#router-test-anchor"));
    assert!(!backend.scroll_to_anchor("does-not-exist-999"));
    backend.scroll_to_top();

    let mut router = RouterState::new(DemoRoute::Home);
    let mut adapter: WebHistoryAdapter<DemoRoute, _> = WebHistoryAdapter::new("", backend);

    let docs = DemoRoute::Docs {
        slug: "intro".to_owned(),
        tab: None,
    };
    let tr = router.push(docs.clone()).expect("push docs");
    assert!(adapter.sync_transition(&tr));
    assert_eq!(adapter.backend().current_href(), "/docs/intro");

    // Simulate the browser being at another entry, `/` with an anchor, then handle_popstate.
    adapter.backend_mut().replace("/#router-test-anchor", &state(1));
    let synced = adapter.handle_popstate(&mut router);
    assert_eq!(synced, Some(DemoRoute::Home));
    assert_eq!(router.current_route(), &DemoRoute::Home);

    // Same-origin vs cross-origin / modifier / middle-click / _blank link interception.
    assert_eq!(
        adapter.should_intercept_link_click(
            &format!("{origin}/settings"),
            false,
            false,
            false,
            false,
            0,
            None,
        ),
        Some("/settings".to_owned())
    );
    assert_eq!(
        adapter.should_intercept_link_click(
            &format!("{origin}/settings"),
            false,
            false,
            false,
            false,
            1,
            None,
        ),
        None
    );
    assert_eq!(
        adapter.should_intercept_link_click(
            &format!("{origin}/settings"),
            false,
            false,
            false,
            false,
            0,
            Some("_blank"),
        ),
        None
    );
    assert_eq!(
        adapter.should_intercept_link_click(
            "https://example.com/settings",
            false,
            false,
            false,
            false,
            0,
            None,
        ),
        None
    );

    reset_url(adapter.backend_mut());
    anchor_el.remove();
}

#[wasm_bindgen_test]
async fn browser_back_and_forward_report_the_entry_and_the_distance() {
    let mut backend = BrowserHistoryBackend::new().expect("browser history");
    reset_url(&mut backend);
    let mut router = RouterState::new(DemoRoute::Home);
    let mut adapter: WebHistoryAdapter<DemoRoute, _> = WebHistoryAdapter::new("", backend);
    adapter.apply_initial_route(&mut router);
    let mut ids = vec![router.current().entry_id];
    for slug in ["a", "b", "c"] {
        let route = DemoRoute::Docs { slug: slug.to_owned(), tab: None };
        let done = router.push(route).expect("push");
        adapter.sync_transition(&done);
        ids.push(done.entry_id);
    }
    let (popped, waiting) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(None::<std::task::Waker>)));
    let (seen, wake) = (Rc::clone(&popped), Rc::clone(&waiting));
    adapter
        .backend_mut()
        .register_popstate(move || {
            seen.set(true);
            if let Some(waker) = wake.take() {
                waker.wake();
            }
        })
        .expect("register popstate");
    for (from, to) in [(3usize, 0usize), (0, 2), (2, 1)] {
        let delta = to as isize - from as isize;
        adapter.backend_mut().go(delta);
        std::future::poll_fn(|cx| {
            if popped.replace(false) {
                return std::task::Poll::Ready(());
            }
            waiting.set(Some(cx.waker().clone()));
            std::task::Poll::Pending
        })
        .await;
        let arrival = adapter.handle_popstate_arrival(&mut router).expect("arrival");
        assert_eq!((arrival.from_entry_id, arrival.entry_id), (ids[from], ids[to]));
        assert_eq!((arrival.from_position, arrival.position), (from as u32, to as u32));
        assert_eq!(arrival.delta, delta);
    }
}
