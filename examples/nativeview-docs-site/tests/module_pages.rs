//! Module pages as split-stage workbooks: every module page carries its crate pill and API
//! reference link; pages declaring `stage:` render their live playground beside the text (no
//! inner tab bar, no showcase banner); the stage footer hands the page off to a phone by QR
//! code; and the SDK language chosen anywhere applies site-wide.

mod support;

use std::path::Path;

use nativeview_docs::render::page_markdown::page_markdown;
use nativeview_docs::{DocsLanguage, DocsViewport};
use nativeview_docs_site::{embedded_compiled_site, nv_docs_site_config, playground_registry, render_nv_docs_ssr};
use support::InteractiveHarness;

fn ssr(route: &str) -> String {
    render_nv_docs_ssr(route, "", DocsViewport::desktop_default()).unwrap_or_else(|e| panic!("SSR {route}: {e}")).html
}

#[test]
fn stage_pages_render_text_beside_their_live_stage() {
    let camera = ssr("/docs/modules/camera");
    for needle in ["docs-split-stage", "docs-stage-module-camera", "docs-module-crate", "nativeview-camera", "Quickstart"] {
        assert!(camera.contains(needle), "camera SSR misses {needle}");
    }
    for gone in ["module-camera-tab-", "docs-module-bento-camera", "camera-bento-root", "&lt;ModuleDocApp"] {
        assert!(!camera.contains(gone), "camera SSR still renders {gone}");
    }
    // The stage moved out of the body: the inline demo section is gone everywhere.
    let button = ssr("/docs/modules/button");
    assert!(button.contains("docs-stage-module-button") && !button.contains("docs-demo-module-button"));
    // A guide can share its module's stage.
    assert!(ssr("/docs/modules/camera/controls-and-effects").contains("docs-stage-module-camera"));
}

#[test]
fn every_module_page_names_its_crate_and_prose_pages_stay_a_reading_column() {
    let haptics = ssr("/docs/modules/haptics");
    assert!(haptics.contains("docs-module-crate") && haptics.contains("nativeview-haptics"));
    assert!(!haptics.contains("docs-split-stage"), "no stage forced onto a prose page");
    let overview = ssr("/docs/modules");
    assert!(!overview.contains("docs-module-crate"), "the directory itself is no module page");
    let guide = ssr("/docs/guides/styling");
    assert!(!guide.contains("docs-module-crate") && !guide.contains("docs-api-reference-link"));
}

/// `Kbd` takes its keys as a property; `<Kbd>K</Kbd>` would show up as text.
#[test]
fn no_page_shows_a_component_tag_as_text() {
    for page in &embedded_compiled_site().pages {
        let markdown = page_markdown(page, &nv_docs_site_config(""), &playground_registry());
        assert!(!markdown.contains("<Kbd>"), "{}: write <Kbd keys=\"K\" />", page.route);
    }
}

/// Modules whose page has no live demo yet. A new module ships with one; delete a line here when
/// its demo lands.
const MODULES_WITHOUT_A_DEMO: &[&str] = &[
    "accessibility",
    "app-scene",
    "assets",
    "desktop-menu",
    "document-extract",
    "filesystem",
    "haptics",
    "http",
    "inspector",
    "island",
    "layout-yoga",
    "linking",
    "media-picker",
    "native-component",
    "notifications",
    "scroll-physics",
    "secure-store",
    "share",
    "splash",
    "storage",
    "system-env",
    "tv",
    "updater",
    "web-auth",
    "web-element",
    "web-html",
    "webview",
    "widgets",
];

#[test]
fn every_module_has_a_live_demo() {
    let site = embedded_compiled_site();
    let registry = playground_registry();
    let mut without = Vec::new();
    for page in &site.pages {
        let Some(slug) = page.route.strip_prefix("/modules/").filter(|s| !s.contains('/')) else {
            continue;
        };
        // Colocated docs of framework crates (`packages/framework/<slug>/docs`) are guides.
        if !Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/modules").join(slug).is_dir() {
            continue;
        }
        match page.frontmatter.stage() {
            Some(id) => assert!(registry.contains(id), "/modules/{slug} names the unknown demo `{id}`"),
            None => without.push(slug),
        }
    }
    without.sort_unstable();
    assert_eq!(without, MODULES_WITHOUT_A_DEMO, "add `stage: module-<slug>` to the module's docs/index.mdx");
}

#[test]
fn stage_footer_opens_a_qr_code_of_the_public_page_url() {
    let mut h = InteractiveHarness::mount("/docs/modules/camera");
    assert!(h.maybe_find("docs-qr-code").is_none(), "closed by default");
    h.press("docs-stage-handoff-module-camera-toggle");
    assert!(h.maybe_find("docs-qr-code").is_some());
    assert!(h.text_of("docs-handoff").contains("https://nativeview.org/docs/modules/camera"));
    // A press outside the anchored overlay is the host's light dismiss: it raises `close`.
    h.custom_event("docs-stage-handoff-module-camera-panel", "close");
    assert!(h.maybe_find("docs-qr-code").is_none(), "a press outside closes it");
}

#[test]
fn markdown_twin_of_a_stage_page_ends_with_its_demo() {
    let site = embedded_compiled_site();
    let page = site.page("/modules/camera").expect("camera page");
    let md = page_markdown(page, &nv_docs_site_config(""), &playground_registry());
    assert!(md.trim_end().contains("**Live demo: "), "{}", &md[md.len().saturating_sub(400)..]);
}

#[test]
fn sdk_language_is_chosen_once_and_follows_the_sdk_pages() {
    let mut h = InteractiveHarness::mount("/docs/sdks/swift");
    assert!(h.text_of("docs-language-trigger").contains("Swift"), "an SDK page selects its language");

    // On an SDK page the menu opens the chosen language's page.
    h.press("docs-language-trigger");
    h.press("docs-language-option-kotlin");
    assert_eq!(h.text_of("docs-page-title"), "Kotlin / Android");
    assert!(h.maybe_find("docs-language-listbox").is_none(), "choosing closes the menu");

    // Elsewhere it only switches the language-aware snippets.
    let mut h = InteractiveHarness::mount("/docs/sdks");
    h.press("docs-language-trigger");
    h.press(&format!("docs-language-option-{}", DocsLanguage::Dart.as_str()));
    assert_eq!(h.text_of("docs-page-title"), "Language SDKs");
    assert!(h.text_of("docs-language-trigger").contains("Dart"));
}
