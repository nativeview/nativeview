use super::*;

#[test]
fn edit_url_prefers_colocated_override_over_base() {
    let cfg = DocsSiteConfig::new("NV")
        .with_edit_base_url("https://github.com/nativeview/nativeview/edit/main/docs/content")
        .with_edit_repo_paths(
            "https://github.com/nativeview/nativeview/edit/main",
            [("modules/camera/index.mdx", "packages/modules/camera/docs/index.mdx")],
        );
    assert_eq!(
        cfg.edit_url_for("modules/camera/index.mdx").as_deref(),
        Some("https://github.com/nativeview/nativeview/edit/main/packages/modules/camera/docs/index.mdx")
    );
    assert_eq!(
        cfg.edit_url_for("guides/routing.mdx").as_deref(),
        Some("https://github.com/nativeview/nativeview/edit/main/docs/content/guides/routing.mdx")
    );
}

#[test]
fn companion_download_href_prefers_explicit_route_then_github_releases() {
    let bare = DocsSiteConfig::new("NV");
    assert_eq!(bare.companion_download_href(), None);

    let fallback = DocsSiteConfig::new("NV")
        .with_github_repo("https://github.com/nativeview/nativeview/");
    assert_eq!(
        fallback.companion_download_href().as_deref(),
        Some("https://github.com/nativeview/nativeview/releases")
    );

    let explicit = fallback
        .with_base_path("/nv")
        .with_companion_download_url("/download");
    assert_eq!(explicit.companion_download_href().as_deref(), Some("/nv/download"));
}

#[test]
fn scoped_sidebar_items_splits_claimed_folder_from_main_docs() {
    let cfg = DocsSiteConfig::new("NV").with_sections(vec![
        DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
        DocsNavSection::new("modules", "Modules", "/docs/modules", "/docs/modules")
            .with_sidebar_root("modules"),
    ]);
    let nav = vec![
        NavNode::Page {
            title: "Overview".into(),
            route: "/".into(),
            badge: None,
            icon: None,
        },
        NavNode::Folder {
            title: "Modules".into(),
            slug: "modules".into(),
            index_route: Some("/modules".into()),
            collapsed: false,
            badge: None,
            icon: None,
            children: vec![NavNode::Folder {
                title: "Camera".into(),
                slug: "camera".into(),
                index_route: Some("/modules/camera".into()),
                collapsed: false,
                badge: None,
                icon: None,
                children: vec![],
            }],
        },
    ];

    let main_items = cfg.scoped_sidebar_items(&nav, None);
    assert_eq!(main_items.len(), 1);

    let module_items = cfg.scoped_sidebar_items(&nav, Some("modules"));
    assert_eq!(module_items.len(), 2);
    assert!(matches!(&module_items[0], NavNode::Page { title, route, .. } if title == "Overview" && route == "/modules"));
    assert!(matches!(&module_items[1], NavNode::Folder { slug, .. } if slug == "camera"));
}

#[test]
fn resolve_asset_href_prefixes_base_path_and_preserves_external_urls() {
    let root = DocsSiteConfig::new("NV");
    let prefixed = DocsSiteConfig::new("NV").with_base_path("/nv");

    assert_eq!(
        root.resolve_asset_href("/assets/docs/bento/camera-dark.png"),
        "/assets/docs/bento/camera-dark.png"
    );
    assert_eq!(
        prefixed.resolve_asset_href("/assets/docs/bento/camera-dark.png"),
        "/nv/assets/docs/bento/camera-dark.png"
    );
    assert_eq!(
        prefixed.resolve_asset_href("/nv/assets/docs/bento/camera-dark.png"),
        "/nv/assets/docs/bento/camera-dark.png"
    );
    assert_eq!(
        prefixed.resolve_asset_href("/nv-assets/a.png"),
        "/nv/nv-assets/a.png"
    );
    assert_eq!(
        root.resolve_asset_href("https://cdn.nativeview.org/x.webp"),
        "https://cdn.nativeview.org/x.webp"
    );
    assert_eq!(
        prefixed.resolve_asset_href("asset://icons/logo.png"),
        "asset://icons/logo.png"
    );
}

#[test]
fn localized_section_lookup_and_sidebar_collapse_match_prefixed_routes() {
    use crate::locale::DocsLocaleConfig;

    let cfg = DocsSiteConfig::new("NV")
        .with_docs_prefix("/docs")
        .with_locales(
            vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()],
            "en",
        )
        .with_sections(vec![
            DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
            DocsNavSection::new("modules", "Modules", "/docs/modules", "/docs/modules")
                .with_sidebar_root("modules")
                .with_collapsed_index_sidebar(true),
            DocsNavSection::new("sdks", "SDKs", "/docs/sdks", "/docs/sdks")
                .with_sidebar_root("sdks"),
            DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
            DocsNavSection::new("examples", "Examples", "/examples", "/examples"),
        ]);

    assert_eq!(cfg.active_section_for("/docs/de/modules").map(|s| s.id.as_str()), Some("modules"));
    assert!(cfg.sidebar_collapsed_by_default("/docs/de/modules"));

    assert_eq!(
        cfg.active_section_for("/docs/de/modules/camera").map(|s| s.id.as_str()),
        Some("modules")
    );
    assert!(!cfg.sidebar_collapsed_by_default("/docs/de/modules/camera"));

    assert_eq!(cfg.active_section_for("/docs/de/sdks").map(|s| s.id.as_str()), Some("sdks"));
    assert_eq!(cfg.active_section_for("/docs/de/sdks/swift").map(|s| s.id.as_str()), Some("sdks"));
    assert_eq!(cfg.active_section_for("/docs/de/api").map(|s| s.id.as_str()), Some("api"));
    assert_eq!(
        cfg.active_section_for("/docs/de/api/nativeview-camera").map(|s| s.id.as_str()),
        Some("api")
    );
    assert_eq!(cfg.active_section_for("/docs/de").map(|s| s.id.as_str()), Some("docs"));
    assert_eq!(cfg.active_section_for("/examples").map(|s| s.id.as_str()), Some("examples"));
}

#[cfg(feature = "compile")]
#[test]
fn localized_section_state_matches_on_initial_mount_and_locale_switch() {
    use std::sync::Arc;
    use nativeview_mdx::{CompileOptions, SiteSource, compile_site};
    use crate::{
        DocsAppState, DocsHostServices, DocsLocaleConfig, DocsRoute, DocsViewport,
        PlaygroundRegistry,
    };

    let mut src = SiteSource::new();
    src.insert("index.mdx", "---\ntitle: Overview\n---\n\nHome.");
    src.insert("modules/index.mdx", "---\ntitle: Modules\n---\n\nHub.");
    src.insert("modules/camera.mdx", "---\ntitle: Camera\n---\n\nCam.");
    src.insert("sdks/index.mdx", "---\ntitle: SDKs\n---\n\nSDKs.");
    let site = Arc::new(compile_site(&src, &CompileOptions::default()));

    let mk_cfg = || {
        DocsSiteConfig::new("NV")
            .with_docs_prefix("/docs")
            .with_locales(
                vec![DocsLocaleConfig::english(), DocsLocaleConfig::german()],
                "en",
            )
            .with_sections(vec![
                DocsNavSection::new("docs", "Docs", "/docs", "/docs"),
                DocsNavSection::new("modules", "Modules", "/docs/modules", "/docs/modules")
                    .with_sidebar_root("modules")
                    .with_collapsed_index_sidebar(true),
                DocsNavSection::new("sdks", "SDKs", "/docs/sdks", "/docs/sdks")
                    .with_sidebar_root("sdks"),
                DocsNavSection::new("api", "API", "/docs/api", "/docs/api"),
            ])
    };

    // Initial mount directly on `/docs/de/modules` recognizes the modules section & collapsed hub.
    let initial_de = DocsAppState::new(
        mk_cfg(),
        Arc::clone(&site),
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/de/modules"),
        DocsViewport::desktop_default(),
    );
    assert_eq!(initial_de.active_route.as_str(), "/docs/de/modules");
    assert!(initial_de.sidebar_collapsed);
    assert_eq!(
        initial_de.config.active_section_for(initial_de.active_route.as_str()).map(|s| s.id.as_str()),
        Some("modules")
    );

    // Switching locale from English `/docs/modules/camera` -> `/docs/de/modules/camera` and
    // navigating to `/docs/de/sdks` and `/docs/de/api` keeps every section match intact.
    let mut switched = DocsAppState::new(
        mk_cfg(),
        site,
        Arc::new(PlaygroundRegistry::new()),
        DocsHostServices::new(),
        DocsRoute::new("/docs/modules/camera"),
        DocsViewport::desktop_default(),
    );
    assert!(!switched.sidebar_collapsed);
    switched.switch_locale("de");
    assert_eq!(switched.active_route.as_str(), "/docs/de/modules/camera");
    assert!(!switched.sidebar_collapsed);
    assert_eq!(
        switched.config.active_section_for(switched.active_route.as_str()).map(|s| s.id.as_str()),
        Some("modules")
    );

    switched.navigate(DocsRoute::new("/docs/de/modules"));
    assert!(switched.sidebar_collapsed);
    assert_eq!(
        switched.config.active_section_for(switched.active_route.as_str()).map(|s| s.id.as_str()),
        Some("modules")
    );

    switched.navigate(DocsRoute::new("/docs/de/sdks"));
    assert_eq!(
        switched.config.active_section_for(switched.active_route.as_str()).map(|s| s.id.as_str()),
        Some("sdks")
    );

    switched.navigate(DocsRoute::new("/docs/de/api"));
    assert_eq!(
        switched.config.active_section_for(switched.active_route.as_str()).map(|s| s.id.as_str()),
        Some("api")
    );
}
