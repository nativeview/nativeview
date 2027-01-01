//! Module pages as split-stage workbooks: every module page carries its crate pill and API
//! reference link; pages declaring `stage:` render their live playground beside the text (no
//! inner tab bar, no showcase banner); the stage footer hands the page off to a phone by QR
//! code; and the SDK language chosen anywhere applies site-wide.
#![cfg(test)]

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
    let updater = ssr("/docs/modules/updater");
    assert!(updater.contains("docs-module-crate") && updater.contains("nativeview-updater"));
    assert!(updater.contains("docs-split-stage"), "module pages carry their live stage");
    let i18n = ssr("/docs/modules/i18n");
    assert!(i18n.contains("docs-module-crate") && i18n.contains("nativeview-i18n"));
    assert!(!i18n.contains("docs-split-stage"), "colocated framework prose page stays a reading column");
    let overview = ssr("/docs/modules");
    assert!(!overview.contains("docs-module-crate"), "the directory itself is no module page");
    assert!(!overview.contains("docs-split-stage"), "overview stays a reading column");
    let guide = ssr("/docs/guides/styling");
    assert!(!guide.contains("docs-module-crate") && !guide.contains("docs-api-reference-link"));
    assert!(!guide.contains("docs-split-stage"), "no stage forced onto a prose guide");
}

/// `Kbd` takes its keys as a property; `<Kbd>K</Kbd>` would show up as text.
#[test]
fn no_page_shows_a_component_tag_as_text() {
    for page in &embedded_compiled_site().pages {
        let markdown = page_markdown(page, &nv_docs_site_config(""), &playground_registry());
        assert!(!markdown.contains("<Kbd>"), "{}: write <Kbd keys=\"K\" />", page.route);
    }
}

/// Modules whose page has no live demo yet. Every module now ships with one; keep this empty.
const MODULES_WITHOUT_A_DEMO: &[&str] = &[];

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

#[test]
fn reconnect_window_stops_at_the_budget_and_can_restart() {
    let mut h = InteractiveHarness::mount("/docs/modules/websocket");
    for expected in ["125–250 ms", "250–500 ms", "500–1000 ms", "1000–2000 ms", "2000–4000 ms"] {
        assert!(h.text_of("socket-delay").contains(expected));
        h.press("socket-advance");
    }
    assert!(h.text_of("socket-delay").contains("No more retries"));
    h.press("socket-reset");
    assert!(h.text_of("socket-delay").contains("125–250 ms"));
}

#[test]
fn haptics_table_booking_clamps_and_keeps_booking_at_limits() {
    let mut h = InteractiveHarness::mount("/docs/modules/haptics");
    assert_eq!(h.text_of("guests-count"), "2 guests");
    h.press("guests-less");
    assert_eq!(h.text_of("guests-count"), "1 guest");
    h.press("guests-book");
    assert_eq!(h.text_of("guests-book"), "Table booked");
    // Pressing `-` at the 1-guest limit keeps both guest count and booking intact.
    h.press("guests-less");
    assert_eq!(h.text_of("guests-count"), "1 guest");
    assert_eq!(h.text_of("guests-book"), "Table booked");
    // Changing guest count resets the booking state and clamps at 8.
    for expected in 2..=8 {
        h.press("guests-more");
        assert_eq!(h.text_of("guests-count"), format!("{expected} guests"));
    }
    assert_eq!(h.text_of("guests-book"), "Book a table");
    h.press("guests-book");
    assert_eq!(h.text_of("guests-book"), "Table booked");
    h.press("guests-more");
    assert_eq!(h.text_of("guests-count"), "8 guests");
    assert_eq!(h.text_of("guests-book"), "Table booked");
}

#[test]
fn notifications_tea_reminder_reports_unavailable_without_host_client() {
    let mut h = InteractiveHarness::mount("/docs/modules/notifications");
    assert_eq!(h.text_of("tea-status"), "Takes 5 seconds in this demo");
    h.press("tea-remind");
    assert_eq!(h.text_of("tea-status"), "Reminders do not work here");
}

#[test]
fn accessibility_departures_emits_table_and_set_aria_and_updates_on_sort() {
    let html = ssr("/docs/modules/accessibility");
    for needle in [
        "aria-rowcount=\"5\"",
        "aria-colcount=\"3\"",
        "aria-sort=\"ascending\"",
        "aria-posinset=\"1\"",
        "aria-setsize=\"3\"",
        "aria-orientation=\"horizontal\"",
        "aria-hidden=\"true\"",
    ] {
        assert!(html.contains(needle), "accessibility SSR missing {needle}");
    }
    let mut h = InteractiveHarness::mount("/docs/modules/accessibility");
    assert!(h.text_of("departures-status").contains("4 trains · sorted by leaves in, ascending"));
    h.press("departures-sort-destination");
    assert!(h.text_of("departures-status").contains("sorted by destination, ascending"));
    assert!(h.text_of("departures-row-0").contains("Hamburg Hbf"));
    h.press("departures-sort-destination");
    assert!(h.text_of("departures-status").contains("sorted by destination, descending"));
    assert!(h.text_of("departures-row-0").contains("Zurich HB"));
    h.press("departures-filter-soon");
    assert!(h.text_of("departures-status").contains("3 trains"));
    h.press("departures-filter-low");
    assert!(h.text_of("departures-status").contains("2 trains"));
}

#[test]
fn inspector_ticket_toggles_docs_inspector_and_padding_state() {
    let mut h = InteractiveHarness::mount("/docs/modules/inspector");
    assert_eq!(h.text_of("inspector-seats"), "2 seats");
    h.press("inspector-add-seat");
    assert_eq!(h.text_of("inspector-seats"), "3 seats");
    assert_eq!(h.text_of("inspector-padding"), "Roomy padding");
    h.press("inspector-padding");
    assert_eq!(h.text_of("inspector-padding"), "Compact padding");
    assert_eq!(h.text_of("inspector-toggle"), "Inspect this card");
    h.press("inspector-toggle");
    assert_eq!(h.text_of("inspector-toggle"), "Close inspector");
    h.press("inspector-toggle");
    assert_eq!(h.text_of("inspector-toggle"), "Inspect this card");
}

#[test]
fn island_comment_region_stamps_attributes_and_defers_reset_while_paused() {
    let html = ssr("/docs/modules/island");
    assert!(html.contains("data-nv-island=\"demo-comments-1\""));
    assert!(html.contains("data-nv-hydrate=\"interaction\""));
    let mut h = InteractiveHarness::mount("/docs/modules/island");
    assert_eq!(h.text_of("island-badge"), "Sleeping");
    h.press("island-helpful");
    assert_eq!(h.text_of("island-badge"), "Awake");
    assert_eq!(h.text_of("island-helpful"), "Helpful (4)");
    h.press("island-pause");
    assert_eq!(h.text_of("island-badge"), "Paused");
    h.press("island-reset");
    assert_eq!(h.text_of("island-badge"), "Paused (reset queued)");
    h.press("island-pause");
    assert_eq!(h.text_of("island-badge"), "Sleeping");
    assert_eq!(h.text_of("island-helpful"), "Helpful (3)");
    h.press("pg-mod-island-wake-option-idle");
    assert_eq!(h.text_of("island-badge"), "Awake");
    h.press("pg-mod-island-wake-option-load");
    assert_eq!(h.text_of("island-badge"), "Awake");
}

#[test]
fn web_element_uptime_bar_emits_custom_tag_classes_and_attributes() {
    let html = ssr("/docs/modules/web-element");
    assert!(html.contains("<nv-uptime-bar"), "SSR should emit custom element tag");
    assert!(html.contains("status=\"operational\""), "SSR should emit initial status attr");
    assert!(html.contains("region=\"Frankfurt\""), "SSR should emit initial region attr");
    let mut h = InteractiveHarness::mount("/docs/modules/web-element");
    assert!(h.text_of("uptime-summary").contains("Frankfurt · Operational (18 ms)"));
    h.press("uptime-set-warn");
    assert!(h.text_of("uptime-summary").contains("Degraded — Elevated queue wait"));
    h.press("pg-mod-web-element-region-option-tokyo");
    assert!(h.text_of("uptime-summary").contains("Tokyo · Degraded"));
    h.press("uptime-set-down");
    assert!(h.text_of("uptime-summary").contains("Edge node unreachable"));
    h.press("uptime-set-ok");
    assert!(h.text_of("uptime-summary").contains("Tokyo · Operational (42 ms)"));
}

#[test]
fn assets_browser_resolves_photos_encodes_spaces_and_blocks_traversal() {
    let html = ssr("/docs/modules/assets");
    assert!(html.contains("asset://docs/media/lake.jpg"));
    let prefixed = render_nv_docs_ssr(
        "/docs/modules/assets",
        "/native-view-engine",
        DocsViewport::desktop_default(),
    )
    .expect("prefixed SSR")
    .html;
    assert!(prefixed.contains("/native-view-engine/assets/docs/media/lake.jpg"));
    let mut h = InteractiveHarness::mount("/docs/modules/assets");
    assert!(h.text_of("asset-resolved").contains("docs/media/lake.jpg"));
    h.press("asset-pick-dunes");
    assert!(h.text_of("asset-resolved").contains("docs/media/dunes.jpg"));
    h.press("asset-pick-night");
    assert!(h.text_of("asset-resolved").contains("docs/media/night.jpg"));
    h.press("asset-pick-spaces");
    assert!(h.text_of("asset-resolved").contains("lake%20view.jpg"));
    h.press("asset-pick-escape");
    assert!(h.text_of("asset-resolved").contains("PathTraversal"));
}

#[test]
fn tv_cinema_shelf_moves_spatial_focus_and_preserves_row_memory() {
    let html = ssr("/docs/modules/tv");
    assert!(html.contains("role=\"listbox\""));
    assert!(html.contains("aria-activedescendant=\"tv-card-1\""));
    let mut h = InteractiveHarness::mount("/docs/modules/tv");
    assert!(h.text_of("tv-status").contains("Alpine Rail"));
    h.press("tv-dpad-right");
    h.press("tv-dpad-right");
    assert!(h.text_of("tv-status").contains("Glass City"));
    h.press("tv-dpad-down");
    h.press("tv-dpad-left");
    assert!(h.text_of("tv-status").contains("Solaris Lab"));
    // Returning to row 1 restores Glass City via SpatialFocusGroupId LRU memory.
    h.press("tv-dpad-up");
    assert!(h.text_of("tv-status").contains("Glass City"));
    h.press("tv-dpad-select");
    assert!(h.text_of("tv-status").contains("Playing Glass City"));
    // Navigating while playing exits playback cleanly so focus and status never desync.
    h.press("tv-dpad-left");
    assert!(h.text_of("tv-status").contains("Focused: Night Harbor"));
}

#[test]
fn scroll_physics_strip_compares_rubber_band_and_hard_clamp_presets() {
    let html = ssr("/docs/modules/scroll-physics");
    assert!(html.contains("01 · Morning"));
    let mut h = InteractiveHarness::mount("/docs/modules/scroll-physics");
    assert!(h.text_of("scroll-status").contains("Chapter 1 of 3 · rubber-band"));
    h.press("scroll-pull-edge");
    assert!(h.text_of("scroll-status").contains("stretched"));
    // Switching directly to Windows clears stale Apple stretch text immediately.
    h.press("pg-mod-scroll-physics-profile-option-windows");
    assert!(h.text_of("scroll-status").contains("hard clamp"));
    assert!(!h.text_of("scroll-status").contains("stretched"));
    // Chapter 3 trailing-edge pull under Apple stays on Chapter 3 instead of jumping to Chapter 1.
    h.press("pg-mod-scroll-physics-profile-option-apple");
    h.press("scroll-next");
    h.press("scroll-next");
    assert!(h.text_of("scroll-status").contains("Chapter 3 of 3"));
    h.press("scroll-pull-edge");
    assert!(h.text_of("scroll-status").contains("Chapter 3 of 3 · rubber-band stretched"));
}

#[test]
fn http_demo_fetches_menu_handles_head_byte_cap_and_404() {
    let html = ssr("/docs/modules/http");
    assert!(html.contains("pg-mod-http-root"));
    let mut h = InteractiveHarness::mount("/docs/modules/http");
    assert!(h.text_of("http-status").contains("Ready"));
    h.press("http-send");
    assert!(h.text_of("http-status").contains("HTTP 200"));
    assert!(h.text_of("http-lots").contains("Ethiopia Worka"));
    h.press("pg-mod-http-preset-option-head");
    h.press("http-send");
    assert!(h.text_of("http-status").contains("HTTP 200 · 0 B"));
    h.press("pg-mod-http-preset-option-cap");
    h.press("http-send");
    assert!(h.text_of("http-status").contains("64 B cap"));
    h.press("pg-mod-http-preset-option-404");
    h.press("http-send");
    assert!(h.text_of("http-status").contains("HTTP 404"));
}

#[test]
fn native_component_demo_renders_registered_custom_element_and_unregistered_fallback() {
    let html = ssr("/docs/modules/native-component");
    assert!(html.contains("<nv-demo-rating-card"), "registered SSR emits Custom Element tag");
    assert!(html.contains("data-nv-component=\"RatingCard\""));
    let mut h = InteractiveHarness::mount("/docs/modules/native-component");
    assert!(h.text_of("native-comp-status").contains("4 / 5 stars"));
    h.press("pg-mod-native-component-kind-option-unregistered");
    assert!(h.text_of("native-comp-status").contains("fallback shown"));
    assert!(h.maybe_find("native-comp-unregistered").is_some());
}

#[test]
fn splash_demo_holds_dismisses_and_replays_exits() {
    let html = ssr("/docs/modules/splash");
    assert!(html.contains("splash-overlay"));
    let mut h = InteractiveHarness::mount("/docs/modules/splash");
    assert_eq!(h.text_of("splash-state"), "State: Visible (held)");
    h.press("pg-mod-splash-exit-option-scale-fade");
    assert!(h.text_of("splash-metrics-label").contains("Scale + fade · 320 ms"));
    h.press("splash-ready");
    assert_eq!(h.text_of("splash-state"), "State: Hiding");
    assert_eq!(h.text_of("splash-exit-summary"), "Scale + fade · 320 ms · 1.18×");
    // Mid-flight replay cancels Hiding cleanly back to Visible.
    h.press("splash-replay");
    assert_eq!(h.text_of("splash-state"), "State: Visible (held)");
    // Instant exit settles straight to Hidden on frame 0.
    h.press("pg-mod-splash-exit-option-instant");
    h.press("splash-ready");
    assert_eq!(h.text_of("splash-state"), "State: Hidden");
    assert_eq!(h.text_of("splash-exit-summary"), "Instant · 0 ms");
}

#[test]
fn widgets_demo_emits_widget_attrs_and_applies_domain_actions() {
    let html = ssr("/docs/modules/widgets");
    assert!(html.contains("data-nv-widget-container-shape"));
    assert!(html.contains("data-nv-widget-privacy-sensitive"));
    let mut h = InteractiveHarness::mount("/docs/modules/widgets");
    assert_eq!(h.text_of("widget-count"), "5 / 8");
    assert_eq!(h.text_of("widget-family"), "Small");
    h.press("widget-add");
    assert_eq!(h.text_of("widget-count"), "6 / 8");
    h.press("widget-privacy");
    assert_eq!(h.text_of("widget-count"), "•• / ••");
    h.press("widget-privacy");
    assert_eq!(h.text_of("widget-count"), "6 / 8");
    h.press("pg-mod-widgets-family-option-medium");
    assert_eq!(h.text_of("widget-family"), "Medium");
    h.press("widget-reset");
    assert_eq!(h.text_of("widget-count"), "0 / 8");
}

#[test]
fn web_auth_demo_blocks_invalid_urls_and_handles_missing_host_client() {
    let html = ssr("/docs/modules/web-auth");
    assert!(html.contains("pg-mod-web-auth-root"));
    let mut h = InteractiveHarness::mount("/docs/modules/web-auth");
    assert!(h.text_of("web-auth-status").contains("Signed out"));
    h.press("web-auth-invalid");
    assert!(h.text_of("web-auth-status").contains("Blocked javascript: URL"));
    h.press("web-auth-start");
    assert!(h.text_of("web-auth-status").contains("unavailable on this host"));
}

#[test]
fn app_lifecycle_demo_renders_and_handles_missing_host() {
    let html = ssr("/docs/modules/app-lifecycle");
    assert!(html.contains("pg-mod-app-lifecycle-root"));
    let mut h = InteractiveHarness::mount("/docs/modules/app-lifecycle");
    assert!(h.text_of("lifecycle-status").contains("Draft saved"));
    h.press("lifecycle-toggle-guard");
    assert!(h.text_of("lifecycle-status").contains("unavailable"));
}

#[test]
fn audio_demo_synthesizes_waveform_and_handles_speed_selection() {
    let html = ssr("/docs/modules/audio");
    assert!(html.contains("audio-waveform"));
    let mut h = InteractiveHarness::mount("/docs/modules/audio");
    assert!(h.text_of("audio-status").contains("Press Play"));
    h.press("pg-mod-audio-rate-option-1.5x");
    h.press("audio-play");
    assert!(h.text_of("audio-status").contains("unavailable"));
}

#[test]
fn drag_out_demo_validates_payloads_and_blocks_traversal() {
    let html = ssr("/docs/modules/drag-out");
    assert!(html.contains("drag-out-card"));
    let mut h = InteractiveHarness::mount("/docs/modules/drag-out");
    assert_eq!(h.text_of("drag-out-mime"), "application/pdf");
    assert!(h.text_of("drag-out-validation").contains("Validated · 2 items"));
    h.press("pg-mod-drag-out-payload-option-uri");
    assert_eq!(h.text_of("drag-out-mime"), "text/uri-list");
    h.press("pg-mod-drag-out-payload-option-unsafe");
    assert_eq!(h.text_of("drag-out-mime"), "rejected");
    assert!(h.text_of("drag-out-validation").contains("Blocked before OS drag"));
}

#[test]
fn fonts_demo_computes_unicode_subset_and_handles_missing_host() {
    let html = ssr("/docs/modules/fonts");
    assert!(html.contains("fonts-specimen"));
    let prefixed = render_nv_docs_ssr("/docs/modules/fonts", "/nv-docs", DocsViewport::desktop_default())
        .unwrap_or_else(|e| panic!("prefixed SSR: {e}"))
        .html;
    assert!(prefixed.contains("fonts-specimen"));
    assert_eq!(
        nv_docs_site_config("/nv-docs").resolve_asset_href("assets/fonts/jetbrains-mono-latin.woff2"),
        "/nv-docs/assets/fonts/jetbrains-mono-latin.woff2"
    );
    let mut h = InteractiveHarness::mount("/docs/modules/fonts");
    assert!(h.text_of("fonts-range").contains("U+"));
    h.press("fonts-toggle");
    assert!(h.text_of("fonts-status").contains("unavailable"));
}

#[test]
fn location_demo_evaluates_haversine_geofence_across_waypoints() {
    let html = ssr("/docs/modules/location");
    assert!(html.contains("location-card"));
    let mut h = InteractiveHarness::mount("/docs/modules/location");
    assert_eq!(h.text_of("location-zone"), "Inside 250 m zone");
    h.press("pg-mod-location-spot-option-station");
    assert_eq!(h.text_of("location-zone"), "Outside zone");
    assert!(h.text_of("location-coords").contains("km"));
    h.press("pg-mod-location-spot-option-airport");
    assert_eq!(h.text_of("location-label"), "Airport Terminal");
}

#[test]
fn print_demo_formats_css_page_rule_and_dimensions() {
    let html = ssr("/docs/modules/print");
    assert!(html.contains("print-preview"));
    let mut h = InteractiveHarness::mount("/docs/modules/print");
    assert_eq!(h.text_of("print-dims"), "595 × 842 pt");
    assert!(h.text_of("print-css-rule").contains("@page"));
    assert!(h.text_of("print-color-rule").contains("exact"));
    h.press("print-bg");
    assert!(h.text_of("print-color-rule").contains("economy"));
    h.press("print-orientation");
    assert_eq!(h.text_of("print-dims"), "842 × 595 pt");
    h.press("pg-mod-print-paper-option-letter");
    assert_eq!(h.text_of("print-dims"), "792 × 612 pt");
    h.press("print-run");
    assert!(h.text_of("print-status").contains("unavailable"));
}

#[test]
fn sensors_demo_rotates_gravity_and_adjusts_tilt() {
    let html = ssr("/docs/modules/sensors");
    assert!(html.contains("sensors-level"));
    let mut h = InteractiveHarness::mount("/docs/modules/sensors");
    assert!(h.text_of("sensors-readout").contains("Roll +0.0°"));
    h.press("pg-mod-sensors-preset-option-right");
    assert!(h.text_of("sensors-readout").contains("Roll +14.0°"));
    h.press("sensors-left");
    assert!(h.text_of("sensors-readout").contains("Roll +9.0°"));
    h.press("sensors-zero");
    assert!(h.text_of("sensors-readout").contains("Roll +14.0°"));
    h.press("pg-mod-sensors-preset-option-steep");
    for _ in 0..4 {
        h.press("sensors-right");
    }
    assert!(h.text_of("sensors-readout").contains("Roll +45.0°"));
    h.press("sensors-left");
    assert!(h.text_of("sensors-readout").contains("Roll +40.0°"));
}

#[test]
fn app_scene_demo_toggles_surfaces_presence_and_progress() {
    let html = ssr("/docs/modules/app-scene");
    assert!(html.contains("app-scene-card"));
    let mut h = InteractiveHarness::mount("/docs/modules/app-scene");
    assert!(h.text_of("app-scene-presence").contains("Accessory"));
    h.press("app-scene-settings");
    assert!(h.text_of("app-scene-presence").contains("Standard"));
    h.press("pg-mod-app-scene-progress-option-normal");
    assert!(h.text_of("app-scene-summary").contains("72% running"));
    // Closing the last open surface clears app progress in MemoryAppScene and syncs the UI.
    h.press("app-scene-settings");
    assert!(h.text_of("app-scene-presence").contains("Accessory"));
    assert!(h.text_of("app-scene-summary").contains("Idle"));
    h.press("app-scene-flyout");
    assert!(h.text_of("app-scene-summary").contains("Flyout: open"));
}

#[test]
fn desktop_menu_demo_patches_items_and_switches_platform_accelerators() {
    let html = ssr("/docs/modules/desktop-menu");
    assert!(html.contains("menu-list"));
    let mut h = InteractiveHarness::mount("/docs/modules/desktop-menu");
    assert_eq!(h.text_of("menu-accel-10"), "⌘S");
    h.press("pg-mod-desktop-menu-platform-option-desktop");
    assert_eq!(h.text_of("menu-accel-10"), "Ctrl+S");
    assert_eq!(h.text_of("menu-accel-11"), "Ctrl+Shift+E");
    h.press("menu-cmd-10");
    assert_eq!(h.text_of("menu-cmd-10"), "Saved");
    assert!(h.text_of("menu-status").contains("Save Changes"));
    h.press("menu-toggle-dirty");
    assert!(h.text_of("menu-cmd-10").contains("Save Changes"));
    assert!(h.text_of("menu-status").contains("Save Changes enabled"));
}

#[test]
fn updater_demo_buckets_installs_and_blocks_insecure_http_feeds() {
    let html = ssr("/docs/modules/updater");
    assert!(html.contains("updater-summary-card"));
    let mut h = InteractiveHarness::mount("/docs/modules/updater");
    assert!(h.text_of("updater-feed-status").contains("Feed OK · SHA-256"));
    let initial_buckets = h.text_of("updater-buckets");
    assert!(initial_buckets.contains("Receives 1.5.0") && initial_buckets.contains("Held on 1.4.2"));
    h.press("pg-mod-updater-rollout-option-10");
    assert!(!h.text_of("updater-buckets").contains("Receives 1.5.0"));
    h.press("pg-mod-updater-rollout-option-100");
    let full_buckets = h.text_of("updater-buckets");
    assert!(full_buckets.contains("Receives 1.5.0") && !full_buckets.contains("Held on 1.4.2"));
    h.press("updater-toggle-feed");
    assert!(h.text_of("updater-feed-status").contains("Blocked insecure http://"));
    assert!(h.text_of("updater-buckets").contains("Blocked (HTTP)"));
}

#[test]
fn secure_store_demo_stores_rotates_reveals_and_deletes_secrets() {
    let html = ssr("/docs/modules/secure-store");
    assert!(html.contains("vault-card"));
    let mut h = InteractiveHarness::mount("/docs/modules/secure-store");
    assert_eq!(h.text_of("vault-presence"), "Empty");
    h.press("vault-invalid");
    assert!(h.text_of("vault-status").contains("Rejected empty service key"));
    h.press("vault-store");
    assert_eq!(h.text_of("vault-presence"), "Present");
    assert!(h.text_of("vault-secret").contains("••••"));
    h.press("vault-reveal");
    assert!(h.text_of("vault-secret").contains("tok_live_v1_9f4a"));
    h.press("vault-store");
    assert!(h.text_of("vault-secret").contains("tok_live_v2_9f4a"));
    h.press("vault-delete");
    assert_eq!(h.text_of("vault-presence"), "Empty");
}

#[test]
fn layout_yoga_demo_computes_flexbox_boxes_and_grows_middle_item() {
    let html = ssr("/docs/modules/layout-yoga");
    assert!(html.contains("yoga-canvas"));
    let mut h = InteractiveHarness::mount("/docs/modules/layout-yoga");
    assert!(h.text_of("yoga-readout").contains("x=[10, 112, 214]"));
    assert!(h.text_of("yoga-readout").contains("middle w=56px"));
    h.press("pg-mod-layout-yoga-justify-option-center");
    assert!(h.text_of("yoga-readout").contains("x=[48, 112, 176]"));
    h.press("pg-mod-layout-yoga-justify-option-start");
    assert!(h.text_of("yoga-readout").contains("x=[10, 74, 138]"));
    h.press("yoga-grow");
    assert!(h.text_of("yoga-readout").contains("x=[10, 74, 214]"));
    assert!(h.text_of("yoga-readout").contains("middle w=132px"));
}
