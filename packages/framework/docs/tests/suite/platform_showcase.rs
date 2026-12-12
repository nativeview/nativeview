//! Integration tests for [`DemoManifest`], [`PlatformShowcase`], [`InteractiveStage`] platform
//! switching, and `<PlatformShowcase demo="..." />` MDX rendering.

use std::sync::Arc;

use nativeview_abi::{FrameId, NodeId, SurfaceId};
use nativeview_backend_web::WebBackend;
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
use nativeview_tables::tables::{Display, Layout};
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
}

#[test]
fn platform_showcase_with_live_slot_and_captures_switches_and_preserves_live_state() {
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

    // Starts on Live tab: live widget visible, zero screenshot <img> mounted yet.
    let tablist = h.find("docs-platform-showcase-camera-tabs");
    assert_eq!(h.raw_str(tablist, "accessibilityRole").as_deref(), Some("tablist"));
    let live_tab = h.find("docs-platform-showcase-camera-tab-live");
    assert_eq!(h.aria_selected(live_tab), Some(true));
    assert_eq!(count_image_nodes(&h), 0);

    // Mutate live state before switching away.
    h.press("live-widget");
    assert_eq!(h.text_of("live-clicks"), "clicks=1");

    // Switch to macOS tab: live slot hidden (`Display::None`), macOS dark screenshot mounts.
    h.press("docs-platform-showcase-camera-tab-macos");
    let mac_tab = h.find("docs-platform-showcase-camera-tab-macos");
    assert_eq!(h.aria_selected(mac_tab), Some(true));
    assert_eq!(h.aria_selected(live_tab), Some(false));
    let live_wrap = h.find("docs-platform-showcase-camera-live");
    assert_eq!(
        h.surface.store().try_row::<Layout>(live_wrap).map(|l| l.display()),
        Some(Display::None)
    );
    let img = h.find("docs-platform-showcase-camera-img");
    assert_eq!(
        image_url(&h, img).as_deref(),
        Some("/nv/assets/docs/demos/camera/macos-dark.webp")
    );
    assert!(h.text_of("docs-platform-showcase-camera-caption").contains("AppKit"));

    // Keyboard ArrowRight moves from macOS -> iOS.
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
fn platform_showcase_with_empty_manifest_has_zero_extra_chrome_and_no_broken_images() {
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
}

#[test]
fn platform_showcase_without_live_slot_switches_dark_and_light_urls_reactively_and_in_mdx() {
    let mut src = SiteSource::new();
    src.insert(
        "index.mdx",
        r#"---
title: "Camera Showcase"
---

# Camera Showcase

<PlatformShowcase demo="camera" title="Camera across hosts" />
"#,
    );
    let registry = default_component_registry();
    let (site, diagnostics) =
        compile_site_with_validation(&src, &CompileOptions::default(), &registry);
    assert!(diagnostics.is_empty(), "MDX validation failed: {diagnostics:#?}");

    let cfg = DocsSiteConfig::new("NV Docs").with_demo_manifest(sample_manifest());
    let clipboard = Arc::new(nativeview_clipboard::MemoryClipboard::new());
    let sys_env = Arc::new(nativeview_system_env::MemorySystemEnv::with_initial(
        nativeview_system_env::ThemeSnapshot {
            color_scheme: Some(ColorScheme::Dark),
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
        Arc::new(site),
        Arc::new(PlaygroundRegistry::new()),
        services.clone(),
    );

    let mut h = DocsHarness::mount_view(|| Node::new());
    h.surface = surface;
    h.services = services;
    h.clipboard = clipboard;
    h.sys_env = sys_env;
    h.render();

    // Without live_slot: starts directly on first captured platform (macOS), no Live tab.
    assert!(h.maybe_find("docs-platform-showcase-camera-tab-live").is_none());
    let mac_tab = h.find("docs-platform-showcase-camera-tab-macos");
    assert_eq!(h.aria_selected(mac_tab), Some(true));

    // Dark mode initially.
    let img = h.find("docs-platform-showcase-camera-img");
    assert_eq!(
        image_url(&h, img).as_deref(),
        Some("/assets/docs/demos/camera/macos-dark.webp")
    );
    assert_eq!(h.text_of("docs-platform-showcase-camera-theme-label"), "Dark");

    // Flip OS theme to Light -> macOS switches to -light.webp.
    h.set_os_theme(ColorScheme::Light, ContrastLevel::Standard);
    let img_light = h.find("docs-platform-showcase-camera-img");
    assert_eq!(
        image_url(&h, img_light).as_deref(),
        Some("/assets/docs/demos/camera/macos-light.webp")
    );
    assert_eq!(h.text_of("docs-platform-showcase-camera-theme-label"), "Light");

    // Switch to iOS (dark-only) while in Light mode -> gracefully falls back to ios-dark.webp.
    h.press("docs-platform-showcase-camera-tab-ios");
    let img_ios = h.find("docs-platform-showcase-camera-img");
    assert_eq!(
        image_url(&h, img_ios).as_deref(),
        Some("/assets/docs/demos/camera/ios-dark.webp")
    );

    // Verify Web SSR emits real `<img ... loading="lazy">` with safe src/alt.
    let mut web = WebBackend::new();
    web.register_table_system(ImageWebSystem);
    let ssr = web.render_ssr(h.surface.store());
    assert!(
        ssr.html.contains("src=\"/assets/docs/demos/camera/ios-dark.webp\""),
        "expected screenshot src in SSR HTML"
    );
    assert!(
        ssr.html.contains("loading=\"lazy\""),
        "expected loading=\"lazy\" on screenshot <img> in SSR HTML"
    );
}

#[test]
fn interactive_stage_header_renders_platform_switcher_when_demo_has_captures() {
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
        || Text("Camera Stage Live Body").test_id("camera-stage-body"),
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

    // Stage header renders compact segmented switcher (`Live | macOS | iOS | Skia`).
    assert!(h.maybe_find("docs-stage-module-camera-platforms-tabs").is_some());
    assert!(h.maybe_find("docs-stage-module-camera-platforms-tab-live").is_some());
    assert!(h.maybe_find("docs-stage-module-camera-platforms-tab-macos").is_some());
    assert_eq!(h.text_of("camera-stage-body"), "Camera Stage Live Body");
    assert_eq!(count_image_nodes(&h), 0);

    // Clicking Skia tab switches the stage body to Skia dark screenshot.
    h.press("docs-stage-module-camera-platforms-tab-skia");
    let img = h.find("docs-stage-module-camera-platforms-img");
    assert_eq!(
        image_url(&h, img).as_deref(),
        Some("/assets/docs/demos/camera/skia-dark.png")
    );
    assert!(h.text_of("docs-stage-module-camera-platforms-caption").contains("Skia GPU"));
}
