//! Integration tests for embedded Rust API reference pages, inline code auto-linking,
//! `HoverCard` quick-doc popovers, API sidebar/ToC, and unified `⌘K` API search.

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_docs::{
    DocsAppState, DocsHostServices, DocsNavSection, DocsRoute, DocsSiteConfig, DocsStateHandle,
    DocsViewport, PlaygroundRegistry, create_docs_surface_with_state,
};
use nativeview_linking::Link as LinkTable;
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiMember, ApiMemberKind, CompileOptions, SiteSource,
    compile_site,
};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_web_html_web::register_web_html_systems;

fn has_link_href(store: &NodeStore, href: &str) -> bool {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store.try_row::<LinkTable>(id).is_some_and(|l| l.href() == href) {
            return true;
        }
        stack.extend_from_slice(store.children(id));
    }
    false
}

fn sample_api_index() -> ApiIndex {
    ApiIndex {
        crates: vec![
            ApiCrate {
                name: "nativeview-view".into(),
                lib_name: "nativeview_view".into(),
                version: "0.1.0-rc.1".into(),
                summary: "Declarative UI view macro and primitives.".into(),
                docs: "Core declarative UI layer.".into(),
                published: true,
            },
            ApiCrate {
                name: "nativeview-camera".into(),
                lib_name: "nativeview_camera".into(),
                version: "0.1.0-rc.1".into(),
                summary: "Cross-platform camera capture.".into(),
                docs: "Camera capture module docs.".into(),
                published: false,
            },
        ],
        items: vec![
            ApiItem {
                crate_idx: 0,
                kind: ApiItemKind::Macro,
                name: "view".into(),
                module_path: String::new(),
                signature: "macro_rules! view".into(),
                summary: "Build a declarative UI view tree.".into(),
                docs: "Constructs typed UI nodes.".into(),
                source_file: "packages/core/view/src/lib.rs".into(),
                source_line: 12,
                members: vec![],
            },
            ApiItem {
                crate_idx: 1,
                kind: ApiItemKind::Struct,
                name: "DirectCameraClient".into(),
                module_path: String::new(),
                signature: "pub struct DirectCameraClient".into(),
                summary: "Direct-FFI camera host client.".into(),
                docs: "Controls camera sessions and photo capture.".into(),
                source_file: "packages/modules/camera/src/spec.rs".into(),
                source_line: 25,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "take_photo".into(),
                    signature:
                        "pub fn take_photo(&self, mode: CameraResizeMode) -> Option<u64>".into(),
                    summary: "Captures a still photo.".into(),
                    docs: "Triggers an asynchronous still capture.".into(),
                }],
            },
            ApiItem {
                crate_idx: 1,
                kind: ApiItemKind::Enum,
                name: "CameraResizeMode".into(),
                module_path: String::new(),
                signature: "pub enum CameraResizeMode".into(),
                summary: "Preview aspect-fit mode.".into(),
                docs: "Controls preview scaling.".into(),
                source_file: "packages/modules/camera/src/table.rs".into(),
                source_line: 10,
                members: vec![],
            },
        ],
    }
}

fn sample_site() -> Arc<nativeview_mdx::CompiledSite> {
    let mut src = SiteSource::new();
    src.insert(
        "modules/camera/index.mdx",
        "---\ntitle: Camera\n---\n\nUse `view!`, `DirectCameraClient`, `DirectCameraClient::take_photo()`, and `plain_unlinked_code`.\n",
    );
    Arc::new(compile_site(&src, &CompileOptions::default()))
}

fn sample_config(handle: DocsStateHandle) -> DocsSiteConfig {
    DocsSiteConfig::new("Test Docs")
        .with_docs_prefix("/docs")
        .with_github_repo("https://github.com/nativeview/nativeview")
        .with_state_handle(handle)
        .with_sections(vec![
            DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
            DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
        ])
}

#[test]
fn auto_links_inline_api_symbols_and_leaves_plain_code_unlinked() {
    let handle = DocsStateHandle::new();
    let api = Arc::new(sample_api_index());
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        sample_site(),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/modules/camera"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(api);

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit camera docs page");

    let ssr = backend.render_ssr(surface.store());
    assert!(
        has_link_href(surface.store(), "/docs/api/nativeview-view/macro.view"),
        "expected view! to auto-link to /docs/api/nativeview-view/macro.view"
    );
    assert!(
        has_link_href(
            surface.store(),
            "/docs/api/nativeview-camera/struct.DirectCameraClient#method.take_photo"
        ),
        "expected DirectCameraClient::take_photo() to auto-link with #method.take_photo anchor"
    );
    assert!(
        ssr.html.contains("data-testid=\"docs-inline-api-link\""),
        "expected linked API inline chips"
    );
    assert!(
        ssr.html.contains("data-testid=\"docs-inline-code\""),
        "expected unlinked plain_unlinked_code chip"
    );

    // Clicking an inline API link navigates directly to the API item page.
    let link_node = surface
        .store()
        .find_by_test_id("docs-inline-api-link")
        .expect("inline api link node");
    let mut ev = EventBatchBuf::new();
    ev.push_press(SurfaceId::ROOT, link_node, TimestampUs(1000), 5.0, 5.0);
    assert!(surface.dispatch_events(ev.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit navigated api item page");

    let active_route = handle
        .read_with(|s| s.active_route.as_str().to_owned())
        .expect("bound state");
    assert_eq!(active_route, "/docs/api/nativeview-view/macro.view");
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-item-macro-view")
            .is_some(),
        "expected native ApiItemView to render after clicking inline link"
    );
    assert!(
        surface.store().find_by_test_id("docs-api-sidebar").is_some(),
        "expected ApiSidebarView to render on /docs/api/* routes"
    );
}

#[test]
fn renders_api_index_crate_item_and_unified_search_hits() {
    let handle = DocsStateHandle::new();
    let api = Arc::new(sample_api_index());
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        sample_site(),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/api/nativeview-camera/struct.DirectCameraClient"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(Arc::clone(&api));

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit direct api item route");

    let ssr = backend.render_ssr(surface.store());
    assert!(ssr.html.contains("DirectCameraClient"));
    assert!(ssr.html.contains("take_photo"));
    assert!(
        has_link_href(
            surface.store(),
            "https://github.com/nativeview/nativeview/blob/main/packages/modules/camera/src/spec.rs#L25"
        ),
        "expected [source] GitHub link with line anchor"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-toc-method.take_photo")
            .is_some(),
        "expected method anchor in right-rail ToC"
    );

    // Unified ⌘K search includes API symbols and members.
    handle.write_with(|s| s.set_search_query("take_photo".into()));
    let hits = handle
        .read_with(|s| s.search_hits(10))
        .expect("search hits");
    assert!(
        hits.iter().any(|h| {
            h.route == "/api/nativeview-camera/struct.DirectCameraClient"
                && h.anchor == "method.take_photo"
        }),
        "expected API method hit in unified search, got: {hits:?}"
    );
}

#[test]
fn dynamic_api_index_hydration_upgrades_inline_code_to_links() {
    let handle = DocsStateHandle::new();
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        sample_site(),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/modules/camera"),
        DocsViewport::desktop_default(),
    );

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit before api hydration");
    assert!(
        surface
            .store()
            .find_by_test_id("docs-inline-api-link")
            .is_none(),
        "before api.nv-api loads, inline code should stay plain"
    );

    let encoded = sample_api_index().encode().expect("encode api index");
    let loaded = handle
        .load_api_index_bytes(&encoded)
        .expect("bound")
        .expect("decode");
    assert_eq!(loaded, 3);

    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit after api hydration");
    assert!(
        surface
            .store()
            .find_by_test_id("docs-inline-api-link")
            .is_some(),
        "after api.nv-api loads, inline code should upgrade reactively to API links"
    );
}

#[test]
fn signature_type_cross_references_link_workspace_and_std_types() {
    let handle = DocsStateHandle::new();
    let api = Arc::new(sample_api_index());
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        sample_site(),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/api/nativeview-camera/struct.DirectCameraClient"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(api);

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit DirectCameraClient page");

    // Workspace type inside method signature resolves to its API route.
    assert!(
        has_link_href(
            surface.store(),
            "/docs/api/nativeview-camera/enum.CameraResizeMode"
        ),
        "expected CameraResizeMode in signature to link to enum.CameraResizeMode"
    );
    // Rust stdlib types/primitives inside signature resolve to doc.rust-lang.org/std.
    assert!(
        has_link_href(
            surface.store(),
            "https://doc.rust-lang.org/std/option/enum.Option.html"
        ),
        "expected Option in signature to link to std Option docs"
    );
    assert!(
        has_link_href(
            surface.store(),
            "https://doc.rust-lang.org/std/primitive.u64.html"
        ),
        "expected u64 in signature to link to std u64 docs"
    );
    // Clicking the workspace signature type link navigates directly to that type's API page.
    let sig_link = surface
        .store()
        .find_by_test_id("docs-code-api-link")
        .expect("signature type link node");
    let mut ev = EventBatchBuf::new();
    ev.push_press(SurfaceId::ROOT, sig_link, TimestampUs(2000), 5.0, 5.0);
    assert!(surface.dispatch_events(ev.as_validated()));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit navigated CameraResizeMode page");

    let active_route = handle
        .read_with(|s| s.active_route.as_str().to_owned())
        .expect("bound state");
    assert_eq!(
        active_route,
        "/docs/api/nativeview-camera/enum.CameraResizeMode"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-item-enum-CameraResizeMode")
            .is_some(),
        "expected CameraResizeMode API page after clicking signature type link"
    );
}
