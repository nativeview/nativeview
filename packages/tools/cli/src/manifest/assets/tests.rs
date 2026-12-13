use crate::manifest::{AssetDeliveryMode, ManifestError, NvManifest};

#[test]
fn assets_defaults_to_bundle_mode() {
    let manifest = NvManifest::parse_toml("[app]\nname = \"Demo\"\n").unwrap();
    assert_eq!(manifest.assets.mode, AssetDeliveryMode::Bundle);
    assert_eq!(manifest.assets.base_url, None);
    assert!(manifest.assets.bundle_include.is_empty());
    assert_eq!(manifest.resolved_assets(false), manifest.assets);
    assert_eq!(manifest.resolved_assets(true), manifest.assets);
}

#[test]
fn assets_hybrid_and_remote_parse_and_normalize_base_url() {
    let manifest = NvManifest::parse_toml(
        r#"
[assets]
mode = "hybrid"
base_url = "https://cdn.example.com/assets/"
bundle_include = ["icons/*", "logo.png", "icons/*"]
"#,
    )
    .unwrap();
    assert_eq!(manifest.assets.mode, AssetDeliveryMode::Hybrid);
    assert_eq!(
        manifest.assets.base_url.as_deref(),
        Some("https://cdn.example.com/assets")
    );
    assert_eq!(manifest.assets.bundle_include, vec!["icons/*", "logo.png"]);

    let dev_remote = NvManifest::parse_toml(
        r#"
[assets]
mode = "remote"
base_url = "http://127.0.0.1:8080/assets/"
"#,
    )
    .unwrap();
    assert_eq!(dev_remote.assets.mode, AssetDeliveryMode::Remote);
    assert_eq!(
        dev_remote.assets.base_url.as_deref(),
        Some("http://127.0.0.1:8080/assets")
    );

    let dev_localhost = NvManifest::parse_toml(
        r#"
[assets]
mode = "remote"
base_url = "http://localhost:3000/static"
"#,
    )
    .unwrap();
    assert_eq!(
        dev_localhost.assets.base_url.as_deref(),
        Some("http://localhost:3000/static")
    );
}

#[test]
fn assets_rejects_missing_base_url_insecure_http_and_bad_globs() {
    let err = NvManifest::parse_toml("[assets]\nmode = \"remote\"\n").unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "assets.base_url", .. }
    ));

    let err = NvManifest::parse_toml(
        "[assets]\nmode = \"hybrid\"\nbase_url = \"http://cdn.example.com/assets\"\n",
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "assets.base_url", .. }
    ));

    let err = NvManifest::parse_toml("[assets]\nmode = \"streaming\"\n").unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "assets.mode", .. }
    ));

    let err = NvManifest::parse_toml(
        "[assets]\nmode = \"bundle\"\nbundle_include = [\"../secret.png\"]\n",
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "assets.bundle_include", .. }
    ));

    let err = NvManifest::parse_toml(
        "[assets]\nmode = \"bundle\"\nbundle_include = [\"/abs.png\"]\n",
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "assets.bundle_include", .. }
    ));
}

#[test]
fn app_clip_assets_overlay_inherits_and_overrides() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
id = "org.nativeview.demo"

[assets]
mode = "bundle"
base_url = "https://cdn.example.com/assets"
bundle_include = ["icons/*"]

[apple.app_clip.assets]
mode = "hybrid"
bundle_include = ["logo.png"]
"#,
    )
    .unwrap();

    // Main app stays in bundle mode.
    let main_assets = manifest.resolved_assets(false);
    assert_eq!(main_assets.mode, AssetDeliveryMode::Bundle);
    assert_eq!(main_assets.bundle_include, vec!["icons/*"]);

    // App Clip inherits base_url from [assets] and overrides mode + bundle_include.
    let clip_assets = manifest.resolved_assets(true);
    assert_eq!(clip_assets.mode, AssetDeliveryMode::Hybrid);
    assert_eq!(
        clip_assets.base_url.as_deref(),
        Some("https://cdn.example.com/assets")
    );
    assert_eq!(clip_assets.bundle_include, vec!["logo.png"]);

    // App Clip remote mode without any base_url (neither parent nor overlay) is rejected.
    let err = NvManifest::parse_toml(
        r#"
[apple.app_clip.assets]
mode = "remote"
"#,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        ManifestError::InvalidField { field: "apple.app_clip.assets.base_url", .. }
    ));
}
