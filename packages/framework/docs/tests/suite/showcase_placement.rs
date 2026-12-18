//! Regression tests for `PlatformShowcase` placement on `/docs/api/<crate>` pages, automatic
//! rendering on `/docs/modules/<cap>` overview pages, and wrapped 7-tab switching inside
//! `InteractiveStage`.

use std::sync::Arc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_docs::{
    DemoCaptureEntry, DemoManifest, DemoPlatform, DocsAppState, DocsHostServices, DocsRoute,
    DocsSiteConfig, DocsViewport, PlaygroundMeta, PlaygroundRegistry,
    create_docs_surface_with_state, default_component_registry,
};
use nativeview_mdx::{
    ApiCrate, ApiIndex, ApiItem, ApiItemKind, CompileOptions, SiteSource,
    compile_site_with_validation,
};
use nativeview_store::NodeStore;
use nativeview_tables::tables::{DebugId, FlexWrap, Layout, Overflow, TextContent, Visual};
use nativeview_view::{Node, Text};

use crate::common::DocsHarness;

fn seven_platform_manifest(demo_id: &str) -> DemoManifest {
    let mut manifest = DemoManifest::new();
    for platform in [
        DemoPlatform::MacOs,
        DemoPlatform::Windows,
        DemoPlatform::Linux,
        DemoPlatform::Web,
        DemoPlatform::Skia,
        DemoPlatform::Tui,
    ] {
        manifest.add_capture(
            demo_id,
            DemoCaptureEntry::from_convention(demo_id, platform, "webp", true, true, 2560, 1600),
        );
    }
    manifest
}

/// Returns the 0-based pre-order DFS visit index of the first node matching `pred` under `root`.
fn dfs_index(
    store: &NodeStore,
    root: NodeId,
    pred: impl Fn(&NodeStore, NodeId) -> bool,
) -> Option<usize> {
    fn walk(
        store: &NodeStore,
        id: NodeId,
        pred: &dyn Fn(&NodeStore, NodeId) -> bool,
        cursor: &mut usize,
    ) -> Option<usize> {
        let idx = *cursor;
        *cursor += 1;
        if pred(store, id) {
            return Some(idx);
        }
        for &child in store.children(id) {
            if let Some(found) = walk(store, child, pred, cursor) {
                return Some(found);
            }
        }
        None
    }
    let mut cursor = 0;
    walk(store, root, &pred, &mut cursor)
}

fn count_test_id_prefix(store: &NodeStore, prefix: &str) -> usize {
    fn walk(store: &NodeStore, id: NodeId, prefix: &str, count: &mut usize) {
        if store
            .try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id().starts_with(prefix) && d.test_id().ends_with("-tabs"))
        {
            *count += 1;
        }
        for &child in store.children(id) {
            walk(store, child, prefix, count);
        }
    }
    let mut count = 0;
    walk(store, NodeId::ROOT, prefix, &mut count);
    count
}

fn mount_docs_route(
    src: &SiteSource,
    route: &str,
    manifest: DemoManifest,
    playgrounds: PlaygroundRegistry,
    api_index: Option<ApiIndex>,
) -> DocsHarness {
    let registry = default_component_registry();
    let (site, diagnostics) =
        compile_site_with_validation(src, &CompileOptions::default(), &registry);
    assert!(diagnostics.is_empty(), "MDX diagnostics: {diagnostics:#?}");

    let cfg = DocsSiteConfig::new("NV")
        .with_docs_prefix("/docs")
        .with_demo_manifest(manifest);
    let mut app_state = DocsAppState::new(
        cfg,
        Arc::new(site),
        Arc::new(playgrounds),
        DocsHostServices::new(),
        DocsRoute::new(route),
        DocsViewport::desktop_default(),
    );
    if let Some(index) = api_index {
        app_state = app_state.with_api_index(Arc::new(index));
    }
    let mut surface = create_docs_surface_with_state(SurfaceId::ROOT, app_state);
    let mut backend = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let mut h = DocsHarness::mount_view(|| Node::new());
    h.surface = surface;
    h.backend = backend;
    h
}

#[test]
fn interactive_stage_wraps_all_seven_platform_tabs_without_horizontal_clipping() {
    let mut src = SiteSource::new();
    src.insert(
        "modules/camera/index.mdx",
        "---\ntitle: Camera\nstage: module-camera\n---\n\n# Camera\n\nLive camera docs.",
    );
    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("module-camera", "Live Camera", "").with_demo_id("camera"),
        || Text("Live preview").test_id("camera-live-body"),
    );

    let h = mount_docs_route(
        &src,
        "/docs/modules/camera",
        seven_platform_manifest("camera"),
        playgrounds,
        None,
    );

    let tablist = h.find("docs-stage-module-camera-platforms-tabs");
    let layout = h.surface.store().try_row::<Layout>(tablist).expect("tablist layout");
    assert_eq!(layout.flex_wrap(), FlexWrap::Wrap);
    let vis = h.surface.store().try_row::<Visual>(tablist).expect("tablist visual");
    assert_ne!(vis.overflow_x(), Overflow::Auto);

    for slug in ["live", "macos", "windows", "linux", "skia", "tui"] {
        assert!(
            h.maybe_find(&format!("docs-stage-module-camera-platforms-tab-{slug}")).is_some(),
            "expected tab `{slug}` inside InteractiveStage switcher"
        );
    }
    assert!(
        h.maybe_find("docs-stage-module-camera-platforms-tab-web").is_none(),
        "redundant `web` screenshot tab must be omitted inside InteractiveStage"
    );
}

#[test]
fn api_crate_view_places_platform_showcase_below_crate_docs_and_above_item_filter() {
    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Home\n---\n\n# Home\n");

    let api_index = ApiIndex::new(
        vec![ApiCrate {
            name: "nativeview-camera".into(),
            lib_name: "nativeview_camera".into(),
            version: "0.1.0".into(),
            summary: "Cross-platform camera capture.".into(),
            docs: "Camera crate overview intro paragraph.".into(),
            published: false,
        }],
        vec![ApiItem {
            crate_idx: 0,
            language: nativeview_mdx::ApiLanguage::Rust,
            kind: ApiItemKind::Struct,
            name: "DirectCameraClient".into(),
            module_path: String::new(),
            signature: "pub struct DirectCameraClient".into(),
            summary: "Direct-FFI camera host client.".into(),
            docs: "Controls camera sessions.".into(),
            source_file: "packages/modules/camera/src/spec.rs".into(),
            source_line: 1,
            members: vec![],
        }],
    );

    let h = mount_docs_route(
        &src,
        "/docs/api/nativeview-camera",
        seven_platform_manifest("camera"),
        PlaygroundRegistry::new(),
        Some(api_index),
    );
    let page_root = h.find("docs-api-crate-page-nativeview-camera");
    let store = h.surface.store();

    let docs_pos = dfs_index(store, page_root, |s, id| {
        s.try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains("Camera crate overview intro paragraph."))
    })
    .expect("crate rustdoc intro paragraph");
    let showcase_pos = dfs_index(store, page_root, |s, id| {
        s.try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == "docs-platform-showcase-camera")
    })
    .expect("PlatformShowcase on /docs/api/nativeview-camera");
    let filter_pos = dfs_index(store, page_root, |s, id| {
        s.try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == "docs-api-crate-filter")
    })
    .expect("item filter on /docs/api/nativeview-camera");

    assert!(
        docs_pos < showcase_pos && showcase_pos < filter_pos,
        "expected crate docs ({docs_pos}) < PlatformShowcase ({showcase_pos}) < filter ({filter_pos})"
    );
}

#[test]
fn module_overview_auto_renders_platform_showcase_below_intro_without_duplicating() {
    let mut src = SiteSource::new();
    src.insert(
        "modules/haptics/index.mdx",
        "---\ntitle: Haptics\n---\n\n# Haptics\n\nHaptics intro summary.\n\n## Quickstart\n\nQuickstart body.",
    );
    src.insert(
        "modules/haptics/advanced.mdx",
        "---\ntitle: Advanced Haptics\n---\n\n# Advanced Haptics\n\nSub-page content.",
    );
    src.insert(
        "modules/camera/index.mdx",
        "---\ntitle: Camera\nstage: module-camera\n---\n\n# Camera\n\nCamera intro.\n\n## Quickstart\n\nBody.",
    );
    src.insert(
        "modules/video/index.mdx",
        "---\ntitle: Video\n---\n\n# Video\n\nVideo intro.\n\n<PlatformShowcase demo=\"video\" title=\"Custom Video\" />\n\n## Quickstart\n\nBody.",
    );

    let mut manifest = seven_platform_manifest("haptics");
    for cap in ["camera", "video"] {
        manifest.add_capture(
            cap,
            DemoCaptureEntry::from_convention(cap, DemoPlatform::MacOs, "webp", true, true, 1440, 900),
        );
    }

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("module-camera", "Live Camera", "").with_demo_id("camera"),
        || Text("Live camera").test_id("camera-stage-live"),
    );

    // 1. Overview page without `stage:` auto-renders `PlatformShowcase` after intro and before `## Quickstart`.
    let h_haptics = mount_docs_route(
        &src,
        "/docs/modules/haptics",
        manifest.clone(),
        PlaygroundRegistry::new(),
        None,
    );
    let article = h_haptics.find("docs-article");
    let store = h_haptics.surface.store();
    let intro_pos = dfs_index(store, article, |s, id| {
        s.try_row::<TextContent>(id)
            .is_some_and(|t| t.text().contains("Haptics intro summary."))
    })
    .expect("intro paragraph");
    let showcase_pos = dfs_index(store, article, |s, id| {
        s.try_row::<DebugId>(id)
            .is_some_and(|d| d.test_id() == "docs-platform-showcase-haptics")
    })
    .expect("auto PlatformShowcase on /docs/modules/haptics");
    let quickstart_pos = dfs_index(store, article, |s, id| {
        s.try_row::<TextContent>(id).is_some_and(|t| t.text() == "Quickstart")
    })
    .expect("Quickstart heading");
    assert!(
        intro_pos < showcase_pos && showcase_pos < quickstart_pos,
        "expected intro ({intro_pos}) < showcase ({showcase_pos}) < Quickstart ({quickstart_pos})"
    );

    // 2. Module sub-page does NOT auto-render `PlatformShowcase`.
    let h_sub = mount_docs_route(
        &src,
        "/docs/modules/haptics/advanced",
        manifest.clone(),
        PlaygroundRegistry::new(),
        None,
    );
    assert!(h_sub.maybe_find("docs-platform-showcase-haptics").is_none());

    // 3. Module overview WITH `stage:` does NOT auto-render a duplicate body `PlatformShowcase`.
    let h_cam = mount_docs_route(&src, "/docs/modules/camera", manifest.clone(), playgrounds, None);
    assert!(h_cam.maybe_find("docs-platform-showcase-camera").is_none());
    assert!(h_cam.maybe_find("docs-stage-module-camera-platforms-tabs").is_some());

    // 4. Module overview with an explicit `<PlatformShowcase />` in MDX does NOT duplicate it.
    let h_vid = mount_docs_route(
        &src,
        "/docs/modules/video",
        manifest,
        PlaygroundRegistry::new(),
        None,
    );
    assert_eq!(
        count_test_id_prefix(h_vid.surface.store(), "docs-platform-showcase-video"),
        1,
        "explicit <PlatformShowcase /> must not be duplicated by auto-rendering"
    );
}
