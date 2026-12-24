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
