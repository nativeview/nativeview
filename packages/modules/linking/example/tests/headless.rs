//! Headless reactive Direct-FFI, `nv.link` table, `LinkDragContributor`, and `LinkWebSystem` SSR
//! verification for `packages/modules/linking/example`.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_backend_web::{SsrDocumentOptions, WebBackend};
use nativeview_engine::drag::DragPayloadContributor as _;
use nativeview_linking::{Link, LinkDragContributor, LinkRel, LinkTarget};
use nativeview_linking_showcase::app::LinkingShowcaseApp;
use nativeview_linking_showcase::desktop::LinkingDesktopBridge;
use nativeview_linking_showcase::state::DEMO_INBOX_URL;
use nativeview_linking_web::install_linking_web;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

fn text_of(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("node with test_id must exist");
    app.surface()
        .store()
        .try_row::<TextContent>(id)
        .map(|r| r.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn headless_direct_ffi_roundtrips_validation_open_drain_and_link_table_mutations() {
    let bridge = LinkingDesktopBridge::new();
    let memory = bridge.memory().expect("MemoryLinking").clone();
    memory.enqueue_url("nv://inbox/second-99").expect("enqueue 2");

    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, LinkingShowcaseApp::new);
    app.bind_direct_host_sync(Some(bridge.direct_env()));
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp| {
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app);

    // 1. Default preset writes `Link` row & `LinkDragContributor` emits `text/uri-list`.
    let anchor = app
        .surface()
        .store()
        .get_by_test_id("linking-anchor-node")
        .expect("anchor node");
    {
        let row = app
            .surface()
            .store()
            .try_row::<Link>(anchor)
            .expect("Link row attached");
        assert_eq!(row.href(), "https://nativeview.org/docs");
        assert_eq!(row.target(), LinkTarget::Blank);
        assert_eq!(row.rel(), LinkRel::NOOPENER.union(LinkRel::NOREFERRER));
    }
    let drag = LinkDragContributor
        .contribute(app.surface().store(), anchor)
        .expect("LinkDragContributor must emit payload");
    assert_eq!(drag.mime, "text/uri-list");
    assert_eq!(drag.uris, vec!["https://nativeview.org/docs"]);

    // 2. Direct-FFI `can_open_url` & `open_url` on HTTPS preset.
    press_test_id(app.surface_mut(), "btn-can-open").expect("can_open");
    flush(&mut app);
    assert!(text_of(&app, "linking-check-result").contains("Allowed (true)"));

    press_test_id(app.surface_mut(), "btn-open-url").expect("open_url");
    flush(&mut app);
    assert_eq!(
        memory.opened_urls(),
        vec!["https://nativeview.org/docs".to_owned()]
    );
    assert!(text_of(&app, "linking-check-result").contains("Opened: 1"));

    // 3. FIFO pending deep-link drain via Direct-FFI `take_pending_url`.
    press_test_id(app.surface_mut(), "btn-drain-pending").expect("drain 1");
    flush(&mut app);
    assert!(text_of(&app, "linking-drained-url").contains(DEMO_INBOX_URL));

    press_test_id(app.surface_mut(), "btn-drain-pending").expect("drain 2");
    flush(&mut app);
    assert!(text_of(&app, "linking-drained-url").contains("nv://inbox/second-99"));

    press_test_id(app.surface_mut(), "btn-drain-pending").expect("drain empty");
    flush(&mut app);
    assert!(text_of(&app, "linking-drained-url").contains("(none)"));

    // 4. Switch to `javascript:alert(1)` -> denied by `can_open_url` and rejected by `open_url`.
    press_test_id(app.surface_mut(), "preset-blocked").expect("select blocked");
    press_test_id(app.surface_mut(), "btn-can-open").expect("can_open blocked");
    press_test_id(app.surface_mut(), "btn-open-url").expect("open blocked");
    flush(&mut app);
    assert!(text_of(&app, "linking-check-result").contains("Denied (false)"));
    assert!(text_of(&app, "linking-error-readout").contains("Unsupported"));
    assert_eq!(
        memory.opened_urls(),
        vec!["https://nativeview.org/docs".to_owned()]
    );

    // 5. Switch target & rel and verify `Link` table updates.
    press_test_id(app.surface_mut(), "preset-mailto").expect("select mailto");
    press_test_id(app.surface_mut(), "target-parent").expect("select _parent");
    press_test_id(app.surface_mut(), "rel-nofollow").expect("select nofollow");
    flush(&mut app);
    let row = app
        .surface()
        .store()
        .try_row::<Link>(anchor)
        .expect("updated Link row");
    assert_eq!(row.href(), "mailto:hello@nativeview.org");
    assert_eq!(row.target(), LinkTarget::Parent);
    assert_eq!(row.rel(), LinkRel::NOFOLLOW);

    app.bind_direct_host_sync(None);
}

#[test]
fn link_web_system_ssr_emits_safe_anchor_and_strips_javascript_href() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, LinkingShowcaseApp::new);
    let mut web = WebBackend::new();
    install_linking_web(&mut web);

    app.surface_mut()
        .commit_to(FrameId(1), &mut web)
        .expect("initial web commit");

    let doc_https = web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(
        doc_https.contains("href=\"https://nativeview.org/docs\""),
        "expected safe https href in SSR: {doc_https}"
    );
    assert!(doc_https.contains("target=\"_blank\""), "{doc_https}");
    assert!(
        doc_https.contains("rel=\"noopener noreferrer\""),
        "{doc_https}"
    );

    // Switch to `javascript:alert(1)` -> LinkWebSystem must strip unsafe `href` from SSR `<a>`.
    press_test_id(app.surface_mut(), "preset-blocked").expect("select blocked");
    app.surface_mut()
        .commit_to(FrameId(2), &mut web)
        .expect("blocked web commit");

    let anchor = app
        .surface()
        .store()
        .get_by_test_id("linking-anchor-node")
        .expect("anchor");
    let href_attr = web
        .renderer()
        .plugin_attrs(anchor)
        .iter()
        .find(|(k, _)| k == "href");
    assert_eq!(href_attr, None, "unsafe javascript: href must be stripped");

    let doc_blocked =
        web.render_ssr_document(app.surface().store(), &SsrDocumentOptions::default());
    assert!(
        !doc_blocked.contains("href=\"javascript:"),
        "unsafe javascript: href must never appear in SSR output: {doc_blocked}"
    );
}
