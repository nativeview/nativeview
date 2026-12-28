//! Integration tests for language-aware `/api` rendering, unavailable crate/item states,
//! per-language syntax highlighting, sidebar filtering, and `⌘K` search across `DocsLanguage`.

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_docs::{
    DocsAppState, DocsHostServices, DocsLanguage, DocsNavSection, DocsRoute, DocsSiteConfig,
    DocsStateHandle, DocsViewport, PlaygroundRegistry, create_docs_surface_with_state,
};
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, ApiLanguage, ApiMember, ApiMemberKind,
    CompileOptions, SiteSource, compile_site,
};
use nativeview_store::NodeStore;
use nativeview_tables::TestIdExt;
use nativeview_linking::Link as LinkTable;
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

fn multilang_api_index() -> ApiIndex {
    ApiIndex::new(
        vec![
            ApiCrate {
                name: "nativeview-view".into(),
                lib_name: "nativeview_view".into(),
                version: "0.1.0".into(),
                summary: "Declarative UI view macro.".into(),
                docs: "Core Rust UI macro.".into(),
                published: true,
            },
            ApiCrate {
                name: "nativeview-clipboard".into(),
                lib_name: "nativeview_clipboard".into(),
                version: "0.1.0".into(),
                summary: "System clipboard access.".into(),
                docs: "Read and write clipboard text.".into(),
                published: false,
            },
        ],
        vec![
            ApiItem {
                crate_idx: 0,
                language: ApiLanguage::Rust,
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
                language: ApiLanguage::Rust,
                kind: ApiItemKind::Struct,
                name: "DirectClipboardClient".into(),
                module_path: String::new(),
                signature: "pub struct DirectClipboardClient".into(),
                summary: "Rust clipboard client.".into(),
                docs: "Rust clipboard access.".into(),
                source_file: "packages/modules/clipboard/src/spec.rs".into(),
                source_line: 20,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "read_text".into(),
                    signature: "pub fn read_text(&self) -> Option<String>".into(),
                    summary: "Reads clipboard text.".into(),
                    docs: "Reads UTF-8 clipboard text.".into(),
                    examples: Vec::new(),
                }],
            },
            ApiItem {
                crate_idx: 1,
                language: ApiLanguage::Swift,
                kind: ApiItemKind::Class,
                name: "ClipboardClient".into(),
                module_path: String::new(),
                signature: "public final class ClipboardClient: Sendable".into(),
                summary: "Reads and writes the system pasteboard.".into(),
                docs: "Reads and writes the system pasteboard.".into(),
                source_file: "packages/modules/clipboard/src/spec.rs".into(),
                source_line: 20,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "readText".into(),
                    signature: "public func readText() async throws -> String?".into(),
                    summary: "Returns the current pasteboard text, if any.".into(),
                    docs: "Returns the current pasteboard text, if any.".into(),
                    examples: Vec::new(),
                }],
            },
            ApiItem {
                crate_idx: 1,
                language: ApiLanguage::Kotlin,
                kind: ApiItemKind::Class,
                name: "ClipboardClient".into(),
                module_path: String::new(),
                signature: "class ClipboardClient : AutoCloseable".into(),
                summary: "Reads and writes the system clipboard on Android and JVM.".into(),
                docs: "Reads and writes the system clipboard on Android and JVM.".into(),
                source_file: "packages/modules/clipboard/src/spec.rs".into(),
                source_line: 20,
                members: vec![ApiMember {
                    kind: ApiMemberKind::Method,
                    name: "readText".into(),
                    signature: "suspend fun readText(): String?".into(),
                    summary: "Suspends until the clipboard string is available.".into(),
                    docs: "Suspends until the clipboard string is available.".into(),
                    examples: Vec::new(),
                }],
            },
        ],
    )
}

fn sample_site() -> Arc<nativeview_mdx::CompiledSite> {
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Docs\n---\n\nHello.\n");
    Arc::new(compile_site(&src, &CompileOptions::default()))
}

fn sample_config(handle: DocsStateHandle) -> DocsSiteConfig {
    DocsSiteConfig::new("Test Docs")
        .with_docs_prefix("/docs")
        .with_state_handle(handle)
        .with_sections(vec![
            DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
            DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
        ])
}

#[test]
fn api_views_follow_docs_language_and_never_silently_fallback_to_rust() {
    let handle = DocsStateHandle::new();
    let api = Arc::new(multilang_api_index());
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        sample_site(),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/api"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(api);

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());

    // Frame 1 mounts the tree (default Rust): both crates are available.
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit /docs/api in Rust");
    let ssr_rust_index = backend.render_ssr(surface.store());
    assert!(
        ssr_rust_index.html.contains("2 crates · 2 items (Rust)"),
        "expected both crates available in Rust on initial mount"
    );

    // Switch to Swift on `/docs/api`.
    assert!(
        handle.write_with(|s| s.set_language(DocsLanguage::Swift)).is_some(),
        "expected bound state handle"
    );
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit /docs/api in Swift");
    let ssr_index = backend.render_ssr(surface.store());
    assert!(
        ssr_index.html.contains("1 of 2 crates available in Swift"),
        "expected language-specific API index count summary"
    );
    assert!(
        ssr_index.html.contains("Not available in Swift (1)"),
        "expected unavailable crates section for Rust-only crates"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-crate-nativeview-clipboard")
            .is_some(),
        "clipboard should appear on /docs/api in Swift"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-unavailable-crates")
            .is_some(),
        "unavailable crates section should appear for nativeview-view in Swift"
    );

    // Visiting a Rust-only crate in Swift shows an explicit unavailable card (no Rust fallback).
    handle.write_with(|s| s.navigate(DocsRoute::new("/docs/api/nativeview-view")));
    surface
        .commit_to(FrameId(3), &mut backend)
        .expect("commit Rust-only crate in Swift");
    let ssr_unavail_crate = backend.render_ssr(surface.store());
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-crate-unavailable")
            .is_some(),
        "expected explicit unavailable state on /docs/api/nativeview-view in Swift"
    );
    assert!(
        ssr_unavail_crate.html.contains("not available in Swift"),
        "expected clear unavailable message"
    );
    assert!(
        !ssr_unavail_crate.html.contains("macro_rules! view"),
        "must not silently fall back to Rust items"
    );

    // Clicking the Rust language switch pill switches language to Rust and reveals Rust items.
    let rust_pill = surface
        .store()
        .find_by_test_id("docs-api-switch-lang-rust")
        .expect("switch-to-rust pill");
    let mut ev = EventBatchBuf::new();
    ev.push_press(SurfaceId::ROOT, rust_pill, TimestampUs(1000), 5.0, 5.0);
    assert!(surface.dispatch_events(ev.as_validated()));
    surface
        .commit_to(FrameId(4), &mut backend)
        .expect("commit crate after switching to Rust");
    assert_eq!(
        handle.read_with(|s| s.language()).expect("state"),
        DocsLanguage::Rust
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-crate-unavailable")
            .is_none(),
        "nativeview-view should now render normally in Rust"
    );

    // Visiting a Swift class page renders Swift signature + members and switches cleanly to Kotlin.
    handle.write_with(|s| {
        s.set_language(DocsLanguage::Swift);
        s.navigate(DocsRoute::new(
            "/docs/api/nativeview-clipboard/class.ClipboardClient",
        ));
    });
    surface
        .commit_to(FrameId(5), &mut backend)
        .expect("commit Swift ClipboardClient");
    let ssr_swift = backend.render_ssr(surface.store());
    assert!(
        ssr_swift.html.contains("Sendable"),
        "expected Swift signature on Swift item page"
    );
    assert!(
        ssr_swift.html.contains("readText")
            && ssr_swift.html.contains("async")
            && ssr_swift.html.contains("throws")
            && !ssr_swift.html.contains("public func readText() async throws"),
        "expected Swift method signature to be syntax-highlighted into separate token spans"
    );
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-item-docsrs-link")
            .is_none(),
        "non-Rust API item pages must not link to docs.rs"
    );
    assert!(
        ssr_swift.html.contains("public") && ssr_swift.html.contains("final") && ssr_swift.html.contains("class"),
        "expected tokenized Swift keywords in signature"
    );

    // Switch to Kotlin on the same route -> Kotlin signature appears immediately.
    handle.write_with(|s| s.set_language(DocsLanguage::Kotlin));
    surface
        .commit_to(FrameId(6), &mut backend)
        .expect("commit Kotlin ClipboardClient");
    let ssr_kotlin = backend.render_ssr(surface.store());
    assert!(
        ssr_kotlin.html.contains("AutoCloseable"),
        "expected Kotlin signature after switching language to Kotlin"
    );
    assert!(
        ssr_kotlin.html.contains("suspend")
            && ssr_kotlin.html.contains("fun")
            && ssr_kotlin.html.contains("readText")
            && !ssr_kotlin.html.contains("suspend fun readText()"),
        "expected Kotlin method signature to be syntax-highlighted into separate token spans"
    );

    // Switch to Dart (clipboard has no Dart items) -> explicit item unavailable state.
    handle.write_with(|s| s.set_language(DocsLanguage::Dart));
    surface
        .commit_to(FrameId(7), &mut backend)
        .expect("commit Dart unavailable ClipboardClient");
    assert!(
        surface
            .store()
            .find_by_test_id("docs-api-item-unavailable")
            .is_some(),
        "expected explicit unavailable view when item does not exist in Dart"
    );
    let ssr_dart = backend.render_ssr(surface.store());
    assert!(
        !ssr_dart.html.contains("AutoCloseable") && !ssr_dart.html.contains("Sendable"),
        "must not leak Swift or Kotlin signatures into Dart view"
    );

    // Search respects active language: searching "ClipboardClient" in Swift returns Swift hit,
    // while searching in Dart returns no API hits.
    handle.write_with(|s| {
        s.set_language(DocsLanguage::Swift);
        s.set_search_query("ClipboardClient".to_string());
    });
    let swift_hits = handle.read_with(|s| s.search_hits(10)).expect("state");
    assert!(
        swift_hits
            .iter()
            .any(|h| h.route == "/api/nativeview-clipboard/class.ClipboardClient"),
        "expected Swift ClipboardClient hit in search: {swift_hits:?}"
    );
    handle.write_with(|s| {
        s.set_language(DocsLanguage::Dart);
        s.set_search_query("ClipboardClient".to_string());
    });
    let dart_hits = handle.read_with(|s| s.search_hits(10)).expect("state");
    assert!(
        dart_hits.is_empty(),
        "expected no ClipboardClient hits in Dart search: {dart_hits:?}"
    );
    // Unavailable item page has no ToC headings -> "On this page" title is omitted.
    assert!(
        surface.store().find_by_test_id("docs-toc-title").is_none(),
        "empty On this page heading must be hidden when a page has no ToC entries"
    );
}

#[test]
fn lang_only_hides_blocks_and_toc_headings_for_other_languages() {
    let mut src = SiteSource::new();
    src.insert(
        "guide.mdx",
        "---\ntitle: Guide\n---\n\n## Shared Section\n\nAlways shown.\n\n<LangOnly lang=\"rust\">\n\n## Feature Flags\n\nRust-only Cargo features.\n\n</LangOnly>\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let handle = DocsStateHandle::new();
    let config = sample_config(handle.clone());
    let state = DocsAppState::new(
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/guide"),
        DocsViewport::new(1440.0, 960.0),
    );
    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());

    // Frame 1 (Rust): both body and ToC include "Feature Flags".
    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit Rust guide");
    let rust_html = backend.render_ssr(surface.store()).html;
    assert!(rust_html.contains("Shared Section"));
    assert!(rust_html.contains("Feature Flags"));
    assert!(rust_html.contains("Rust-only Cargo features."));
    assert!(surface.store().find_by_test_id("docs-toc-feature-flags").is_some());

    // Frame 2 (Swift): Rust-only section disappears from both body and ToC.
    handle.write_with(|s| s.set_language(DocsLanguage::Swift));
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit Swift guide");
    let swift_html = backend.render_ssr(surface.store()).html;
    assert!(swift_html.contains("Shared Section"));
    assert!(!swift_html.contains("Feature Flags"));
    assert!(!swift_html.contains("Rust-only Cargo features."));
    assert!(surface.store().find_by_test_id("docs-toc-feature-flags").is_none());
    assert!(surface.store().find_by_test_id("docs-toc-shared-section").is_some());
}

#[test]
fn non_rust_code_blocks_and_signatures_link_api_and_stdlib_symbols() {
    let mut src = SiteSource::new();
    src.insert(
        "modules/clipboard/index.mdx",
        "---\ntitle: Clipboard\n---\n\n```swift\nlet c = ClipboardClient()\nlet text = try await c.readText()\n```\n\n```kotlin\nval c = ClipboardClient()\nval text = c.readText()\n```\n",
    );
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));
    let api = Arc::new(multilang_api_index());
    let handle = DocsStateHandle::new();
    let state = DocsAppState::new(
        sample_config(handle.clone()),
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/modules/clipboard"),
        DocsViewport::desktop_default(),
    )
    .with_api_index(api);

    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, state);
    let mut backend = WebBackend::new();
    register_web_html_systems(backend.table_registry_mut());

    surface
        .commit_to(FrameId(1), &mut backend)
        .expect("commit clipboard page");
    let html = backend.render_ssr(surface.store()).html;

    // Both Swift and Kotlin code blocks link `ClipboardClient` and `readText` to their API pages.
    assert!(
        html.contains("data-api-symbol=\"ClipboardClient\""),
        "expected ClipboardClient API link in non-Rust code blocks"
    );
    assert!(
        html.contains("data-api-symbol=\"ClipboardClient.readText\""),
        "expected dot-separated ClipboardClient.readText API link in non-Rust code blocks"
    );
    assert!(
        has_link_href(
            surface.store(),
            "/docs/api/nativeview-clipboard/class.ClipboardClient#method.readText"
        ),
        "expected href to ClipboardClient#method.readText"
    );

    // Non-Rust API signature pages also link stdlib types (`Sendable`, `AutoCloseable`).
    handle.write_with(|s| {
        s.set_language(DocsLanguage::Swift);
        s.navigate(DocsRoute::new(
            "/docs/api/nativeview-clipboard/class.ClipboardClient",
        ));
    });
    surface
        .commit_to(FrameId(2), &mut backend)
        .expect("commit Swift API item");
    assert!(
        has_link_href(
            surface.store(),
            "https://developer.apple.com/documentation/swift/sendable"
        ),
        "expected Swift signature to link Sendable to Apple Swift docs"
    );
}
