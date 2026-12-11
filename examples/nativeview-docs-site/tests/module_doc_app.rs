//! `<ModuleDocApp>` on `/docs/modules/camera` and `/docs/modules/motion`: server-rendered Overview,
//! tab switching, the live camera playground on `MemoryCameraBackend`, nav-derived guide cards
//! with zoom links into guide heroes, and per-module tab memory across navigation.

mod support;

use nativeview_abi::Key64;
use nativeview_docs::{DocsViewport, ZOOM_LAYOUT_GROUP, module_guides};
use nativeview_docs_site::{embedded_compiled_site, render_nv_docs_ssr};
use nativeview_motion::projection::read_layout_projection;
use support::InteractiveHarness;

fn scoped(local: &str) -> Key64 {
    Key64::of(ZOOM_LAYOUT_GROUP).combine(Key64::of(local))
}

#[test]
fn overview_is_server_rendered_with_showcase_and_body() {
    let ssr = render_nv_docs_ssr("/docs/modules/camera", "", DocsViewport::desktop_default()).expect("SSR camera");
    let html = &ssr.html;
    for needle in ["module-camera-header", "module-camera-tab-overview", "module-camera-tab-api", "camera-bento-root", "Quickstart", "MemoryCameraBackend"] {
        assert!(html.contains(needle), "camera SSR misses {needle}");
    }
    assert!(!html.contains("pg-mod-camera-root"), "playground renders only on its tab");
    assert!(!html.contains("&lt;ModuleDocApp"), "the tag never leaks as text");

    let motion = render_nv_docs_ssr("/docs/modules/motion", "", DocsViewport::desktop_default()).expect("SSR motion");
    assert!(motion.html.contains("module-motion-tab-playground"));
    assert!(motion.html.contains("Capabilities"));
}

#[test]
fn guides_follow_the_module_nav_folder_in_sidebar_order() {
    let site = embedded_compiled_site();
    let camera = module_guides(&site, "/modules/camera");
    let titles: Vec<&str> = camera.iter().map(|g| g.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Installation & Permissions",
            "Devices & Formats",
            "Preview & Coordinates",
            "Photo, Video & Snapshots",
            "Controls, 3A & Video Effects",
            "Frame Processors",
            "Lifecycle, Errors & Testing",
        ]
    );
    assert!(camera.iter().all(|g| !g.description.is_empty()));
    let heroes = camera.iter().filter(|g| g.hero.is_some()).count();
    assert_eq!(heroes, 6, "every camera guide but lifecycle opens with a hero");
    assert_eq!(module_guides(&site, "/modules/motion").len(), 3);
    assert!(module_guides(&site, "/modules/no-such-module").is_empty());
}

#[test]
fn camera_playground_drives_a_real_memory_session() {
    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    assert!(h.maybe_find("pg-mod-camera-root").is_none());
    h.press("module-camera-tab-playground");
    assert!(h.maybe_find("camera-bento-root").is_none(), "overview unmounted");
    assert!(h.text_of("pg-mod-camera-status").contains("Memory Back Wide · 1×"));

    h.press("pg-mod-camera-zoom-5");
    assert_eq!(h.text_of("pg-mod-camera-result"), "set_zoom(5) → 5×");

    // The front camera tops out at 3×: the backend clamps, and the UI reports it.
    h.press("pg-mod-camera-device-1");
    h.press("pg-mod-camera-zoom-10");
    assert_eq!(h.text_of("pg-mod-camera-result"), "set_zoom(10) → clamped to 3×");
    assert!(h.text_of("pg-mod-camera-status").contains("Memory Front TrueDepth · 3×"));

    h.press("pg-mod-camera-device-0");
    h.press("pg-mod-camera-format-heif");
    h.press("pg-mod-camera-shoot");
    let result = h.text_of("pg-mod-camera-result");
    assert!(result.starts_with("take_photo(HEIF) → "), "{result}");
    assert!(result.contains(" · ISO "), "{result}");
}

#[test]
fn tabs_switch_panels_and_remember_the_selection_per_module() {
    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    h.press("module-camera-tab-api");
    assert!(h.maybe_find("module-camera-panel").is_some());
    assert!(h.maybe_find("camera-bento-root").is_none());

    // "On this page" targets Overview headings, so following one returns to Overview.
    h.press("docs-toc-quickstart");
    assert!(h.maybe_find("camera-bento-root").is_some(), "TOC link reopened Overview");
    h.press("module-camera-tab-api");

    h.press("module-camera-tab-guides");
    let card = h.find("module-camera-guide-frame-processors");
    assert!(h.maybe_find("module-camera-guide-lifecycle-and-testing").is_some());
    let proj = read_layout_projection(h.surface.store(), card).expect("hero guide cards are zoom sources");
    assert_eq!(proj.layout_id, scoped("module-guide-camera-frames"));

    h.press("module-camera-guide-frame-processors");
    assert_eq!(h.text_of("docs-page-title"), "Frame Processors");
    let hero = h.find("camera-guide-hero-camera-frames");
    let adopted = read_layout_projection(h.surface.store(), hero).expect("hero is a zoom destination");
    assert_eq!(adopted.layout_id, scoped("module-guide-camera-frames"), "hero adopts the pressed card");

    // Back on the module page the Guides tab is still selected.
    h.press("camera-guide-hero-back");
    assert!(h.maybe_find("module-camera-guides").is_some(), "guides tab restored");

    // Tab memory is per module.
    let mut motion = InteractiveHarness::mount("/docs/modules/motion");
    assert!(motion.maybe_find("module-motion-guides").is_none());
    motion.press("module-motion-tab-playground");
    assert!(motion.maybe_find("pg-mod-motion-root").is_some());
}
