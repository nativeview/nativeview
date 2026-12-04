//! End-to-end headless tests verifying external links in `nativeview-docs` (footer, navbar, sidebar,
//! inline markdown link, and inline autolink) subscribe `InteractionEvent::Press` and open URLs
//! through `DocsHostServices`'s registered `nativeview_linking::LinkingBackend`.

use std::sync::Arc;

use nativeview_abi::{EventBatchBuf, FrameId, InteractionEvent, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_dioxus::dioxus_elements::backend::{StoreBackend, Viewport};
use nativeview_docs::{
    create_docs_surface_with_viewport, default_component_registry, DocsHostServices,
    DocsSiteConfig, DocsViewport, PlaygroundRegistry,
};
use nativeview_host_services::ServiceSlots;
use nativeview_linking::{Link as LinkTable, LinkingBackend, MemoryLinking};
use nativeview_mdx::{compile_site_with_validation, CompileOptions, SiteSource};
use nativeview_store::NodeStore;
use nativeview_tables::tables::Interaction;

fn find_link_by_href(store: &NodeStore, href: &str) -> Option<NodeId> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if store.try_row::<LinkTable>(id).is_some_and(|l| l.href() == href) {
            return Some(id);
        }
        stack.extend_from_slice(store.children(id));
    }
    None
}

#[test]
fn docs_external_links_subscribe_press_and_open_via_linking_backend() {
    let mut src = SiteSource::new();
    src.insert(
        "_meta.toml",
        r#"
index = "Home"
rust_site = { title = "Rust Lang", href = "https://www.rust-lang.org" }
"#,
    );
    src.insert(
        "index.mdx",
        r#"---
title: "Home"
---

# Home

Visit [Example Docs](https://example.com/inline) or <https://example.com/auto>.
"#,
    );
    let registry = default_component_registry();
    let (site, diagnostics) = compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diagnostics.is_empty(), "unexpected diagnostics: {diagnostics:#?}");

    let linking = Arc::new(MemoryLinking::new());
    let slots = ServiceSlots::builder()
        .set::<dyn LinkingBackend>(Arc::clone(&linking) as _)
        .build();
    let config = DocsSiteConfig::new("Test Docs")
        .with_github_repo("https://github.com/example/repo")
        .with_edit_base_url("https://github.com/example/repo/edit/main/docs");

    let mut surface = create_docs_surface_with_viewport(
        SurfaceId::ROOT,
        "/",
        DocsViewport::desktop_default(),
        config,
        Arc::new(site),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::from_slots(slots),
    );
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 1440.0,
            height: 900.0,
            scale_factor: 1.0,
        },
    );
    surface.commit_to(FrameId::ZERO.next(), &mut backend).expect("initial commit");

    let expected_urls = [
        "https://github.com/example/repo",
        "https://github.com/example/repo/edit/main/docs/index.mdx",
        "https://www.rust-lang.org",
        "https://example.com/inline",
        "https://example.com/auto",
    ];

    let mut ts = 16_000u64;
    for url in expected_urls {
        let id = find_link_by_href(surface.store(), url)
            .unwrap_or_else(|| unreachable!("expected node with Link::href == {url:?}"));
        let inter = surface
            .store()
            .try_row::<Interaction>(id)
            .expect("external docs link must have Interaction row");
        assert!(
            inter.listeners().contains(InteractionEvent::Press),
            "external docs link {url} must subscribe InteractionEvent::Press"
        );
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, id, TimestampUs(ts), 4.0, 4.0);
        ts += 16_000;
        assert!(surface.dispatch_events(batch.as_validated()), "press on {url} must be handled");
    }

    assert_eq!(
        linking.opened_urls(),
        expected_urls.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()
    );
}
