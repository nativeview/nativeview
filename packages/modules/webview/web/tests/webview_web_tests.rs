//! Unit & integration tests for `nativeview-webview-web`: SSR bootstrap emission, zero-reload `commit_node`,
//! SSR `src` adoption, URL rejection, sandbox/unmounted status codes, `on_surface_teardown`, and
//! multi-surface isolation (`[INV:web-multi-surface-isolation]`).

use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};
use nativeview_backend_web::{WebBackend, WebStoreRenderer};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_webview::{WebView, WebViewAsyncBackend, WebViewBackend, WebViewConfig};
use nativeview_webview_web::{should_apply_iframe_src, WebWebView, WEBVIEW_SANDBOX_ATTR};

unsafe extern "C" fn count_events_cb(
    sink_ctx: *mut c_void,
    _target: SurfaceToken,
    _service_id: HostServiceId,
    _event_id: u32,
    _flags: u32,
    _ptr: *const u8,
    _len: usize,
) -> i32 {
    if !sink_ctx.is_null() {
        // SAFETY: `sink_ctx` points to a pinned `AtomicUsize` for the test duration.
        let counter = unsafe { &*(sink_ctx as *const AtomicUsize) };
        counter.fetch_add(1, Ordering::Relaxed);
    }
    NvModStatus::Ok.as_i32()
}

#[test]
fn ssr_emits_sandbox_and_initial_url_only_when_session_zero_and_commit_never_writes_src() {
    let webview = WebWebView::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n_ssr = tx.create();
    let n_bad = tx.create();
    let n_live = tx.create();
    tx.set_children(NodeId::ROOT, &[n_ssr, n_bad, n_live]);
    tx.edit::<WebView>(n_ssr)
        .session_id(0)
        .scrollable(false)
        .initial_url("https://nv.dev/embed");
    tx.edit::<WebView>(n_bad)
        .session_id(0)
        .initial_url("javascript:alert(1)");
    tx.edit::<WebView>(n_live)
        .session_id(7)
        .initial_url("https://nv.dev/should-not-appear-in-ssr");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = WebBackend::new();
    backend.table_registry_mut().register(webview.table_system());
    let html = backend.render_html(&store);

    assert!(html.contains(&format!("sandbox=\"{WEBVIEW_SANDBOX_ATTR}\"")));
    assert!(html.contains("referrerpolicy=\"no-referrer\""));
    assert!(html.contains("src=\"https://nv.dev/embed\""));
    assert!(html.contains("scrolling=\"no\""));
    assert!(!html.contains("javascript:alert"));
    assert!(!html.contains("should-not-appear-in-ssr"));
    assert!(html.contains("data-nv-webview-session=\"7\""));

    // Mirror commit: `commit_node` MUST NEVER call `ctx.set_attr(node, "src", ...)`!
    let mut renderer = WebStoreRenderer::new().with_table_system(webview.table_system());
    renderer.commit(&store, &changes).expect("commit");
    for nid in [n_ssr, n_bad, n_live] {
        let attrs = renderer.plugin_attrs(nid);
        assert!(
            !attrs.iter().any(|(k, _)| k == "src"),
            "commit_node must never write `src` on node {nid:?}, got {attrs:?}"
        );
    }
}

#[test]
fn ssr_src_adoption_skips_redundant_writes() {
    assert!(!should_apply_iframe_src(Some("https://nv.dev/docs"), "https://nv.dev/docs"));
    assert!(!should_apply_iframe_src(None, ""));
    assert!(!should_apply_iframe_src(Some("https://nv.dev/docs"), ""));
    assert!(should_apply_iframe_src(None, "https://nv.dev/docs"));
    assert!(should_apply_iframe_src(
        Some("https://nv.dev/old"),
        "https://nv.dev/new"
    ));
}

#[test]
fn web_webview_sandbox_errors_url_rejection_teardown_and_multi_surface_isolation() {
    let s1 = SurfaceToken::new(SurfaceId::from_raw_or_null(1), 1);
    let s2 = SurfaceToken::new(SurfaceId::from_raw_or_null(2), 1);

    let wv1 = WebWebView::new();
    let wv2 = WebWebView::new();
    assert_ne!(wv1.registry().registry_id(), wv2.registry().registry_id());

    let caps = wv1.capabilities(s1).expect("capabilities");
    assert!(caps.supported);
    assert!(caps.supports_post_message);
    assert!(caps.supports_load_html);
    assert!(!caps.supports_evaluate_script);
    assert!(!caps.supports_history_query);

    // Reject unsafe URLs at session creation and navigation.
    assert_eq!(
        wv1.create_session(
            s1,
            WebViewConfig {
                initial_url: "data:text/html,<script>alert(1)</script>".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        ),
        Err(NvModStatus::InvalidArg)
    );

    let sid1 = wv1
        .create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/a".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        )
        .expect("create sid1");
    let sid1_other_surface = wv1
        .create_session(
            s2,
            WebViewConfig {
                initial_url: "https://example.com/b".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        )
        .expect("create sid1_other_surface");
    let sid2 = wv2
        .create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/isolated".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        )
        .expect("create sid2");

    assert_eq!(
        wv1.navigate(s1, sid1, "vbscript:msgbox(1)"),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        wv1.navigate(s1, sid1, "//evil.example/x"),
        Err(NvModStatus::InvalidArg)
    );

    // Unmounted session returns explicit NotFound for post_message, history ops, and evaluate_script.
    assert_eq!(
        wv1.post_message(s1, sid1, "hello"),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(wv1.go_back(s1, sid1), Err(NvModStatus::NotFound));
    assert_eq!(wv1.go_forward(s1, sid1), Err(NvModStatus::NotFound));
    let eval_res = Arc::new(Mutex::new(None));
    let eval_cb = Arc::clone(&eval_res);
    wv1.evaluate_script(
        s1,
        sid1,
        "document.title",
        Box::new(move |r| *eval_cb.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        eval_res.lock().expect("lock").take(),
        Some(Err(NvModStatus::NotFound))
    );

    // Mount session on NodeId::ROOT: 1-to-1 lock blocks a rival node, post_message succeeds, and
    // sandbox-blocked history / evaluate_script return explicit PermissionDenied.
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n1 = tx.create();
    let n2 = tx.create();
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    assert!(wv1.registry().attach_node(n1, sid1).is_some());
    assert!(wv1.registry().attach_node(n2, sid1).is_none());
    assert!(wv1.navigation_state(s1, sid1).expect("nav").attached);
    assert_eq!(wv1.post_message(s1, sid1, "hello"), Ok(()));
    assert_eq!(wv1.go_back(s1, sid1), Err(NvModStatus::PermissionDenied));
    assert_eq!(wv1.go_forward(s1, sid1), Err(NvModStatus::PermissionDenied));
    let eval_cb2 = Arc::clone(&eval_res);
    wv1.evaluate_script(
        s1,
        sid1,
        "document.title",
        Box::new(move |r| *eval_cb2.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        eval_res.lock().expect("lock").take(),
        Some(Err(NvModStatus::PermissionDenied))
    );

    // Surface teardown on wv1 closes only s1's session, leaving s2 on wv1 and s1 on wv2 untouched!
    wv1.on_surface_teardown(s1);
    assert_eq!(wv1.session_count(), 1);
    assert_eq!(wv1.current_url(s1, sid1), Err(NvModStatus::NotFound));
    assert_eq!(
        wv1.current_url(s2, sid1_other_surface).expect("s2 alive"),
        "https://example.com/b"
    );
    assert_eq!(wv2.session_count(), 1);
    assert_eq!(
        wv2.current_url(s1, sid2).expect("wv2 isolated"),
        "https://example.com/isolated"
    );
}

#[test]
fn web_webview_no_premature_load_start_null_owner_suppressed_and_node_switch_detach() {
    let event_count = Box::new(AtomicUsize::new(0));
    let sink = NvDirectEventSink {
        sink_ctx: (&*event_count as *const AtomicUsize) as *mut c_void,
        emit_fn: Some(count_events_cb),
    };
    let s1 = SurfaceToken::new(SurfaceId::from_raw_or_null(1), 1);
    let wv = WebWebView::new();
    wv.set_event_sink(Some(sink));

    // Pre-mount create_session & navigate must NOT emit premature `load_start` (preserves SSR
    // zero-reload hydration without orphaned `load_start` events).
    let sid_a = wv
        .create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/ssr".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        )
        .expect("create sid_a");
    wv.navigate(s1, sid_a, "https://example.com/staged")
        .expect("staged navigate");
    assert_eq!(event_count.load(Ordering::Relaxed), 0);
    assert!(!wv.navigation_state(s1, sid_a).expect("nav").is_loading);

    // Null-owner mounted session MUST NOT broadcast `SurfaceToken::NULL` events.
    let sid_null = wv
        .create_session(
            SurfaceToken::NULL,
            WebViewConfig {
                initial_url: "https://example.com/null".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
            },
        )
        .expect("create sid_null");
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n1 = tx.create();
    let n2 = tx.create();
    tx.set_children(NodeId::ROOT, &[n1, n2]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    assert!(wv.registry().attach_node(n1, sid_null).is_some());
    wv.navigate(SurfaceToken::NULL, sid_null, "https://example.com/null2")
        .expect("null navigate");
    assert_eq!(event_count.load(Ordering::Relaxed), 0);

    // Switching n1 from sid_null -> sid_a (while sid_a is already locked on n2) MUST still
    // displace sid_null cleanly via `detach_node_if_other`.
    assert!(wv.registry().attach_node(n2, sid_a).is_some());
    assert_eq!(wv.registry().detach_node_if_other(n1, sid_a), Some(sid_null));
    assert!(!wv.navigation_state(SurfaceToken::NULL, sid_null).expect("detached").attached);
    assert!(wv.registry().attach_node(n1, sid_a).is_none());

    // Mounted navigate on real-owner session emits `load_start` once; remove_node & reset detach.
    wv.navigate(s1, sid_a, "https://example.com/live")
        .expect("live navigate");
    assert_eq!(event_count.load(Ordering::Relaxed), 1);

    let mut renderer = WebStoreRenderer::new().with_table_system(wv.table_system());
    let mut tx2 = store.tx();
    tx2.edit::<WebView>(n2).session_id(sid_a);
    let mut c2 = ChangeSet::default();
    tx2.commit_into(&mut c2);
    renderer.commit(&store, &c2).expect("commit n2");

    let mut tx3 = store.tx();
    tx3.set_children(NodeId::ROOT, &[n1]);
    tx3.remove(n2);
    let mut c3 = ChangeSet::default();
    tx3.commit_into(&mut c3);
    renderer.commit(&store, &c3).expect("remove n2");
    assert!(!wv.navigation_state(s1, sid_a).expect("detached on remove").attached);

    // Re-attach to n1 and verify `renderer.reset()` detaches all nodes cleanly.
    assert!(wv.registry().attach_node(n1, sid_a).is_some());
    assert!(wv.navigation_state(s1, sid_a).expect("reattached").attached);
    renderer.reset();
    assert!(!wv.navigation_state(s1, sid_a).expect("detached on reset").attached);
}
