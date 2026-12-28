//! Unit & integration tests for `nativeview-webview-web`: SSR bootstrap emission, zero-reload
//! `commit_node`, URL rejection, `web_web_view` wrapper, and surface teardown.
//! Browser iframe DOM, 1-to-1 mount lock, SSR adoption, sandbox PermissionDenied, and lazy `window`
//! `"message"` listener tests run in `js/host.test.mjs` via `web_host_js_typecheck`.

use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_backend_web::{WebBackend, WebStoreRenderer};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_webview::{WebView, WebViewBackend, WebViewConfig};
use nativeview_webview_web::{
    web_web_view, WebViewWebSystem, WEBVIEW_INITIAL_URL_ATTR, WEBVIEW_SANDBOX_ATTR,
    WEBVIEW_SESSION_ATTR,
};

#[test]
fn ssr_emits_sandbox_and_initial_url_only_when_session_zero_and_commit_never_writes_src() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n_ssr = tx.create();
    let n_bad = tx.create();
    let n_live = tx.create();
    tx.set_children(NodeId::ROOT, &[n_ssr, n_bad, n_live]);
    tx.edit::<WebView>(n_ssr)
        .session_id(nativeview_webview::WebViewSessionId::NONE)
        .scrollable(false)
        .initial_url("https://nv.dev/embed");
    tx.edit::<WebView>(n_bad)
        .session_id(nativeview_webview::WebViewSessionId::NONE)
        .initial_url("javascript:alert(1)");
    tx.edit::<WebView>(n_live)
        .session_id(nativeview_webview::WebViewSessionId(7))
        .initial_url("https://nv.dev/should-not-appear-in-ssr");
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    let mut backend = WebBackend::new();
    backend.table_registry_mut().register(WebViewWebSystem);
    let html = backend.render_html(&store);

    assert!(html.contains(&format!("sandbox=\"{WEBVIEW_SANDBOX_ATTR}\"")));
    assert!(html.contains("referrerpolicy=\"no-referrer\""));
    assert!(html.contains("src=\"https://nv.dev/embed\""));
    assert!(html.contains("scrolling=\"no\""));
    assert!(!html.contains("javascript:alert"));
    assert!(!html.contains("should-not-appear-in-ssr"));
    assert!(html.contains(&format!("{WEBVIEW_SESSION_ATTR}=\"7\"")));

    // Mirror commit: `commit_node` MUST NEVER call `ctx.set_attr(node, "src", ...)`!
    let mut renderer = WebStoreRenderer::new().with_table_system(WebViewWebSystem);
    renderer.set_track_connected_sync(true);
    renderer.commit(&store, &changes).expect("commit");
    for nid in [n_ssr, n_bad, n_live] {
        let attrs = renderer.plugin_attrs(nid);
        assert!(
            !attrs.iter().any(|(k, _)| k == "src"),
            "commit_node must never write `src` on node {nid:?}, got {attrs:?}"
        );
    }
    assert!(renderer
        .plugin_attrs(n_ssr)
        .iter()
        .any(|(k, v)| k == WEBVIEW_INITIAL_URL_ATTR && v == "https://nv.dev/embed"));
    assert!(!renderer
        .plugin_attrs(n_bad)
        .iter()
        .any(|(k, _)| k == WEBVIEW_INITIAL_URL_ATTR));
    assert!(renderer
        .plugin_attrs(n_live)
        .iter()
        .any(|(k, v)| k == WEBVIEW_SESSION_ATTR && v == "7"));
    let syncs = renderer.drain_connected_sync_requests();
    assert_eq!(
        syncs,
        vec![
            (WebView::slot(), n_ssr),
            (WebView::slot(), n_bad),
            (WebView::slot(), n_live),
        ]
    );

    // Incremental commit (e.g. toggling `scrollable`) MUST NOT overwrite `sandbox` or re-trigger
    // `request_connected_sync`, preserving per-session `sandbox`/`credentialless` set by `host.js`.
    let mut tx2 = store.tx();
    tx2.edit::<WebView>(n_live).scrollable(false);
    let mut changes2 = ChangeSet::default();
    tx2.commit_into(&mut changes2);
    renderer.commit(&store, &changes2).expect("incremental commit");
    assert!(renderer
        .plugin_attrs(n_live)
        .iter()
        .any(|(k, v)| k == "scrolling" && v == "no"));
    assert!(
        renderer.drain_connected_sync_requests().is_empty(),
        "scrollable-only commit must not request connected sync"
    );

    // Also verify incremental commit_node directly emits zero `sandbox` attribute mutations on a
    // clean renderer when `dirty_words` only marks `SCROLLABLE`.
    let mut incremental_renderer = WebStoreRenderer::new().with_table_system(WebViewWebSystem);
    incremental_renderer.commit(&store, &changes2).expect("incremental-only commit");
    assert!(
        !incremental_renderer
            .plugin_attrs(n_live)
            .iter()
            .any(|(k, _)| k == "sandbox"),
        "incremental commit_node must not overwrite `sandbox` set by host.js"
    );
}

#[test]
fn web_webview_wrapper_validates_urls_and_isolates_surfaces() {
    let s1 = SurfaceToken::new(SurfaceId::from_raw_or_null(1), 1);
    let s2 = SurfaceToken::new(SurfaceId::from_raw_or_null(2), 1);
    let wv = web_web_view();

    assert_eq!(
        wv.create_session(
            s1,
            WebViewConfig {
                initial_url: "data:text/html,<script>alert(1)</script>".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: None,
                ephemeral: false,
            },
        ),
        Err(NvModStatus::InvalidArg)
    );

    assert_eq!(
        wv.create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/a".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: Some("../escape".into()),
                ephemeral: false,
            },
        ),
        Err(NvModStatus::InvalidArg)
    );

    let sid1 = wv
        .create_session(
            s1,
            WebViewConfig {
                initial_url: "https://example.com/a".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: Some("origin_web_a".into()),
                ephemeral: false,
            },
        )
        .expect("create sid1");
    let sid2 = wv
        .create_session(
            s2,
            WebViewConfig {
                initial_url: "https://example.com/b".into(),
                allows_back_forward: true,
                javascript_enabled: true,
                user_agent: None,
                data_partition: None,
                ephemeral: true,
            },
        )
        .expect("create sid2");

    assert_eq!(wv.navigate(s1, sid1, "vbscript:msgbox(1)"), Err(NvModStatus::InvalidArg));
    assert_eq!(wv.navigate(s1, sid1, "//evil.example/x"), Err(NvModStatus::InvalidArg));
    assert_eq!(wv.current_url(s2, sid1), Err(NvModStatus::NotFound));

    wv.on_surface_teardown(s1);
    assert_eq!(wv.current_url(s1, sid1), Err(NvModStatus::NotFound));
    assert_eq!(wv.current_url(s2, sid2).expect("s2 alive"), "https://example.com/b");
}
