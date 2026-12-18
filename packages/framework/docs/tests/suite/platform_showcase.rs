//! Integration tests for [`DemoManifest`], [`PlatformShowcase`], [`InteractiveStage`] platform
//! switching, and `<PlatformShowcase demo="..." />` MDX rendering.

use std::sync::Arc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_web::WebBackend;
use nativeview_backend_web::ssr_variants::SsrBaseStyleSnapshot;
use nativeview_docs::primitives::stage::{StageActionSpec, StageActionStrip};
use nativeview_docs::state::{StageStatus, try_use_stage_context};
use nativeview_docs::{
    DemoCaptureEntry, DemoManifest, DemoPlatform, DocsHostServices, DocsSiteConfig, DocsViewport,
    PlatformShowcase, PlaygroundMeta, PlaygroundRegistry, create_docs_surface_with_viewport,
    default_component_registry,
};
use nativeview_image::{Image as ImageTable, ImageSrcView, read_image_src};
use nativeview_image_web::ImageWebSystem;
use nativeview_mdx::{CompileOptions, SiteSource, compile_site_with_validation};
use nativeview_reactive::LocalSignal;
use nativeview_system_env::{ColorScheme, ContrastLevel};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, DebugId, Display, FlexWrap, Layout, Overflow, Visual,
};
use nativeview_ui::{AppBrand, Polarity, Theme, ThemeProvider};
use nativeview_view::{AnyView, Node, Text};

use crate::common::DocsHarness;

fn image_url(h: &DocsHarness, id: NodeId) -> Option<String> {
    let store = h.surface.store();
    let row = store.try_row::<ImageTable>(id)?;
    match read_image_src(store, row.src()) {
        Some(ImageSrcView::Url(u)) => Some(u.to_owned()),
        _ => None,
    }
}

fn node_display(h: &DocsHarness, id: NodeId) -> Option<Display> {
    h.surface.store().try_row::<Layout>(id).map(|l| l.display())
}

fn count_image_nodes(h: &DocsHarness) -> usize {
    fn walk(store: &nativeview_store::NodeStore, id: NodeId, count: &mut usize) {
        if store.try_row::<ImageTable>(id).is_some() {
            *count += 1;
        }
        for &cid in store.children(id) {
            walk(store, cid, count);
        }
    }
    let mut count = 0;
    walk(h.surface.store(), NodeId::ROOT, &mut count);
    count
}

fn aria_controls(h: &DocsHarness, id: NodeId) -> Option<String> {
    let store = h.surface.store();
    let rel = store.try_row::<Accessibility>(id)?.relations();
    let v = store.resource::<AriaRelations>(rel)?;
    (!v.controls().is_empty()).then(|| v.controls().to_owned())
}

fn aria_labelled_by(h: &DocsHarness, id: NodeId) -> Option<String> {
    let store = h.surface.store();
    let rel = store.try_row::<Accessibility>(id)?.relations();
    let v = store.resource::<AriaRelations>(rel)?;
    (!v.labelled_by().is_empty()).then(|| v.labelled_by().to_owned())
}

fn collect_test_ids_with_prefix(h: &DocsHarness, prefix: &str) -> Vec<String> {
    fn walk(store: &nativeview_store::NodeStore, id: NodeId, prefix: &str, out: &mut Vec<String>) {
        if let Some(tid) = store.try_row::<DebugId>(id).map(|r| r.test_id())
            && tid.starts_with(prefix)
        {
            out.push(tid.to_owned());
        }
        for &cid in store.children(id) {
            walk(store, cid, prefix, out);
        }
    }
    let mut out = Vec::new();
    walk(h.surface.store(), NodeId::ROOT, prefix, &mut out);
    out
}

fn sample_manifest() -> DemoManifest {
    let mut manifest = DemoManifest::new();
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention(
            "camera",
            DemoPlatform::MacOs,
            "webp",
            true,
            true,
            1440,
            900,
        ),
    );
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention(
            "camera",
            DemoPlatform::Ios,
            "webp",
            true,
            false,
            390,
            844,
        ),
    );
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention(
            "camera",
            DemoPlatform::Web,
            "webp",
            true,
            true,
            1280,
            800,
        ),
    );
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention(
            "camera",
            DemoPlatform::Skia,
            "png",
            true,
            true,
            1280,
            800,
        ),
    );
    manifest
}

#[test]
fn manifest_parsing_and_asset_paths_with_and_without_base_path() {
    let raw = r#"{
        "studio": [
            {"platform": "windows", "dark": "/assets/docs/demos/studio/windows-dark.webp", "light": "/assets/docs/demos/studio/windows-light.webp", "width": 1280, "height": 720},
            {"platform": "macos", "ext": "webp", "has_dark": true, "has_light": false, "width": 1440, "height": 900}
        ]
    }"#;
    let manifest = DemoManifest::from_json(raw).expect("parse manifest");
    let entries = manifest.entries_for("studio");
    assert_eq!(entries.len(), 2);
    // Canonical platform order puts macOS before Windows.
    assert_eq!(entries[0].platform, DemoPlatform::MacOs);
    assert_eq!(entries[1].platform, DemoPlatform::Windows);

    let root_cfg = DocsSiteConfig::new("NV");
    let prefixed_cfg = DocsSiteConfig::new("NV").with_base_path("/nativeview");

    // Dark-only macOS falls back to dark in light mode.
    assert_eq!(
        entries[0].resolve_href(&root_cfg, true).as_deref(),
        Some("/assets/docs/demos/studio/macos-dark.webp")
    );
    assert_eq!(
        entries[0].resolve_href(&root_cfg, false).as_deref(),
        Some("/assets/docs/demos/studio/macos-dark.webp")
    );
    assert_eq!(
        entries[0].resolve_href(&prefixed_cfg, true).as_deref(),
        Some("/nativeview/assets/docs/demos/studio/macos-dark.webp")
    );

    // Windows switches dark <-> light cleanly.
    assert_eq!(
        entries[1].resolve_href(&root_cfg, true).as_deref(),
        Some("/assets/docs/demos/studio/windows-dark.webp")
    );
    assert_eq!(
        entries[1].resolve_href(&root_cfg, false).as_deref(),
        Some("/assets/docs/demos/studio/windows-light.webp")
    );
    assert_eq!(
        entries[1].resolve_href(&prefixed_cfg, false).as_deref(),
        Some("/nativeview/assets/docs/demos/studio/windows-light.webp")
    );
    assert_eq!(
        root_cfg.resolve_asset_href("https://cdn.nativeview.org/x.webp"),
        "https://cdn.nativeview.org/x.webp"
    );
    // Path-segment boundary and `asset://` passthrough.
    assert_eq!(
        prefixed_cfg.resolve_asset_href("/nativeview-assets/a.png"),
        "/nativeview/nativeview-assets/a.png"
    );
    assert_eq!(
        prefixed_cfg.resolve_asset_href("asset://icons/logo.png"),
        "asset://icons/logo.png"
    );
}

#[test]
fn platform_showcase_with_live_slot_and_captures_switches_preserves_state_and_wires_wai_aria() {
    let manifest = Arc::new(sample_manifest());
    let cfg = DocsSiteConfig::new("NV")
        .with_base_path("/nv")
        .with_shared_demo_manifest(Arc::clone(&manifest));

    let mut h = DocsHarness::mount_view(move || {
        let count = LocalSignal::new(0u32);
        let live = AnyView::new(
            Node::new()
                .test_id("live-widget")
                .on_press(move |_| count.set(count.get() + 1))
                .child(Text(move || format!("clicks={}", count.get())).test_id("live-clicks")),
        );
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("camera".to_owned())
                    .live_slot(Some(live))
                    .title(Some("Camera".to_owned()))
                    .config(Some(cfg)),
            )
    });

    // Starts on Live tab: live widget visible, complete WAI-ARIA tab/tabpanel linkage, zero <img>.
    let tablist = h.find("docs-platform-showcase-camera-tabs");
    assert_eq!(h.raw_str(tablist, "accessibilityRole").as_deref(), Some("tablist"));

    let live_tab = h.find("docs-platform-showcase-camera-tab-live");
    assert_eq!(h.aria_selected(live_tab), Some(true));
    assert!(
        h.maybe_find("docs-platform-showcase-camera-tab-web").is_none(),
        "Web screenshot tab must be omitted when Live slot is present"
    );
    assert_eq!(
        aria_controls(&h, live_tab).as_deref(),
        Some("docs-platform-showcase-camera-live")
    );
    let mac_tab = h.find("docs-platform-showcase-camera-tab-macos");
    assert_eq!(
        aria_controls(&h, mac_tab).as_deref(),
        Some("docs-platform-showcase-camera-panel")
    );

    let live_wrap = h.find("docs-platform-showcase-camera-live");
    assert_eq!(
        h.surface.store().try_row::<DebugId>(live_wrap).map(|d| d.id()),
        Some("docs-platform-showcase-camera-live")
    );
    let live_a11y = h.surface.store().try_row::<Accessibility>(live_wrap).expect("live a11y");
    assert_eq!(live_a11y.role(), Some(AriaRole::TabPanel));
    assert_eq!(
        aria_labelled_by(&h, live_wrap).as_deref(),
        Some("docs-platform-showcase-camera-tab-live")
    );
    assert_eq!(count_image_nodes(&h), 0);

    // Mutate live state before switching away.
    h.press("live-widget");
    assert_eq!(h.text_of("live-clicks"), "clicks=1");

    // Switch to macOS tab: live slot hidden (`Display::None`), dual dark/light <img> mounts with
    // dark visible and light hidden (`Display::None`).
    h.press("docs-platform-showcase-camera-tab-macos");
    let mac_tab = h.find("docs-platform-showcase-camera-tab-macos");
    assert_eq!(h.aria_selected(mac_tab), Some(true));
    assert_eq!(h.aria_selected(live_tab), Some(false));
    assert_eq!(node_display(&h, live_wrap), Some(Display::None));

    let panel = h.find("docs-platform-showcase-camera-panel");
    assert_eq!(
        h.surface.store().try_row::<DebugId>(panel).map(|d| d.id()),
        Some("docs-platform-showcase-camera-panel")
    );
    let panel_a11y = h.surface.store().try_row::<Accessibility>(panel).expect("panel a11y");
    assert_eq!(panel_a11y.role(), Some(AriaRole::TabPanel));
    assert_eq!(
        aria_labelled_by(&h, panel).as_deref(),
        Some("docs-platform-showcase-camera-tab-macos")
    );

    let img_dark = h.find("docs-platform-showcase-camera-img-dark");
    let img_light = h.find("docs-platform-showcase-camera-img-light");
    assert_eq!(
        image_url(&h, img_dark).as_deref(),
        Some("/nv/assets/docs/demos/camera/macos-dark.webp")
    );
    assert_eq!(
        image_url(&h, img_light).as_deref(),
        Some("/nv/assets/docs/demos/camera/macos-light.webp")
    );
    assert_eq!(node_display(&h, img_dark), Some(Display::Block));
    assert_eq!(node_display(&h, img_light), Some(Display::None));
    assert!(h.text_of("docs-platform-showcase-camera-caption").contains("AppKit"));

    // Keyboard ArrowRight moves from macOS -> iOS (dark-only single image).
    h.keydown("docs-platform-showcase-camera-tab-macos", "ArrowRight", false, false, false, false);
    let img_ios = h.find("docs-platform-showcase-camera-img");
    assert_eq!(
        image_url(&h, img_ios).as_deref(),
        Some("/nv/assets/docs/demos/camera/ios-dark.webp")
    );
    assert!(h.text_of("docs-platform-showcase-camera-caption").contains("UIKit"));

    // Return to Live tab: live state ("clicks=1") survived intact and screenshot unmounts.
    h.press("docs-platform-showcase-camera-tab-live");
    assert_eq!(count_image_nodes(&h), 0);
    assert_eq!(h.text_of("live-clicks"), "clicks=1");
}

#[test]
fn platform_showcase_web_only_manifest_omits_tabs_with_live_slot_but_shows_web_without_live() {
    let mut manifest = DemoManifest::new();
    manifest.add_capture(
        "web-only",
        DemoCaptureEntry::from_convention(
            "web-only",
            DemoPlatform::Web,
            "webp",
            true,
            true,
            1280,
            800,
        ),
    );
    let manifest = Arc::new(manifest);

    // With live_slot: filtering out Web leaves zero platform tabs, so render live_slot directly.
    let cfg_live = DocsSiteConfig::new("NV").with_shared_demo_manifest(Arc::clone(&manifest));
    let h_live = DocsHarness::mount_view(move || {
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("web-only".to_owned())
                    .live_slot(Some(AnyView::new(Text("Live Only").test_id("web-only-live"))))
                    .config(Some(cfg_live)),
            )
    });
    assert_eq!(h_live.text_of("web-only-live"), "Live Only");
    assert!(h_live.maybe_find("docs-platform-showcase-web-only-tabs").is_none());

    // Without live_slot: Web capture tab remains visible.
    let cfg_static = DocsSiteConfig::new("NV").with_shared_demo_manifest(manifest);
    let h_static = DocsHarness::mount_view(move || {
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("web-only".to_owned())
                    .config(Some(cfg_static)),
            )
    });
    assert!(h_static.maybe_find("docs-platform-showcase-web-only-tab-web").is_some());
}

#[test]
fn platform_showcase_with_empty_manifest_and_frameless_omits_card_chrome() {
    // 1. With live_slot + empty manifest -> renders live_slot directly, zero tablist chrome.
    let mut h_live = DocsHarness::mount_view(|| {
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("camera".to_owned())
                    .live_slot(Some(AnyView::new(Text("Only Live").test_id("only-live-slot"))))
                    .config(Some(DocsSiteConfig::new("NV"))),
            )
    });
    assert_eq!(h_live.text_of("only-live-slot"), "Only Live");
    assert!(h_live.maybe_find("docs-platform-showcase-camera").is_none());
    assert!(h_live.maybe_find("docs-platform-showcase-camera-tabs").is_none());
    assert_eq!(count_image_nodes(&h_live), 0);
    h_live.render();

    // 2. Without live_slot + empty manifest -> renders nothing, zero <img> nodes.
    let h_empty = DocsHarness::mount_view(|| {
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("missing-demo".to_owned())
                    .config(Some(DocsSiteConfig::new("NV"))),
            )
    });
    assert!(h_empty.maybe_find("docs-platform-showcase-missing-demo").is_none());
    assert_eq!(count_image_nodes(&h_empty), 0);

    // 3. `frameless(true)` omits outer border, radius, and elevated background.
    let cfg = DocsSiteConfig::new("NV").with_demo_manifest(sample_manifest());
    let h_frameless = DocsHarness::mount_view(move || {
        ThemeProvider::new()
            .theme(Theme::preset(Polarity::Dark, AppBrand::Docs))
            .children(
                PlatformShowcase::new("camera".to_owned())
                    .config(Some(cfg))
                    .frameless(true),
            )
    });
    let root = h_frameless.find("docs-platform-showcase-camera");
    let vis = h_frameless.surface.store().try_row::<Visual>(root);
    assert!(
        vis.is_none_or(|v| v.border_width() == 0.0 && v.border_radius() == 0.0 && v.background().a() == 0),
        "frameless(true) must omit outer border, radius, and elevated bg"
    );
}

#[test]
fn platform_showcase_in_mdx_disambiguates_duplicates_and_avoids_light_os_dark_flash() {
    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        r#"---
title: "Camera Showcase"
---

# Camera Showcase

<PlatformShowcase demo="camera" title="Camera across hosts" />

<PlatformShowcase demo="camera" title="Second camera showcase" />
"#,
    );
    let registry = default_component_registry();
    let (site, diagnostics) =
        compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diagnostics.is_empty(), "MDX validation failed: {diagnostics:#?}");
    let site = Arc::new(site);

    let mount_with_scheme = |scheme: ColorScheme| {
        let cfg = DocsSiteConfig::new("NV Docs").with_demo_manifest(sample_manifest());
        let clipboard = Arc::new(nativeview_clipboard::MemoryClipboard::new());
        let sys_env = Arc::new(nativeview_system_env::MemorySystemEnv::with_initial(
            nativeview_system_env::ThemeSnapshot {
                color_scheme: Some(scheme),
                ..nativeview_system_env::ThemeSnapshot::default()
            },
            nativeview_system_env::LocaleSnapshot::default(),
        ));
        let slots = nativeview_host_services::ServiceSlots::builder()
            .set_value(nativeview_clipboard::ClipboardService::new(Arc::clone(&clipboard)))
            .set_value(nativeview_system_env::SystemEnvService::new(Arc::clone(&sys_env)))
            .build();
        let services = DocsHostServices::from_slots(slots);
        let surface = create_docs_surface_with_viewport(
            SurfaceId::ROOT,
            "/",
            DocsViewport::desktop_default(),
            cfg,
            Arc::clone(&site),
            Arc::new(PlaygroundRegistry::new()),
            services.clone(),
        );
        let mut h = DocsHarness::mount_view(|| Node::new());
        h.surface = surface;
        h.services = services;
        h.clipboard = clipboard;
        h.sys_env = sys_env;
        h.render();
        h
    };

    let mut h_dark = mount_with_scheme(ColorScheme::Dark);
    let h_light = mount_with_scheme(ColorScheme::Light);

    // Duplicate `<PlatformShowcase demo="camera" />` blocks get distinct scope-keyed prefixes.
    let tablists = collect_test_ids_with_prefix(&h_dark, "docs-platform-showcase-camera-");
    let tabs_nodes: Vec<&String> = tablists.iter().filter(|id| id.ends_with("-tabs")).collect();
    assert_eq!(tabs_nodes.len(), 2, "expected 2 disambiguated tablists: {tabs_nodes:?}");
    assert_ne!(tabs_nodes[0], tabs_nodes[1], "duplicate showcases must not collide on id");
    let first_prefix = tabs_nodes[0].trim_end_matches("-tabs").to_owned();
    let second_prefix = tabs_nodes[1].trim_end_matches("-tabs").to_owned();

    // SSR appearance diff between Dark and Light MUST succeed with zero structural mismatch
    // and emit `display:none`/`display:block` overrides so Light OS never flashes dark.
    let mut web = WebBackend::new();
    web.register_table_system(ImageWebSystem::new());
    let base_snap = SsrBaseStyleSnapshot::new(
        h_dark.surface.store(),
        web.table_registry(),
        web.css_class_naming(),
    );
    let overrides = base_snap
        .overrides_for(h_light.surface.store())
        .expect("Dark vs Light SSR trees must match structurally for hydration");
    assert!(
        overrides.iter().any(|r| r.declarations.contains("display:none;")),
        "expected Light override to hide dark screenshot: {overrides:?}"
    );
    assert!(
        overrides.iter().any(|r| r.declarations.contains("display:block;")),
        "expected Light override to reveal light screenshot: {overrides:?}"
    );

    // Dark mode initially: dark image visible, light image hidden (`Display::None`).
    let first_dark = h_dark.find(&format!("{first_prefix}-img-dark"));
    let first_light = h_dark.find(&format!("{first_prefix}-img-light"));
    assert_eq!(node_display(&h_dark, first_dark), Some(Display::Block));
    assert_eq!(node_display(&h_dark, first_light), Some(Display::None));
    assert_eq!(h_dark.text_of(&format!("{first_prefix}-theme-label")), "Dark");

    // Verify SSR emits `loading="lazy"` BEFORE `src`, intrinsic `width`/`height` attributes, AND
    // CSS `width:100%;` + `aspect-ratio:1.6;` + `height:auto;` on the `<img>`'s own class so the
    // browser never stretches the box to the raw pixel `height="..."` attribute.
    let ssr = web.render_ssr(h_dark.surface.store());
    assert!(
        ssr.html.contains(
            "loading=\"lazy\" src=\"/assets/docs/demos/camera/macos-dark.webp\""
        ),
        "expected loading=\"lazy\" before src in SSR HTML"
    );
    assert!(
        ssr.html.contains("width=\"1440\" height=\"900\""),
        "expected intrinsic width/height HTML attrs on screenshot <img>"
    );
    let img_needle = "src=\"/assets/docs/demos/camera/macos-dark.webp\"";
    let img_pos = ssr.html.find(img_needle).expect("macos-dark img in SSR HTML");
    let tag_start = ssr.html[..img_pos].rfind("<img ").expect("<img start");
    let tag_end = ssr.html[tag_start..].find('>').map(|o| tag_start + o).expect("<img end");
    let img_tag = &ssr.html[tag_start..=tag_end];
    let class_attr = img_tag
        .split("class=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("class attr on <img>");
    let struct_class = class_attr
        .split_whitespace()
        .find(|c| *c != "nv")
        .expect("structural CSS class on <img>");
    let rule_prefix = format!(".{struct_class}{{");
    let rule_start = ssr.style_css.find(&rule_prefix).expect("<img> CSS rule in stylesheet");
    let rule_end = ssr.style_css[rule_start..]
        .find('}')
        .map(|o| rule_start + o)
        .expect("CSS rule end");
    let img_css = &ssr.style_css[rule_start..=rule_end];
    assert!(img_css.contains("width:100%;"), "expected width:100% on <img>: {img_css}");
    assert!(img_css.contains("height:auto;"), "expected height:auto on <img>: {img_css}");
    assert!(img_css.contains("aspect-ratio:1.6;"), "expected aspect-ratio:1.6 on <img>: {img_css}");

    // Flip OS theme to Light -> visibility swaps without remounting or changing node structure.
    h_dark.set_os_theme(ColorScheme::Light, ContrastLevel::Standard);
    assert_eq!(node_display(&h_dark, first_dark), Some(Display::None));
    assert_eq!(node_display(&h_dark, first_light), Some(Display::Block));
    assert_eq!(h_dark.text_of(&format!("{first_prefix}-theme-label")), "Light");

    // Switching the first showcase to iOS leaves the second showcase independently on macOS.
    h_dark.press(&format!("{first_prefix}-tab-ios"));
    let first_ios = h_dark.find(&format!("{first_prefix}-img"));
    assert_eq!(
        image_url(&h_dark, first_ios).as_deref(),
        Some("/assets/docs/demos/camera/ios-dark.webp")
    );
    let second_mac_tab = h_dark.find(&format!("{second_prefix}-tab-macos"));
    assert_eq!(h_dark.aria_selected(second_mac_tab), Some(true));
}

#[test]
fn interactive_stage_keeps_status_pill_and_switches_back_to_live_on_stage_action() {
    let mut src = SiteSource::new();
    src.insert(
        "modules/camera/index.mdx",
        "---\ntitle: Camera\nstage: module-camera\n---\n\n# Camera\n\nLive camera docs.",
    );
    let registry = default_component_registry();
    let (site, diagnostics) =
        compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diagnostics.is_empty(), "{diagnostics:#?}");

    let mut playgrounds = PlaygroundRegistry::new();
    playgrounds.register(
        PlaygroundMeta::new("module-camera", "Live Camera", "").with_demo_id("camera"),
        || {
            if let Some(ctx) = try_use_stage_context() {
                ctx.set_status(StageStatus::demo());
            }
            Node::new()
                .child(Text("Camera Stage Live Body").test_id("camera-stage-body"))
                .child(StageActionStrip::new(
                    None,
                    vec![StageActionSpec::new("zoom-2x", "2x Zoom", "camera.zoom", Some("2.0"))],
                ))
        },
    );

    let cfg = DocsSiteConfig::new("NV")
        .with_docs_prefix("/docs")
        .with_demo_manifest(sample_manifest());
    let mut surface = create_docs_surface_with_viewport(
        SurfaceId::ROOT,
        "/docs/modules/camera",
        DocsViewport::desktop_default(),
        cfg,
        Arc::new(site),
        Arc::new(playgrounds),
        DocsHostServices::new(),
    );
    let mut backend = nativeview_backend_headless::HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut backend).expect("frame 1");

    let mut h = DocsHarness::mount_view(|| Node::new());
    h.surface = surface;
    h.backend = backend;

    // Status pill remains visible alongside the platform switcher and reflects `ctx.set_status`.
    assert_eq!(h.text_of("docs-stage-status-module-camera"), "Demo");
    let stage_tabs = h.find("docs-stage-module-camera-platforms-tabs");
    let tabs_layout = h.surface.store().try_row::<Layout>(stage_tabs).expect("tabs layout");
    assert_eq!(
        tabs_layout.flex_wrap(),
        FlexWrap::Wrap,
        "InteractiveStage platform tabs must wrap cleanly instead of clipping horizontally"
    );
    let tabs_vis = h.surface.store().try_row::<Visual>(stage_tabs).expect("tabs visual");
    assert_ne!(
        tabs_vis.overflow_x(),
        Overflow::Auto,
        "wrapped InteractiveStage tabs must not clip via overflow-x:auto"
    );
    assert!(h.maybe_find("docs-stage-module-camera-platforms-tab-live").is_some());
    assert!(h.maybe_find("docs-stage-module-camera-platforms-tab-macos").is_some());
    assert!(
        h.maybe_find("docs-stage-module-camera-platforms-tab-web").is_none(),
        "InteractiveStage already renders live Web in Live tab and must omit redundant Web tab"
    );
    assert_eq!(h.text_of("camera-stage-body"), "Camera Stage Live Body");
    assert_eq!(count_image_nodes(&h), 0);

    // Clicking Skia tab switches the stage body to Skia screenshots while keeping status pill.
    h.press("docs-stage-module-camera-platforms-tab-skia");
    assert_eq!(h.text_of("docs-stage-status-module-camera"), "Demo");
    let img_dark = h.find("docs-stage-module-camera-platforms-img-dark");
    assert_eq!(
        image_url(&h, img_dark).as_deref(),
        Some("/assets/docs/demos/camera/skia-dark.png")
    );
    assert!(h.text_of("docs-stage-module-camera-platforms-caption").contains("Skia GPU"));

    // Pressing a StageActionStrip button ("Apply to Stage") automatically switches back to `Live`.
    h.press("docs-stage-action-zoom-2x");
    let live_tab = h.find("docs-stage-module-camera-platforms-tab-live");
    assert_eq!(h.aria_selected(live_tab), Some(true));
    assert_eq!(count_image_nodes(&h), 0);
    let live_wrap = h.find("docs-stage-module-camera-platforms-live");
    assert_ne!(node_display(&h, live_wrap), Some(Display::None));
}
