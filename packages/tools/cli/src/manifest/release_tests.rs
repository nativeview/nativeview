//! Unit tests for `[package]`, `[updater]`, `[deploy]`, and `[android.updater]` manifest schemas
//! and Android Play compliance (`REQUEST_INSTALL_PACKAGES`).

use base64::Engine as _;

use super::{
    AndroidShell, AndroidUpdaterDistribution, DeployChannel, IosExportMethod, ManifestAppInfo,
    ManifestError, NvManifest, WebSwStrategy, WindowsInstallerScope, WindowsInstallerTool,
};

#[test]
fn parses_full_package_schema_across_all_platforms() {
    let m = NvManifest::parse_toml(
        r#"
[package]
artifact_name = "acme-studio"

[package.macos]
formats = ["app", "dmg", "pkg", "tar.zst", "DMG"]
universal = true
pkg_install_location = "/Applications"
pkg_scripts_dir = "packaging/macos/scripts"
pkg_identity_env = "NV_MACOS_PKG_IDENTITY"

[package.windows]
formats = ["msix", "appinstaller", "zip", "exe"]
appinstaller_uri = "https://updates.example.com/app.appinstaller"
appinstaller_msix_uri = "https://updates.example.com/app.msix"
appinstaller_hours_between_checks = 12
installer_tool = "nsis"
installer_scope = "per-machine"
license = "LICENSE.txt"

[package.linux]
formats = ["appimage", "deb", "rpm", "tar.zst"]
maintainer = "Acme Release Team <release@example.com>"
license = "MIT"
homepage = "https://example.com"
summary = "Fast cross-platform workspace"
depends_deb = ["libgtk-4-1", "libvulkan1"]
depends_rpm = ["gtk4", "vulkan-loader"]
section = "utils"

[package.android]
formats = ["apk", "aab"]

[package.ios]
formats = ["xcarchive", "ipa", "sim-zip", "app-clip"]
export_method = "ad-hoc"

[package.web]
formats = ["pwa", "extension", "sw-manifest", "tar.zst", "zip"]
sw_strategy = "network-first"
sw_cache_prefix = "acme-studio-v1"
"#,
    )
    .expect("full [package] parses");

    assert_eq!(m.package.artifact_name.as_deref(), Some("acme-studio"));
    assert_eq!(m.package.macos.formats, vec!["app", "dmg", "pkg", "tar.zst"]);
    assert!(m.package.macos.universal);
    assert_eq!(m.package.macos.pkg_install_location.as_deref(), Some("/Applications"));
    assert_eq!(m.package.macos.pkg_scripts_dir.as_deref(), Some("packaging/macos/scripts"));
    assert_eq!(m.package.macos.pkg_identity_env.as_deref(), Some("NV_MACOS_PKG_IDENTITY"));

    assert_eq!(m.package.windows.formats, vec!["msix", "appinstaller", "zip", "exe"]);
    assert_eq!(m.package.windows.appinstaller_hours_between_checks, Some(12));
    assert_eq!(m.package.windows.installer_tool, WindowsInstallerTool::Nsis);
    assert_eq!(m.package.windows.installer_scope, WindowsInstallerScope::PerMachine);
    assert_eq!(m.package.windows.license.as_deref(), Some("LICENSE.txt"));

    assert_eq!(m.package.linux.formats, vec!["appimage", "deb", "rpm", "tar.zst"]);
    assert_eq!(m.package.linux.depends_deb, vec!["libgtk-4-1", "libvulkan1"]);
    assert_eq!(m.package.linux.depends_rpm, vec!["gtk4", "vulkan-loader"]);
    assert_eq!(m.package.linux.section.as_deref(), Some("utils"));

    assert_eq!(m.package.android.formats, vec!["apk", "aab"]);
    assert_eq!(m.package.ios.formats, vec!["xcarchive", "ipa", "sim-zip", "app-clip"]);
    assert_eq!(m.package.ios.export_method, IosExportMethod::AdHoc);
    assert_eq!(m.package.web.formats, vec!["pwa", "extension", "sw-manifest", "tar.zst", "zip"]);
    assert_eq!(m.package.web.sw_strategy, WebSwStrategy::NetworkFirst);
    assert_eq!(m.package.web.sw_cache_prefix.as_deref(), Some("acme-studio-v1"));
}

#[test]
fn rejects_invalid_package_fields_and_raw_identities() {
    assert!(matches!(
        NvManifest::parse_toml("[package]\nunknown = true\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[package.macos]\npkg_identity_env = \"Developer ID Installer: Acme\"\n"),
        Err(ManifestError::InvalidField { field: "package.macos.pkg_identity_env", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[package.macos]\nformats = [\"msi\"]\n"),
        Err(ManifestError::InvalidField { field: "package.macos.formats", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[package.macos]\npkg_install_location = \"Applications/App\"\n"),
        Err(ManifestError::InvalidField { field: "package.macos.pkg_install_location", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[package.windows]\nappinstaller_hours_between_checks = 300\n"),
        Err(ManifestError::InvalidField {
            field: "package.windows.appinstaller_hours_between_checks",
            ..
        })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[package.web]\nsw_strategy = \"random\"\n"),
        Err(ManifestError::InvalidField { field: "package.web.sw_strategy", .. })
    ));
}

#[test]
fn parses_updater_ota_and_android_distribution() {
    let pubkey_a = base64::engine::general_purpose::STANDARD.encode([0x11u8; 32]);
    let pubkey_b = base64::engine::general_purpose::STANDARD.encode([0x22u8; 32]);
    let toml = format!(
        r#"
[updater]
enabled = true
pubkey = "{pubkey_a}"
pubkey_env = "NV_UPDATER_PUBKEY"
private_key_env = "NV_UPDATER_PRIVATE_KEY"
private_key_password_env = "NV_UPDATER_KEY_PASS"
endpoints = ["https://updates.example.com/{{{{channel}}}}/latest.json"]
channel = "beta"
delta = true
sparkle = true
sparkle_feed_url = "https://updates.example.com/appcast.xml"
appinstaller = true

[updater.pubkeys]
primary-2026 = "{pubkey_a}"
backup-2027 = "{pubkey_b}"

[updater.ota]
enabled = true
endpoints = ["https://updates.example.com/ota/{{{{channel}}}}/ota-manifest.json"]
channel = "canary"
max_boot_attempts = 3
include_assets = true
hot_swap = false

[android.updater]
distribution = "direct"
"#
    );
    let m = NvManifest::parse_toml(&toml).expect("valid updater manifest");
    assert!(m.updater.enabled);
    assert_eq!(m.updater.pubkey.as_deref(), Some(pubkey_a.as_str()));
    assert_eq!(m.updater.pubkeys.len(), 2);
    assert_eq!(m.updater.private_key_env.as_deref(), Some("NV_UPDATER_PRIVATE_KEY"));
    assert_eq!(m.updater.channel, "beta");
    assert!(m.updater.delta);
    assert!(m.updater.sparkle);
    assert!(m.updater.appinstaller);
    assert!(m.updater.ota.enabled);
    assert_eq!(m.updater.ota.channel.as_deref(), Some("canary"));
    assert_eq!(m.updater.ota.max_boot_attempts, 3);
    assert!(!m.updater.ota.hot_swap);
    assert_eq!(m.android.updater.distribution, AndroidUpdaterDistribution::Direct);
}

#[test]
fn rejects_invalid_updater_keys_env_vars_and_unknown_fields() {
    assert!(matches!(
        NvManifest::parse_toml("[updater]\nunknown = 1\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[updater]\npubkey = \"not-32-bytes\"\n"),
        Err(ManifestError::InvalidField { field: "updater.pubkey", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[updater]\nprivate_key_env = \"-----BEGIN PRIVATE KEY-----\"\n"),
        Err(ManifestError::InvalidField { field: "updater.private_key_env", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[updater.ota]\nmax_boot_attempts = 0\n"),
        Err(ManifestError::InvalidField { field: "updater.ota.max_boot_attempts", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[android.updater]\ndistribution = \"sideload\"\n"),
        Err(ManifestError::InvalidField { field: "android.updater.distribution", .. })
    ));
}

#[test]
fn android_play_mode_rejects_request_install_packages_and_direct_allows_it() {
    let info = ManifestAppInfo::new("demo-app", "1.0.0", "demo_app");

    // Default distribution is Play -> REQUEST_INSTALL_PACKAGES must hard-fail on emit!
    let default_play = NvManifest::parse_toml(
        r#"
[android]
permissions = ["android.permission.REQUEST_INSTALL_PACKAGES"]
"#,
    )
    .expect("parses before emit");
    assert_eq!(default_play.android.updater.distribution, AndroidUpdaterDistribution::Play);
    for shell in [AndroidShell::Compose, AndroidShell::View] {
        let err = default_play
            .emit_android_manifest_xml_for(&info, shell)
            .expect_err("play mode must reject REQUEST_INSTALL_PACKAGES");
        assert!(
            matches!(err, ManifestError::InvalidField { field: "android.permissions", .. }),
            "unexpected error: {err:?}"
        );
    }

    // Explicit distribution = "play" with bare permission token also rejected.
    let explicit_play = NvManifest::parse_toml(
        r#"
[android]
permissions = ["REQUEST_INSTALL_PACKAGES"]

[android.updater]
distribution = "play"
"#,
    )
    .expect("parses");
    assert!(explicit_play.emit_android_manifest_xml(&info).is_err());

    // Explicit distribution = "direct" permits REQUEST_INSTALL_PACKAGES.
    let direct = NvManifest::parse_toml(
        r#"
[android]
permissions = ["android.permission.REQUEST_INSTALL_PACKAGES"]

[android.updater]
distribution = "direct"
"#,
    )
    .expect("parses");
    let xml = direct.emit_android_manifest_xml(&info).expect("direct mode allows sideload");
    assert!(xml.contains("android.permission.REQUEST_INSTALL_PACKAGES"));
}

#[test]
fn parses_full_deploy_schema_with_env_only_credentials() {
    let m = NvManifest::parse_toml(
        r#"
[deploy]
channels = ["github", "s3", "apple", "google-play", "microsoft-store"]

[deploy.github]
repo = "acme-org/studio"
token_env = "GITHUB_TOKEN"
api_base_url_env = "GHES_API_URL"
draft = true
prerelease = true
generate_release_notes = false
tag_prefix = "rel-"

[deploy.s3]
bucket_env = "NV_S3_BUCKET"
endpoint_env = "NV_S3_ENDPOINT"
region_env = "NV_S3_REGION"
region = "auto"
prefix = "releases/studio"
access_key_id_env = "NV_S3_ACCESS_KEY_ID"
secret_access_key_env = "NV_S3_SECRET_ACCESS_KEY"
session_token_env = "NV_S3_SESSION_TOKEN"
path_style = true
cache_control_immutable = "public, max-age=31536000, immutable"
cache_control_manifest = "public, max-age=60"

[deploy.apple]
api_key_path_env = "ASC_API_KEY_PATH"
api_key_id_env = "ASC_API_KEY_ID"
api_issuer_env = "ASC_API_ISSUER"
testflight = true
submit_for_review = false
platforms = ["ios", "macos"]

[deploy.google_play]
service_account_json_env = "PLAY_SA_JSON"
track = "production"
rollout_fraction = 0.25
changes_not_sent_for_review = true
draft = false

[deploy.microsoft_store]
tenant_id_env = "MS_TENANT_ID"
client_id_env = "MS_CLIENT_ID"
client_secret_env = "MS_CLIENT_SECRET"
app_id_env = "MS_APP_ID"
flight_id_env = "MS_FLIGHT_ID"
commit = true
rollout_fraction = 0.5
"#,
    )
    .expect("full [deploy] parses");

    assert_eq!(
        m.deploy.channels,
        vec![
            DeployChannel::Github,
            DeployChannel::S3,
            DeployChannel::Apple,
            DeployChannel::GooglePlay,
            DeployChannel::MicrosoftStore,
        ]
    );
    let gh = m.deploy.github.as_ref().expect("github");
    assert_eq!(gh.repo.as_deref(), Some("acme-org/studio"));
    assert_eq!(gh.tag_prefix, "rel-");
    assert!(gh.draft && gh.prerelease && !gh.generate_release_notes);

    let s3 = m.deploy.s3.as_ref().expect("s3");
    assert_eq!(s3.endpoint_env.as_deref(), Some("NV_S3_ENDPOINT"));
    assert_eq!(s3.region.as_deref(), Some("auto"));
    assert!(s3.path_style);

    let apple = m.deploy.apple.as_ref().expect("apple");
    assert_eq!(apple.platforms, vec!["ios", "macos"]);
    assert!(apple.testflight && !apple.submit_for_review);

    let gp = m.deploy.google_play.as_ref().expect("google_play");
    assert_eq!(gp.track, "production");
    assert_eq!(gp.rollout_bps, Some(2500));
    assert_eq!(gp.rollout_fraction(), Some(0.25));

    let ms = m.deploy.microsoft_store.as_ref().expect("microsoft_store");
    assert_eq!(ms.rollout_bps, Some(5000));
    assert_eq!(ms.rollout_fraction(), Some(0.5));
}

#[test]
fn rejects_raw_secrets_personal_endpoints_and_bad_rollouts() {
    assert!(matches!(
        NvManifest::parse_toml("[deploy]\nunknown = 1\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[deploy.s3]\nendpoint_env = \"https://personal.r2.example.com\"\n"),
        Err(ManifestError::InvalidField { field: "deploy.s3.endpoint_env", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[deploy.s3]\nbucket = \"raw-bucket\"\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[deploy.google_play]\nrollout_fraction = 1.5\n"),
        Err(ManifestError::InvalidField { field: "deploy.google_play.rollout_fraction", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[deploy.google_play]\nrollout_fraction = 0.0\n"),
        Err(ManifestError::InvalidField { field: "deploy.google_play.rollout_fraction", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[deploy.apple]\nplatforms = [\"tvos\"]\n"),
        Err(ManifestError::InvalidField { field: "deploy.apple.platforms", .. })
    ));
}
