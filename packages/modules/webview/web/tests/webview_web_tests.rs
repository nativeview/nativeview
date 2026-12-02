//! Unit & integration tests for `nve-webview-web`: SSR bootstrap emission, zero-reload `commit_node`,
//! SSR `src` adoption, URL rejection, sandbox/unmounted status codes, `on_surface_teardown`, and
//! multi-surface isolation (`[INV:web-multi-surface-isolation]`).

use std::sync::{Arc, Mutex};

use nve_abi::{NveModStatus, SurfaceId, SurfaceToken};
use nve_backend_web::{WebBackend, WebStoreRenderer};
use nve_engine::StoreBackend;
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_webview::{WebView, WebViewAsyncBackend, WebViewBackend, WebViewConfig};
use nve_webview_web::{should_apply_iframe_src, WebWebView, WEBVIEW_SANDBOX_ATTR};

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
        .initial_url("https://nve.dev/embed");
    tx.edit::<WebView>(n_bad)
        .session_id(0)
        .initial_url("javascript:alert(1)");
    tx.edit::<WebView>(n_live)
        .session_id(7)
        .initial_url("https://nve.dev/should-not-appear-in-ssr");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = WebBackend::new();
    backend.table_registry_mut().register(webview.table_system());
    let html = backend.render_html(&store);

    assert!(html.contains(&format!("sandbox=\"{WEBVIEW_SANDBOX_ATTR}\"")));
    assert!(html.contains("referrerpolicy=\"no-referrer\""));
    assert!(html.contains("src=\"https://nve.dev/embed\""));
    assert!(html.contains("scrolling=\"no\""));
    assert!(!html.contains("javascript:alert"));
    assert!(!html.contains("should-not-appear-in-ssr"));
    assert!(html.contains("data-nve-webview-session=\"7\""));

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
    assert!(!should_apply_iframe_src(Some("https://nve.dev/docs"), "https://nve.dev/docs"));
    assert!(!should_apply_iframe_src(None, ""));
    assert!(!should_apply_iframe_src(Some("https://nve.dev/docs"), ""));
    assert!(should_apply_iframe_src(None, "https://nve.dev/docs"));
    assert!(should_apply_iframe_src(
        Some("https://nve.dev/old"),
        "https://nve.dev/new"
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
        Err(NveModStatus::InvalidArg)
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
        Err(NveModStatus::InvalidArg)
    );
    assert_eq!(
        wv1.navigate(s1, sid1, "//evil.example/x"),
        Err(NveModStatus::InvalidArg)
    );

    // Unmounted session returns explicit NotFound for post_message, history ops, and evaluate_script.
    assert_eq!(
        wv1.post_message(s1, sid1, "hello"),
        Err(NveModStatus::NotFound)
    );
    assert_eq!(wv1.go_back(s1, sid1), Err(NveModStatus::NotFound));
    assert_eq!(wv1.go_forward(s1, sid1), Err(NveModStatus::NotFound));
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
        Some(Err(NveModStatus::NotFound))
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
    assert_eq!(wv1.go_back(s1, sid1), Err(NveModStatus::PermissionDenied));
    assert_eq!(wv1.go_forward(s1, sid1), Err(NveModStatus::PermissionDenied));
    let eval_cb2 = Arc::clone(&eval_res);
    wv1.evaluate_script(
        s1,
        sid1,
        "document.title",
        Box::new(move |r| *eval_cb2.lock().expect("lock") = Some(r)),
    );
    assert_eq!(
        eval_res.lock().expect("lock").take(),
        Some(Err(NveModStatus::PermissionDenied))
    );

    // Surface teardown on wv1 closes only s1's session, leaving s2 on wv1 and s1 on wv2 untouched!
    wv1.on_surface_teardown(s1);
    assert_eq!(wv1.session_count(), 1);
    assert_eq!(wv1.current_url(s1, sid1), Err(NveModStatus::NotFound));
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
