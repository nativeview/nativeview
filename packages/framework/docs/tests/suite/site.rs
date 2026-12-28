//! Deep headless + SSR integration tests for `nativeview-docs`.

use std::sync::Arc;

use super::common::{DocsHarness, RUST_SNIPPET, build_config, build_fixture_site, build_playgrounds};
use nativeview_abi::ColorRgba;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_web::WebBackend;
use nativeview_web_html_web::register_web_html_systems;
use nativeview_docs::{
    DocsAppState, DocsHostServices, DocsRoute, DocsViewport, callout_tone, docs_theme_config,
    syntax_color, system_appearance, MOBILE_BREAKPOINT_PT, TOC_BREAKPOINT_PT, create_docs_surface,
    create_docs_surface_at_route,
};
use nativeview_clipboard::ClipboardBackend;
use nativeview_host_services::ServiceSlots;
use nativeview_interop::ContrastLevel;
use nativeview_mdx::{CalloutKind, MdxTokenKind};
use nativeview_ui::{Appearance, Polarity, Skin, TenantBrand, Theme, ThemeMode, relative_luminance, wcag_contrast};
use nativeview_router::Routable;
use nativeview_system_env::{ColorScheme, MemorySystemEnv, SystemEnvService, ThemeSnapshot};

#[test]
fn route_normalization_and_routable_roundtrip() {
    assert_eq!(DocsRoute::new("").as_str(), "/");
    assert_eq!(
        DocsRoute::new("/guides/quickstart/").as_str(),
        "/guides/quickstart"
    );
    assert_eq!(
        DocsRoute::parse_uri("/guides/quickstart?tab=cargo#install"),
        Some(DocsRoute("/guides/quickstart".into()))
    );
    assert_eq!(
        DocsRoute::new("/guides/quickstart").to_path(),
        "/guides/quickstart"
    );
    assert_eq!(DocsRoute::new("/").href("/docs/"), "/docs");
    assert_eq!(
        DocsRoute::new("/guides/quickstart").href("/docs"),
        "/docs/guides/quickstart"
    );
    assert_eq!(
        DocsRoute::parse_link_target("/guides/quickstart#install"),
        Some((
            Some(DocsRoute::new("/guides/quickstart")),
            Some("install".into())
        ))
    );
    assert_eq!(
        DocsRoute::parse_link_target("#binary-pipeline"),
        Some((None, Some("binary-pipeline".into())))
    );
    assert_eq!(DocsRoute::parse_link_target("https://example.com"), None);
}

#[test]
fn docs_theme_follows_os_with_docs_brand_and_syntax_and_callout_tones() {
    let dark = docs_theme_config(ThemeMode::System).resolve(Appearance::DARK);
    let light = docs_theme_config(ThemeMode::System).resolve(Appearance::LIGHT);
    assert_eq!(dark, Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS));
    assert_eq!(light, Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS));
    assert_eq!(dark.surface.canvas, ColorRgba::rgb(0x09, 0x09, 0x0b));
    assert_eq!(light.surface.base, ColorRgba::WHITE);
    assert_ne!(dark.status.accent.solid, Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::STUDIO).status.accent.solid);
    // An explicit user mode overrides the OS.
    assert!(!docs_theme_config(ThemeMode::Light).resolve(Appearance::DARK).is_dark());

    let all_kinds = [
        MdxTokenKind::Plain,
        MdxTokenKind::Keyword,
        MdxTokenKind::TypeName,
        MdxTokenKind::StringLit,
        MdxTokenKind::Comment,
        MdxTokenKind::Number,
        MdxTokenKind::Function,
        MdxTokenKind::Macro,
        MdxTokenKind::Attribute,
        MdxTokenKind::Punctuation,
        MdxTokenKind::DiffAdd,
        MdxTokenKind::DiffDel,
    ];
    // Light elevation reads canvas (tinted) → base (white card).
    assert!(relative_luminance(light.surface.canvas) < relative_luminance(light.surface.base));
    for p in Polarity::ALL {
        let theme = Theme::preset(p, Skin::Precision).with_tenant(TenantBrand::DOCS);
        let min = if theme.is_high_contrast() { 7.0 } else { 4.5 };
        for kind in all_kinds {
            let c = syntax_color(&theme.syntax, kind);
            // Code well and highlighted lines (`accent.subtle`).
            for (bg_name, bg) in [("code well", theme.surface.sunken), ("highlighted line", theme.status.accent.subtle)] {
                let r = wcag_contrast(c, bg);
                assert!(r >= min, "{p:?} {kind:?} on {bg_name}: {r:.2} < {min}");
            }
        }
        for kind in [CalloutKind::Tip, CalloutKind::Info, CalloutKind::Warning, CalloutKind::Danger, CalloutKind::Note] {
            let tone = callout_tone(&theme, kind);
            let r = wcag_contrast(tone.colors.text, tone.colors.subtle);
            assert!(r >= min, "{p:?} {kind:?} callout title: {r:.2} < {min}");
        }
    }
    assert_eq!(callout_tone(&dark, CalloutKind::Danger).colors, dark.status.danger);

    let sys_env = Arc::new(MemorySystemEnv::new());
    let services = DocsHostServices::from_slots(
        ServiceSlots::builder()
            .set_value(SystemEnvService::new(Arc::clone(&sys_env)))
            .build(),
    );
    sys_env.set_theme(ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        ..ThemeSnapshot::default()
    });
    assert_eq!(system_appearance(&services, true), Appearance::LIGHT);

    sys_env.set_theme(ThemeSnapshot {
        color_scheme: Some(ColorScheme::Dark),
        contrast: ContrastLevel::High,
        ..ThemeSnapshot::default()
    });
    assert_eq!(
        system_appearance(&services, false),
        Appearance { scheme: ColorScheme::Dark, contrast: ContrastLevel::High }
    );

    sys_env.set_theme(ThemeSnapshot {
        color_scheme: None,
        ..ThemeSnapshot::default()
    });
    assert_eq!(system_appearance(&services, true), Appearance::DARK);

    let shared_cell = nativeview_docs::ThemeModeCell::default();
    let mut app_state = DocsAppState::new(
        build_config(),
        build_fixture_site(),
        build_playgrounds(),
        services.clone(),
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    )
    .with_theme_mode(shared_cell.clone());
    assert_eq!(app_state.theme_mode(), ThemeMode::System);
    assert!(app_state.theme().is_dark(), "None scheme falls back to config.default_dark");
    // The user mode pins a scheme, and writes through the cell owned by DocsAppState.
    app_state.set_theme_mode(ThemeMode::Light);
    assert_eq!(app_state.theme_mode(), ThemeMode::Light);
    assert_eq!(shared_cell.get(), ThemeMode::Light);
    assert!(!app_state.theme().is_dark());
}

#[test]
fn desktop_1280x800_three_column_and_mobile_390x844_drawer_collapse() {
    use nativeview_tables::media::MediaQuery;

    assert_eq!(MOBILE_BREAKPOINT_PT, 960.0);
    assert_eq!(TOC_BREAKPOINT_PT, 1200.0);

    // Desktop 1280x800: navbar + desktop sidebar + article + TOC + CSS-hidden mobile menu toggle
    let desktop = DocsHarness::mount("/", DocsViewport::new(1280.0, 800.0));
    let root = desktop.find("docs-root");
    assert_eq!(
        desktop.raw_str(root, "viewport-mode").as_deref(),
        Some("desktop")
    );
    assert_eq!(
        desktop
            .raw_str(desktop.find("docs-navbar"), "accessibilityRole")
            .as_deref(),
        Some("banner")
    );
    let desktop_sidebar = desktop.find("docs-sidebar-desktop");
    assert_eq!(
        desktop
            .raw_str(desktop_sidebar, "accessibilityRole")
            .as_deref(),
        Some("navigation")
    );
    assert_eq!(
        desktop.node_show_on(desktop_sidebar),
        Some(MediaQuery::min_width(960))
    );
    assert_eq!(
        desktop
            .raw_str(desktop.find("docs-article"), "accessibilityRole")
            .as_deref(),
        Some("article")
    );
    let desktop_toc = desktop.find("docs-toc");
    assert_eq!(
        desktop.raw_str(desktop_toc, "accessibilityRole").as_deref(),
        Some("complementary")
    );
    assert_eq!(
        desktop.node_show_on(desktop_toc),
        Some(MediaQuery::min_width(1200))
    );
    let desktop_menu_toggle = desktop.find("docs-mobile-menu-toggle");
    assert_eq!(
        desktop.node_show_on(desktop_menu_toggle),
        Some(MediaQuery::max_width(959))
    );
    assert_eq!(
        desktop.node_show_on(desktop.find("docs-section-tabs")),
        Some(MediaQuery::min_width(960))
    );
    assert_eq!(
        desktop.node_show_on(desktop.find("docs-github-link")),
        Some(MediaQuery::min_width(960))
    );
    assert!(
        desktop.node_has_responsive_query(
            desktop.find("docs-article-container"),
            MediaQuery::max_width(959)
        )
    );
    assert!(desktop.maybe_find("docs-sidebar-drawer").is_none());

    let toc_link = desktop.find("docs-toc-architecture-overview");
    assert_eq!(
        desktop.raw_str(toc_link, "accessibilityRole").as_deref(),
        Some("link")
    );
    assert_eq!(
        desktop.raw_str(toc_link, "href").as_deref(),
        Some("#architecture-overview")
    );

    let heading = desktop.find("docs-heading-architecture-overview");
    assert_eq!(
        desktop.raw_str(heading, "accessibilityRole").as_deref(),
        Some("heading")
    );
    assert_eq!(desktop.raw_str(heading, "aria-level").as_deref(), Some("2"));

    // Tablet 1024x768: identical DOM tree with declarative `@media` hiding TOC (< 1200pt)
    let tablet = DocsHarness::mount("/", DocsViewport::new(1024.0, 768.0));
    assert_eq!(
        tablet.raw_str(tablet.find("docs-root"), "viewport-mode").as_deref(),
        Some("tablet")
    );
    assert_eq!(
        tablet.node_show_on(tablet.find("docs-sidebar-desktop")),
        Some(MediaQuery::min_width(960))
    );
    assert_eq!(
        tablet.node_show_on(tablet.find("docs-toc")),
        Some(MediaQuery::min_width(1200))
    );

    // Mobile 390x844: identical initial DOM tree (0 hydration mismatches), sidebar & TOC hidden via
    // CSS `@media` at T=0ms, mobile drawer toggle opens overlay with `max_width(959)`.
    let mut mobile = DocsHarness::mount("/", DocsViewport::new(390.0, 844.0));
    assert_eq!(
        mobile.raw_str(mobile.find("docs-root"), "viewport-mode").as_deref(),
        Some("mobile")
    );
    assert_eq!(
        mobile.node_show_on(mobile.find("docs-sidebar-desktop")),
        Some(MediaQuery::min_width(960))
    );
    assert_eq!(
        mobile.node_show_on(mobile.find("docs-toc")),
        Some(MediaQuery::min_width(1200))
    );
    assert_eq!(
        mobile.node_show_on(mobile.find("docs-mobile-menu-toggle")),
        Some(MediaQuery::max_width(959))
    );
    assert!(mobile.maybe_find("docs-sidebar-drawer").is_none());

    // Verify SSR emits exact zero-flicker `@media` hide rules & mobile article padding.
    let ssr_services = DocsHostServices::new();
    let mut ssr_surface = create_docs_surface_at_route(
        nativeview_abi::SurfaceId::new(99, 0),
        "/",
        build_config(),
        build_fixture_site(),
        build_playgrounds(),
        ssr_services,
    );
    let mut ssr_web = WebBackend::new();
    register_web_html_systems(ssr_web.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(ssr_web.table_registry_mut());
    nativeview_linking_web::register_linking_web_tables(ssr_web.table_registry_mut());
    ssr_surface.commit_to(nativeview_abi::FrameId(1), &mut ssr_web).expect("ssr commit_to");
    let ssr = ssr_web.render_ssr(ssr_surface.store());
    let m_prefix = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => "nv-m-",
        nativeview_backend_web::CssClassNaming::Compact => "_m",
    };
    assert!(
        ssr.style_css.contains(&format!("@media (width < 960px){{.{m_prefix}")),
        "expected desktop-only @media hide rule in SSR CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(&format!("@media (width < 1200px){{.{m_prefix}")),
        "expected TOC-only @media hide rule in SSR CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css.contains(&format!("@media (960px <= width){{.{m_prefix}")),
        "expected mobile-only @media hide rule in SSR CSS:\n{}",
        ssr.style_css
    );
    assert!(
        ssr.style_css
            .contains("padding-top:24px;padding-right:20px;padding-left:20px;"),
        "expected mobile responsive article padding rule in SSR CSS:\n{}",
        ssr.style_css
    );

    mobile.press("docs-mobile-menu-toggle");
    let drawer = mobile.find("docs-sidebar-drawer");
    assert_eq!(
        mobile.raw_str(drawer, "accessibilityRole").as_deref(),
        Some("dialog")
    );
    assert!(mobile.maybe_find("docs-sidebar-overlay").is_none());

    // Navigating via mobile drawer link navigates and closes drawer
    mobile.press("docs-nav-guides-quickstart");
    assert!(mobile.maybe_find("docs-sidebar-drawer").is_none());
    assert_eq!(mobile.text_of("docs-page-title"), "Quickstart");
}

#[test]
fn sidebar_and_prev_next_navigation_updates_rendered_page() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    assert_eq!(h.text_of("docs-page-title"), "Native View Engine Docs");

    // Sidebar link navigation -> /guides/quickstart
    let qs_before = h.find("docs-nav-guides-quickstart");
    let a11y_qs_before = h.surface.store().try_row::<nativeview_tables::tables::Accessibility>(qs_before);
    assert_eq!(a11y_qs_before.and_then(|a| a.current()), None);
    assert_eq!(a11y_qs_before.and_then(|a| a.selected()), None);

    h.press("docs-nav-guides-quickstart");
    assert_eq!(h.text_of("docs-page-title"), "Quickstart");
    assert!(h.text_of("docs-article").contains("Install Toolchain"));
    let qs_after = h.find("docs-nav-guides-quickstart");
    let a11y_qs_after = h.surface.store().try_row::<nativeview_tables::tables::Accessibility>(qs_after);
    assert_eq!(
        a11y_qs_after.and_then(|a| a.current()),
        Some(nativeview_tables::tables::AriaCurrent::Page)
    );
    assert_eq!(a11y_qs_after.and_then(|a| a.selected()), None);

    // Prev/Next pagination: Next -> Interactive Components
    assert!(
        h.text_of("docs-next-link")
            .contains("Interactive Components")
    );
    h.press("docs-next-link");
    assert_eq!(h.text_of("docs-page-title"), "Interactive Components");
    assert!(h.text_of("docs-article").contains("quantum-flux-capacitor"));

    // Prev -> Quickstart -> Overview
    h.press("docs-prev-link");
    assert_eq!(h.text_of("docs-page-title"), "Quickstart");
    h.press("docs-prev-link");
    assert_eq!(h.text_of("docs-page-title"), "Native View Engine Docs");
}

#[test]
fn cmd_k_search_modal_filters_search_index_and_navigates() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    assert!(h.maybe_find("docs-search-dialog").is_none());

    // Open via platform-primary Cmd/Ctrl+K shortcut (works via Shortcuts store table).
    let is_apple = cfg!(any(target_os = "macos", target_os = "ios"));
    h.keydown("docs-root", "k", is_apple, !is_apple, false, false);
    assert!(h.maybe_find("docs-search-dialog").is_some());

    // Close via Escape, then reopen via navbar trigger button
    h.keydown("docs-search-input", "Escape", false, false, false, false);
    assert!(h.maybe_find("docs-search-dialog").is_none());

    h.press("docs-search-trigger");
    // The dialog owns its elevated overlay surface (no shell override).
    let dialog = h.find("docs-search-dialog");
    assert_eq!(h.bg(dialog), Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.overlay);

    // Type unique query present only in /guides/components
    h.type_text("docs-search-input", "quantum-flux-capacitor");
    // Hits are grouped under their page title; the first hit is the matching heading.
    let hit0_text = h.text_of("docs-search-hit-0");
    let results_text = h.text_of("docs-search-results");
    assert!(
        results_text.starts_with("Interactive Components") && hit0_text.contains("Unique searchable token"),
        "expected SearchIndex hit grouped under Interactive Components, got: {results_text}"
    );
    let hit0 = h.find("docs-search-hit-0");
    assert!(
        h.raw_str(hit0, "accessibilityLabel").is_some_and(|l| l.ends_with("Interactive Components")),
        "a hit names its page for assistive tech"
    );

    // Press Enter on selected hit -> navigates directly to /guides/components & closes modal
    h.keydown("docs-search-input", "Enter", false, false, false, false);
    assert!(h.maybe_find("docs-search-dialog").is_none());
    assert_eq!(h.text_of("docs-page-title"), "Interactive Components");

    h.set_os_theme(ColorScheme::Dark, ContrastLevel::Standard);
    h.press("docs-search-trigger");
    let dialog = h.find("docs-search-dialog");
    let dark = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS);
    assert_eq!(h.bg(dialog), dark.surface.overlay);
    assert_ne!(dark.surface.overlay, dark.surface.base, "overlay elevation is distinct in Dark");
}

#[test]
fn live_os_appearance_changes_rethemes_mounted_docs_until_user_pins_a_mode() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    let root = h.find("docs-root");
    assert_eq!(h.raw_str(root, "data-theme").as_deref(), Some("light"));

    // OS switches after mount: the live nativeview-system-env subscription re-resolves System mode.
    for (scheme, contrast, polarity, attr) in [
        (ColorScheme::Dark, ContrastLevel::Standard, Polarity::Dark, "dark"),
        (ColorScheme::Dark, ContrastLevel::High, Polarity::HighContrastDark, "dark"),
        (ColorScheme::Light, ContrastLevel::High, Polarity::HighContrastLight, "light"),
        (ColorScheme::Light, ContrastLevel::Standard, Polarity::Light, "light"),
    ] {
        h.set_os_theme(scheme, contrast);
        let root = h.find("docs-root");
        assert_eq!(h.raw_str(root, "data-theme").as_deref(), Some(attr), "{polarity:?}");
        assert_eq!(h.bg(root), Theme::preset(polarity, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.canvas, "{polarity:?}");
    }

    // The user pins Dark via Workbench Appearance; later OS changes no longer override it.
    h.press("docs-workbench-toggle");
    h.press("docs-theme-mode-option-dark");
    h.set_os_theme(ColorScheme::Light, ContrastLevel::Standard);
    let root = h.find("docs-root");
    assert_eq!(h.raw_str(root, "data-theme").as_deref(), Some("dark"));
    assert_eq!(h.raw_str(root, "data-theme-mode").as_deref(), Some("dark"));
    assert_eq!(h.bg(root), Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.canvas);

    // Back to System: the OS appearance applies again immediately.
    h.press("docs-theme-mode-option-system");
    let root = h.find("docs-root");
    assert_eq!(h.raw_str(root, "data-theme").as_deref(), Some("light"));
    assert_eq!(h.raw_str(root, "data-theme-mode").as_deref(), Some("system"));
}

/// The System / Light / Dark control lives in the Workbench popover as a SegmentedControl
/// (`radiogroup` with `radio` options): exactly one segment is checked, and it follows the user's choice.
#[test]
fn theme_mode_control_presses_exactly_the_active_mode() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    h.press("docs-workbench-toggle");
    assert_eq!(
        h.raw_str(h.find("docs-theme-mode"), "accessibilityRole").as_deref(),
        Some("radiogroup")
    );
    for (press, expected) in [(None, "system"), (Some("light"), "light"), (Some("dark"), "dark"), (Some("system"), "system")] {
        if let Some(mode) = press {
            h.press(&format!("docs-theme-mode-option-{mode}"));
        }
        for mode in ["system", "light", "dark"] {
            let seg = h.find(&format!("docs-theme-mode-option-{mode}"));
            assert_eq!(h.raw_str(seg, "accessibilityRole").as_deref(), Some("radio"));
            assert_eq!(
                h.raw_str(seg, "aria-checked").as_deref(),
                Some(if mode == expected { "true" } else { "false" }),
                "{mode} after {press:?}"
            );
        }
    }
}

#[test]
fn desktop_sidebar_toggle_and_collapsed_index_sidebar() {
    use nativeview_docs::DocsNavSection;
    use nativeview_tables::tables::{Display, Layout};

    let sidebar_display = |h: &DocsHarness| {
        let id = h.find("docs-sidebar-desktop");
        h.surface.store().try_row::<Layout>(id).map(|l| l.display())
    };

    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    assert_ne!(sidebar_display(&h), Some(Display::None), "sidebar open on standard doc page");
    assert_eq!(h.raw_str(h.find("docs-root"), "data-sidebar-collapsed").as_deref(), Some("false"));

    // Toggle button collapses and expands the desktop sidebar without unmounting it.
    let before_id = h.find("docs-sidebar-desktop");
    h.press("docs-sidebar-toggle");
    assert_eq!(h.find("docs-sidebar-desktop"), before_id, "sidebar stays mounted when collapsed");
    assert_eq!(sidebar_display(&h), Some(Display::None), "toggle collapses sidebar via display: none");
    assert_eq!(h.raw_str(h.find("docs-root"), "data-sidebar-collapsed").as_deref(), Some("true"));

    h.press("docs-sidebar-toggle");
    assert_eq!(h.find("docs-sidebar-desktop"), before_id, "sidebar reuses mounted node on expand");
    assert_ne!(sidebar_display(&h), Some(Display::None), "toggle expands sidebar");
    assert_eq!(h.raw_str(h.find("docs-root"), "data-sidebar-collapsed").as_deref(), Some("false"));

    // Hub section configured with collapsed index sidebar starts collapsed on its index route
    // and automatically opens when navigating to a child page without remounting sidebar rows.
    let cfg = build_config().with_sections(vec![
        DocsNavSection::new("overview", "Overview", "/", "/")
            .with_collapsed_index_sidebar(true),
        DocsNavSection::new("guides", "Guides", "/guides", "/guides/quickstart"),
    ]);
    let mut hub = DocsHarness::mount_with("/", DocsViewport::desktop_default(), cfg, None);
    let hub_sidebar_id = hub.find("docs-sidebar-desktop");
    assert_eq!(sidebar_display(&hub), Some(Display::None), "collapsed by default on hub index");
    hub.press("docs-section-guides");
    assert_eq!(hub.find("docs-sidebar-desktop"), hub_sidebar_id, "sidebar preserved across hub->guide navigation");
    assert_ne!(sidebar_display(&hub), Some(Display::None), "opens automatically on guide page");
}

/// Rendered-contrast guard: every visible text run of the mounted fixture site (shell, MDX
/// content, code, callouts, search results) meets WCAG AA (AAA in high contrast) against its
/// actual painted background, in all four polarities.
#[test]
fn every_rendered_text_run_is_readable_in_all_four_polarities() {
    let mut failures = Vec::new();
    for route in ["/", "/guides/components"] {
        let mut h = DocsHarness::mount(route, DocsViewport::desktop_default());
        for (scheme, contrast, min) in [
            (ColorScheme::Light, ContrastLevel::Standard, 4.5),
            (ColorScheme::Dark, ContrastLevel::Standard, 4.5),
            (ColorScheme::Light, ContrastLevel::High, 7.0),
            (ColorScheme::Dark, ContrastLevel::High, 7.0),
        ] {
            h.set_os_theme(scheme, contrast);
            let non_text = if contrast == ContrastLevel::High { 4.5 } else { 3.0 };
            // The shell and page, then the open search modal with results, in this polarity.
            for surface in ["page", "search"] {
                if surface == "search" {
                    h.press("docs-search-trigger");
                    h.type_text("docs-search-input", "component");
                }
                for v in h.text_contrast_violations(min).into_iter().chain(h.indicator_contrast_violations(non_text)) {
                    failures.push(format!("{route} {surface} {scheme:?}/{contrast:?}: {v}"));
                }
            }
            h.keydown("docs-search-input", "Escape", false, false, false, false);
            assert!(h.maybe_find("docs-search-input").is_none(), "Escape closes search");
        }
    }
    assert!(failures.is_empty(), "{} low-contrast text runs:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn theme_follows_os_then_toggle_pins_canvas_and_surface_colors() {
    // The harness host reports a light OS appearance: System mode follows it on mount.
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    let dark = Theme::preset(Polarity::Dark, Skin::Precision).with_tenant(TenantBrand::DOCS);
    let light = Theme::preset(Polarity::Light, Skin::Precision).with_tenant(TenantBrand::DOCS);
    let root_id = h.find("docs-root");
    let nav_id = h.find("docs-navbar");
    assert_eq!(h.raw_str(root_id, "data-theme").as_deref(), Some("light"));
    assert_eq!(h.bg(root_id), light.surface.canvas);
    assert_eq!(h.bg(nav_id), light.surface.base);

    // The user pins dark mode via Workbench Appearance.
    h.press("docs-workbench-toggle");
    h.press("docs-theme-mode-option-dark");
    // A pinned scheme survives a later OS change while the OS contrast preference still applies.
    h.set_os_theme(ColorScheme::Light, ContrastLevel::High);
    let root_id = h.find("docs-root");
    assert_eq!(h.raw_str(root_id, "data-theme").as_deref(), Some("dark"));
    assert_eq!(h.bg(root_id), Theme::preset(Polarity::HighContrastDark, Skin::Precision).with_tenant(TenantBrand::DOCS).surface.canvas);
    h.set_os_theme(ColorScheme::Light, ContrastLevel::Standard);
    let root_id = h.find("docs-root");
    let nav_id = h.find("docs-navbar");
    assert_eq!(h.raw_str(root_id, "data-theme").as_deref(), Some("dark"));
    assert_eq!(h.bg(root_id), dark.surface.canvas);
    assert_eq!(h.bg(nav_id), dark.surface.base);

    // And pins light mode.
    h.press("docs-theme-mode-option-light");
    let root_id = h.find("docs-root");
    assert_eq!(h.raw_str(root_id, "data-theme").as_deref(), Some("light"));
    assert_eq!(h.bg(root_id), light.surface.canvas);
}

#[test]
fn code_block_copy_writes_exact_snippet_to_clipboard() {
    use nativeview_tables::tables::Accessibility;

    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    let copy_btn = h.find_prefix("docs-code-copy-");
    let aria_label = |h: &DocsHarness, id| {
        h.surface
            .store()
            .try_row::<Accessibility>(id)
            .map(|a| a.label().to_owned())
            .unwrap_or_default()
    };
    assert_eq!(aria_label(&h, copy_btn), "Copy code to clipboard");

    h.press_id(copy_btn);

    let copied = h
        .clipboard
        .read_text()
        .expect("clipboard read")
        .expect("clipboard should contain copied code");
    assert_eq!(copied, RUST_SNIPPET);

    let copy_btn_after = h.find_prefix("docs-code-copy-");
    assert_eq!(aria_label(&h, copy_btn_after), "Copied to clipboard");
    let root = h.find("docs-root");
    assert_eq!(h.raw_str(root, "data-copied-seq").as_deref(), Some("1"));
}

#[test]
fn search_arrow_navigation_is_single_step_and_binary_index_loads_cleanly() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());
    h.press("docs-search-trigger");

    // Empty query lists all 3 pages; ArrowDown moves 0 -> 1 (never 0 -> 2), ArrowUp moves 1 -> 0.
    let hit0 = h.find("docs-search-hit-0");
    let hit1 = h.find("docs-search-hit-1");
    assert_eq!(h.raw_str(hit0, "accessibilityRole").as_deref(), Some("option"));
    let sel_of = |harness: &DocsHarness, id| {
        harness
            .surface
            .store()
            .try_row::<nativeview_tables::tables::Accessibility>(id)
            .and_then(|a| a.selected())
    };
    assert_eq!(sel_of(&h, hit0), Some(nativeview_tables::tables::AriaTriState::True));
    assert_eq!(sel_of(&h, hit1), Some(nativeview_tables::tables::AriaTriState::False));

    h.keydown("docs-search-input", "ArrowDown", false, false, false, false);
    let hit0 = h.find("docs-search-hit-0");
    let hit1 = h.find("docs-search-hit-1");
    assert_eq!(sel_of(&h, hit0), Some(nativeview_tables::tables::AriaTriState::False));
    assert_eq!(sel_of(&h, hit1), Some(nativeview_tables::tables::AriaTriState::True));

    h.keydown("docs-search-input", "ArrowUp", false, false, false, false);
    let hit0 = h.find("docs-search-hit-0");
    assert_eq!(sel_of(&h, hit0), Some(nativeview_tables::tables::AriaTriState::True));

    // Autofocus bit is set on docs-search-input while open.
    let input_id = h.find("docs-search-input");
    assert!(
        h.surface
            .store()
            .try_row::<nativeview_tables::tables::Interaction>(input_id)
            .is_some_and(|i| i.autofocus())
    );

    // Binary search index decode + source tracking + corrupt-buffer error handling.
    let site = build_fixture_site();
    let encoded = site.search_index.encode().expect("encode search index");
    let services = DocsHostServices::new();
    let mut st = DocsAppState::new(
        build_config(),
        Arc::clone(&site),
        build_playgrounds(),
        services,
        DocsRoute::root(),
        DocsViewport::desktop_default(),
    );
    assert_eq!(st.search_index_source(), nativeview_docs::SearchIndexSource::Embedded);
    let count = st.load_search_index_bytes(&encoded).expect("decode search.nv-idx");
    assert_eq!(count, site.search_index.docs.len());
    assert_eq!(st.search_index_source(), nativeview_docs::SearchIndexSource::BinaryFetched);
    assert!(st.load_search_index_bytes(&[0u8; 8]).is_err());

    // Scroll-spy anchor update does NOT bump anchor_nav_seq, whereas navigate_with_anchor does.
    let seq_before = st.anchor_nav_seq;
    assert!(st.set_scroll_spy_anchor(Some("binary-pipeline".to_owned())));
    assert_eq!(st.anchor_nav_seq, seq_before);
    st.navigate_with_anchor(None, Some("architecture-overview".to_owned()));
    assert_eq!(st.anchor_nav_seq, seq_before + 1);

    // Sequence-gated copied-code reset ignores stale sequences.
    st.copied_code_key = Some("block-0".to_owned());
    st.copied_code_seq = 5;
    assert!(!st.clear_copied_code_if_seq(4));
    assert!(st.is_code_copied("block-0"));
    assert!(st.clear_copied_code_if_seq(5));
    assert!(!st.is_code_copied("block-0"));
}

#[test]
fn sidebar_folder_chevron_toggles_and_theme_and_tabs_support_arrow_keys() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());

    // Folder chevron collapses/expands child pages independently of navigation.
    assert!(h.maybe_find("docs-nav-guides-quickstart").is_some());
    h.press("docs-nav-toggle-guides");
    assert!(h.maybe_find("docs-nav-guides-quickstart").is_none());
    h.press("docs-nav-toggle-guides");
    assert!(h.maybe_find("docs-nav-guides-quickstart").is_some());

    // Theme segmented control inside Workbench activates via Enter and Space.
    h.press("docs-workbench-toggle");
    h.keydown("docs-theme-mode-option-light", "Enter", false, false, false, false);
    assert_eq!(h.raw_str(h.find("docs-theme-mode-option-light"), "aria-checked").as_deref(), Some("true"));
    assert_eq!(h.raw_str(h.find("docs-theme-mode-option-system"), "aria-checked").as_deref(), Some("false"));
    h.keydown("docs-theme-mode-option-dark", " ", false, false, false, false);
    assert_eq!(h.raw_str(h.find("docs-theme-mode-option-dark"), "aria-checked").as_deref(), Some("true"));
    assert_eq!(h.raw_str(h.find("docs-theme-mode-option-light"), "aria-checked").as_deref(), Some("false"));
    h.keydown("docs-theme-mode-option-system", "Enter", false, false, false, false);
    assert_eq!(h.raw_str(h.find("docs-theme-mode-option-system"), "aria-checked").as_deref(), Some("true"));
    h.keydown("docs-workbench-panel", "Escape", false, false, false, false);

    // :::tabs uses nativeview_ui::TabsRoot and switches panels via ArrowRight.
    let first_tab = h
        .find_matching(|s| s.starts_with("docs-tab-") && s.ends_with("-0"))
        .expect("first tab trigger");
    let first_tid = h
        .surface
        .store()
        .try_row::<nativeview_tables::tables::DebugId>(first_tab)
        .expect("tid")
        .test_id()
        .to_owned();
    h.keydown(&first_tid, "ArrowRight", false, false, false, false);
    let panel_after = h.find_prefix("docs-tab-panel-");
    assert!(h.collect_text(panel_after).contains("ctest --test-dir cxx/build"));

    // Mobile ToC disclosure renders H2 headings only and jumps + collapses on press.
    h.press("docs-toc-mobile-summary");
    assert!(
        h.maybe_find("docs-toc-mobile-binary-pipeline").is_none(),
        "On this page ToC must show H2 headings only (omitting H3)"
    );
    let mob_link = h.find("docs-toc-mobile-architecture-overview");
    h.press_id(mob_link);
    assert_eq!(
        h.raw_str(h.find("docs-root"), "data-anchor").as_deref(),
        Some("architecture-overview")
    );
}

#[test]
fn interactive_tabs_and_live_demo_playground_work_in_page() {
    let mut h = DocsHarness::mount("/", DocsViewport::desktop_default());

    // 1. Switch :::tabs from Cargo -> CMake
    let panel_id = h.find_prefix("docs-tab-panel-");
    assert!(h.collect_text(panel_id).contains("cargo test --workspace"));

    let second_tab = h
        .find_matching(|s| s.starts_with("docs-tab-") && s.ends_with("-1"))
        .expect("second tab trigger");
    h.press_id(second_tab);

    let panel_after = h.find_prefix("docs-tab-panel-");
    assert!(
        h.collect_text(panel_after)
            .contains("ctest --test-dir cxx/build")
    );

    // 2. Verify the LiveDemo island region & interactive counter state
    let demo_frame = h.find("docs-demo-counter");
    assert_eq!(
        h.island_region(demo_frame),
        Some(("counter".to_owned(), nativeview_island::IslandTrigger::Interaction))
    );
    assert_eq!(h.raw_str(demo_frame, "data-nv-island"), None, "no raw island attrs");
    assert_eq!(h.text_of("demo-counter-value"), "Count: 0");

    h.press("demo-counter-inc");
    assert_eq!(h.text_of("demo-counter-value"), "Count: 1");
    h.press("demo-counter-inc");
    assert_eq!(h.text_of("demo-counter-value"), "Count: 2");

    // 3. Switch LiveDemo to Code tab and back to Preview
    h.press("docs-demo-tab-code-counter");
    assert!(h.maybe_find("docs-demo-code-counter").is_some());
    assert!(h.text_of("docs-demo-code-counter").contains("Signal::new"));

    h.press("docs-demo-tab-preview-counter");
    assert!(h.maybe_find("docs-demo-preview-counter").is_some());
}

#[test]
fn create_docs_surface_at_route_renders_target_page_for_ssr() {
    let services = DocsHostServices::new();
    let mut surface = create_docs_surface_at_route(
        nativeview_abi::SurfaceId::ROOT,
        "/guides/components",
        build_config(),
        build_fixture_site(),
        build_playgrounds(),
        services.clone(),
    );
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(web.table_registry_mut());
    nativeview_linking_web::register_linking_web_tables(web.table_registry_mut());
    surface.commit_to(nativeview_abi::FrameId(1), &mut web).expect("web commit_to");
    let html = web.render_html(surface.store());
    assert!(
        html.contains("Interactive Components"),
        "SSR HTML missing page title: {html}"
    );
    assert!(html.contains("role=\"article\""), "SSR HTML missing article role");
    assert!(html.contains("role=\"banner\""), "SSR HTML missing banner role");
    assert!(
        html.contains("role=\"navigation\""),
        "SSR HTML missing navigation role"
    );

    // Also verify default root entrypoint compiles & mounts cleanly
    let mut root_surface = create_docs_surface(
        nativeview_abi::SurfaceId::new(2, 0),
        build_config(),
        build_fixture_site(),
        build_playgrounds(),
        services,
    );
    let mut headless = HeadlessBackend::new();
    root_surface
        .commit_to(nativeview_abi::FrameId(1), &mut headless)
        .expect("root commit_to");
    assert!(
        headless
            .dump_tree(root_surface.store())
            .contains("Native View Engine Docs")
    );
}

#[test]
fn docs_prefix_and_custom_pages_coexist_cleanly() {
    use nativeview_docs::{CustomPageRegistry, create_docs_surface_with_pages};
    use nativeview_view::{Node, Text};

    let cfg = build_config()
        .with_base_path("/repo")
        .with_docs_prefix("/docs");
    assert_eq!(cfg.docs_route_for_content("/").as_str(), "/docs");
    assert_eq!(
        cfg.docs_route_for_content("/guides/quickstart").as_str(),
        "/docs/guides/quickstart"
    );
    assert_eq!(
        cfg.docs_route_for_content("/docs/guides/quickstart").as_str(),
        "/docs/guides/quickstart"
    );
    assert_eq!(cfg.content_route_for("/docs").as_deref(), Some("/"));
    assert_eq!(
        cfg.content_route_for("/docs/guides/quickstart").as_deref(),
        Some("/guides/quickstart")
    );
    assert_eq!(cfg.content_route_for("/"), None);
    assert_eq!(cfg.content_route_for("/examples"), None);
    assert_eq!(
        cfg.resolve_docs_href("/guides/quickstart"),
        "/repo/docs/guides/quickstart"
    );

    let mut custom = CustomPageRegistry::new();
    custom.register("/", || {
        Node::new()
            .test_id("custom-landing")
            .child(Text("Custom Landing Hero"))
    });
    let custom = Arc::new(custom);
    let services = DocsHostServices::new();

    // Render custom landing at "/"
    let mut landing_surface = create_docs_surface_with_pages(
        nativeview_abi::SurfaceId::new(10, 0),
        "/",
        DocsViewport::desktop_default(),
        cfg.clone(),
        build_fixture_site(),
        build_playgrounds(),
        custom.clone(),
        services.clone(),
    );
    let mut web = WebBackend::new();
    register_web_html_systems(web.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(web.table_registry_mut());
    nativeview_linking_web::register_linking_web_tables(web.table_registry_mut());
    landing_surface
        .commit_to(nativeview_abi::FrameId(1), &mut web)
        .expect("landing commit");
    let landing_html = web.render_ssr(landing_surface.store()).html;
    assert!(landing_html.contains("Custom Landing Hero"));
    assert!(!landing_html.contains("docs-sidebar-desktop"));

    // Render prefixed docs page at "/docs/guides/quickstart"
    let mut docs_surface = create_docs_surface_with_pages(
        nativeview_abi::SurfaceId::new(11, 0),
        "/docs/guides/quickstart",
        DocsViewport::desktop_default(),
        cfg,
        build_fixture_site(),
        build_playgrounds(),
        custom,
        services,
    );
    let mut web_docs = WebBackend::new();
    register_web_html_systems(web_docs.table_registry_mut());
    nativeview_accessibility_web::register_accessibility_web_tables(web_docs.table_registry_mut());
    nativeview_linking_web::register_linking_web_tables(web_docs.table_registry_mut());
    docs_surface.commit_to(nativeview_abi::FrameId(1), &mut web_docs).expect("docs commit");
    let docs_html = web_docs.render_ssr(docs_surface.store()).html;
    assert!(docs_html.contains("Quickstart"));
    assert!(docs_html.contains("docs-sidebar-desktop"));
    assert!(docs_html.contains("href=\"/repo/docs/guides/components\""));
}

#[test]
fn docs_text_scale_returns_to_100_percent_without_split_brain() {
    use nativeview_system_env::{MemorySystemEnv, SystemEnvBackend, SystemEnvBridge, ThemeSnapshot};
    use nativeview_tables::TestIdExt;
    use nativeview_tables::tables::Typography as TypographyTable;

    let mem_env = Arc::new(MemorySystemEnv::new());
    mem_env.set_theme(ThemeSnapshot {
        font_scale_x1000: 2000,
        ..ThemeSnapshot::default()
    });
    let bus = Arc::new(nativeview_host_services::TypedEventBus::new());
    let slots = nativeview_host_services::ServiceSlots::builder()
        .set_value(SystemEnvService::new(Arc::clone(&mem_env)))
        .build();
    let services = DocsHostServices::from_parts(slots, Arc::clone(&bus));
    SystemEnvBridge::publish_theme(&bus, mem_env.get_theme().unwrap().into());

    let mut surface = create_docs_surface(
        nativeview_abi::SurfaceId::new(20, 0),
        nativeview_docs::DocsSiteConfig::new("Scale Test"),
        build_fixture_site(),
        build_playgrounds(),
        services,
    );
    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface
        .commit_to(nativeview_abi::FrameId(1), &mut headless)
        .expect("commit 200%");

    let font_size_of = |store: &nativeview_store::NodeStore, tid: &str| -> f32 {
        let id = store.get_by_test_id(tid)
            .unwrap_or_else(|e| panic!("{e}"));
        std::iter::once(id)
            .chain(store.children(id).iter().copied())
            .find_map(|n| store.try_row::<TypographyTable>(n))
            .unwrap_or_else(|| panic!("no typography on test_id={tid} or its children"))
            .font_size()
    };

    let desc_200 = font_size_of(surface.store(), "docs-page-description");
    let toc_200 = font_size_of(surface.store(), "docs-toc-title");
    assert!(
        (desc_200 - 32.0).abs() < 0.1,
        "expected docs-page-description at 200% (32px), got {desc_200}"
    );
    assert!(
        (toc_200 - 26.0).abs() < 0.1,
        "expected docs-toc-title (token typography) at 200% (26px), got {toc_200}"
    );

    // Browser / OS returns to 100% via TypedEventBus ONLY (simulating the web system-env host):
    // BOTH docs views AND nativeview-ui controls MUST drop cleanly back to 100% (zero split-brain).
    let snap_100 = ThemeSnapshot {
        font_scale_x1000: 1000,
        ..ThemeSnapshot::default()
    };
    mem_env.set_theme(snap_100);
    SystemEnvBridge::publish_theme(&bus, snap_100);
    surface
        .commit_to(nativeview_abi::FrameId(2), &mut headless)
        .expect("commit 100%");
    surface
        .commit_to(nativeview_abi::FrameId(3), &mut headless)
        .expect("commit 100% settled");

    let desc_100 = font_size_of(surface.store(), "docs-page-description");
    let toc_100 = font_size_of(surface.store(), "docs-toc-title");
    assert!(
        (desc_100 - 16.0).abs() < 0.1,
        "expected docs-page-description back at 100% (16px), got {desc_100}"
    );
    assert!(
        (toc_100 - 13.0).abs() < 0.1,
        "expected docs-toc-title back at 100% (13px), got {toc_100}"
    );
}

#[test]
fn docs_replays_retained_theme_published_before_frame_1_mount() {
    use nativeview_system_env::{ColorScheme, MemorySystemEnv, SystemEnvBridge, ThemeSnapshot};

    let mem_env = Arc::new(MemorySystemEnv::with_initial(
        ThemeSnapshot {
            color_scheme: None,
            ..ThemeSnapshot::default()
        },
        nativeview_system_env::LocaleSnapshot::default(),
    ));
    let bus = Arc::new(nativeview_host_services::TypedEventBus::new());
    let slots = nativeview_host_services::ServiceSlots::builder()
        .set_value(SystemEnvService::new(Arc::clone(&mem_env)))
        .build();
    let services = DocsHostServices::from_parts(slots, Arc::clone(&bus));
    let handle = nativeview_docs::DocsStateHandle::new();
    let config = nativeview_docs::DocsSiteConfig::new("Theme Replay Test")
        .with_state_handle(handle.clone());
    let mut surface = create_docs_surface(
        nativeview_abi::SurfaceId::new(21, 0),
        config,
        build_fixture_site(),
        build_playgrounds(),
        services,
    );

    // Host publishes Light appearance AFTER creating the unmounted surface and BEFORE Frame 1
    // (exact startup order of `nativeview-skia-shell --theme light` via `bind_direct_host`).
    let light_snap = ThemeSnapshot {
        color_scheme: Some(ColorScheme::Light),
        ..ThemeSnapshot::default()
    };
    mem_env.set_theme(light_snap);
    SystemEnvBridge::publish_theme(&bus, light_snap);

    let mut headless = nativeview_backend_headless::HeadlessBackend::new();
    surface
        .commit_to(nativeview_abi::FrameId(1), &mut headless)
        .expect("commit Frame 1");

    let scheme = handle
        .read_with(|s| s.appearance.scheme)
        .expect("mounted state after Frame 1");
    assert_eq!(
        scheme,
        ColorScheme::Light,
        "Frame 1 must mount directly in Light when a retained theme snapshot was published pre-mount"
    );
}
