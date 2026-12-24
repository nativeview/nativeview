use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_docs::{
    DocsHostServices, DocsRoute, DocsSiteConfig, DocsStateHandle, PlaygroundMeta,
    PlaygroundRegistry, create_docs_surface_at_route,
};
use nativeview_mdx::{
    Block, CompiledPage, CompiledSite, Frontmatter, Inline, NavManifest, NavNode, NavPageMeta,
    NavTree, PageCodec, SearchIndex, page_asset_slug,
};
use nativeview_view::{LazyView, Node, Text, define_split_view};

define_split_view!(
    pub sample_split_playground,
    "sample_pg",
    || Node::new()
        .test_id("sample-split-pg-ready")
        .child(Text("Split Ready")),
);

fn page_with_heading(route: &str, title: &str, body: &str) -> CompiledPage {
    CompiledPage {
        route: route.to_owned(),
        source_path: format!("{}.mdx", page_asset_slug(route)),
        frontmatter: Frontmatter {
            title: Some(title.to_owned()),
            ..Frontmatter::default()
        },
        title: title.to_owned(),
        description: String::new(),
        toc: Vec::new(),
        blocks: vec![Block::Paragraph {
            content: vec![Inline::Text(body.to_owned())],
            line: 1,
        }],
        live_blocks: Vec::new(),
        plain_text: body.to_owned(),
        code_refs: None,
    }
}

#[test]
fn playground_registry_register_split_mounts_and_records_chunk() {
    let mut reg = PlaygroundRegistry::new();
    reg.register_split(
        PlaygroundMeta::new("sample", "Sample Split", "fn demo() {}"),
        || LazyView::from_split(sample_split_playground()),
    );
    assert!(reg.contains("sample"));
    let entry = reg.get("sample").expect("registered split playground");
    assert_eq!(entry.meta.title, "Sample Split");

    let mut surface = nativeview_view::ReactiveSurface::new(SurfaceId::ROOT, {
        let render = Arc::clone(&entry.render);
        move || (render)()
    });
    let _ = surface.reconcile(FrameId(1));
    assert!(
        surface.mounted_split_chunks().contains("sample_pg"),
        "expected split playground chunk_id to be recorded on surface"
    );
}

#[test]
fn docs_surface_reacts_when_remote_nv_page_is_installed_via_handle() {
    let intro = page_with_heading("/intro", "Intro", "Initial preloaded body.");
    let guide = page_with_heading("/guide", "Guide", "Remote decoded body.");

    let manifest = NavManifest {
        nav: NavTree {
            items: vec![
                NavNode::Page {
                    title: "Intro".into(),
                    route: "/intro".into(),
                    badge: None,
                    icon: None,
                },
                NavNode::Page {
                    title: "Guide".into(),
                    route: "/guide".into(),
                    badge: None,
                    icon: None,
                },
            ],
        },
        prev_next: BTreeMap::new(),
        pages: vec![
            NavPageMeta {
                route: intro.route.clone(),
                source_path: intro.source_path.clone(),
                title: intro.title.clone(),
                description: String::new(),
                frontmatter: intro.frontmatter.clone(),
                asset_path: "pages/intro.11111111.nv-page".into(),
            },
            NavPageMeta {
                route: guide.route.clone(),
                source_path: guide.source_path.clone(),
                title: guide.title.clone(),
                description: String::new(),
                frontmatter: guide.frontmatter.clone(),
                asset_path: "pages/guide.22222222.nv-page".into(),
            },
        ],
    };

    let site = Arc::new(CompiledSite::with_remote_pages(
        manifest,
        vec![intro],
        SearchIndex::default(),
    ));
    let handle = DocsStateHandle::new();
    let config = DocsSiteConfig::new("Test Docs")
        .with_docs_prefix("/docs")
        .with_state_handle(handle.clone());
    let mut surface = create_docs_surface_at_route(
        SurfaceId::ROOT,
        "/docs/guide",
        config,
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
    );
    let _ = surface.reconcile(FrameId(1));

    assert_eq!(
        handle.remote_page_asset_path("/docs/guide").as_deref(),
        Some("pages/guide.22222222.nv-page")
    );
    assert_eq!(
        handle.read_with(|s| s.is_current_page_loaded()),
        Some(false)
    );

    let encoded = PageCodec::encode(&guide).expect("encode guide");
    let installed = handle
        .install_remote_page_bytes(&encoded)
        .expect("bound")
        .expect("decode");
    assert!(installed);
    let _ = surface.reconcile(FrameId(2));

    assert_eq!(
        handle.read_with(|s| s.is_current_page_loaded()),
        Some(true)
    );
    assert_eq!(
        handle.read_with(|s| s.current_page().map(|p| p.plain_text.clone())),
        Some(Some("Remote decoded body.".to_owned()))
    );
    assert!(handle.navigate(DocsRoute::new("/docs/intro")));
    let _ = surface.reconcile(FrameId(3));
    assert_eq!(
        handle.read_with(|s| s.is_current_page_loaded()),
        Some(true)
    );
}
