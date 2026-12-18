use std::fs;
use std::path::Path;

use nativeview_assets::{
    AssetManifest, ASSET_MANIFEST_FILENAME,
};
use nativeview_hash::{hex_lower, sha256_bytes};
use nativeview_cli::manifest::{AssetDeliveryMode, AssetsSection};

use super::{
    collect_apk_asset_zip_entries, discover_app_assets, matches_bundle_include, stage_assets,
    AssetStageSpec, CDN_ASSETS_DIR,
};

fn seed_sample_assets(app_dir: &Path) {
    fs::create_dir_all(app_dir.join("assets/icons/nested")).unwrap();
    fs::create_dir_all(app_dir.join("assets/media")).unwrap();
    fs::write(app_dir.join("assets/logo.png"), b"logo-png-bytes").unwrap();
    fs::write(app_dir.join("assets/icons/home.svg"), b"<svg/>").unwrap();
    fs::write(app_dir.join("assets/icons/nested/star.svg"), b"<svg>star</svg>").unwrap();
    fs::write(app_dir.join("assets/media/hero.mp4"), b"hero-video-payload").unwrap();
}

#[test]
fn glob_matching_handles_single_star_double_star_and_question_mark() {
    let pats = vec![
        "logo.png".to_owned(),
        "icons/*".to_owned(),
        "fonts/**/*.ttf".to_owned(),
        "img?.png".to_owned(),
    ];
    assert!(matches_bundle_include("logo.png", &pats));
    assert!(matches_bundle_include("icons/home.svg", &pats));
    assert!(!matches_bundle_include("icons/nested/star.svg", &pats));
    assert!(matches_bundle_include("fonts/inter.ttf", &pats));
    assert!(matches_bundle_include("fonts/a/b/inter.ttf", &pats));
    assert!(matches_bundle_include("img1.png", &pats));
    assert!(!matches_bundle_include("img12.png", &pats));
    assert!(!matches_bundle_include("media/hero.mp4", &pats));

    // Segment-aware `**` regressions: `**` must match full path segments only.
    assert!(matches_bundle_include("logo.png", &["**/logo.png".to_owned()]));
    assert!(matches_bundle_include("icons/logo.png", &["**/logo.png".to_owned()]));
    assert!(!matches_bundle_include("icons/mylogo.png", &["**/logo.png".to_owned()]));
    assert!(matches_bundle_include("a/b", &["a/**/b".to_owned()]));
    assert!(matches_bundle_include("a/x/y/b", &["a/**/b".to_owned()]));
    assert!(!matches_bundle_include("a/xb", &["a/**/b".to_owned()]));

    // Unicode `?` matches a single multi-byte scalar value within one segment.
    assert!(matches_bundle_include("imgé.png", &["img?.png".to_owned()]));
    assert!(matches_bundle_include("img🎨.png", &["img?.png".to_owned()]));
    assert!(!matches_bundle_include("imgé1.png", &["img?.png".to_owned()]));
}

#[test]
fn stage_assets_bundle_hybrid_remote_and_stale_manifest_cleanup() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    let bundle_root = tmp.path().join("bundle");
    let out_dir = tmp.path().join("out");
    seed_sample_assets(&app_dir);

    // 1. Hybrid mode: logo.png & icons/* bundled, nested icon & hero.mp4 remote.
    let hybrid_cfg = AssetsSection {
        mode: AssetDeliveryMode::Hybrid,
        base_url: Some("https://cdn.example.com/assets".to_owned()),
        bundle_include: vec!["logo.png".to_owned(), "icons/*".to_owned()],
    };
    let report = stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &bundle_root,
        cdn_out_dir: &out_dir,
        assets: &hybrid_cfg,
        bundle_is_assets_dir: false,
    })
    .unwrap();

    assert_eq!(report.bundled_paths, vec!["icons/home.svg", "logo.png"]);
    assert_eq!(report.remote_paths, vec!["icons/nested/star.svg", "media/hero.mp4"]);
    assert!(bundle_root.join("assets/logo.png").is_file());
    assert!(bundle_root.join("assets/icons/home.svg").is_file());
    assert!(!bundle_root.join("assets/media/hero.mp4").exists());

    let hero_hex = hex_lower(&sha256_bytes(b"hero-video-payload"));
    let cdn_hero = out_dir.join(CDN_ASSETS_DIR).join(&hero_hex).join("media/hero.mp4");
    assert_eq!(fs::read(&cdn_hero).unwrap(), b"hero-video-payload");

    // Round-trip verify emitted binary assets.nvmanifest.
    let manifest_path = report.manifest_path.expect("manifest emitted");
    assert_eq!(manifest_path, bundle_root.join(ASSET_MANIFEST_FILENAME));
    let decoded = AssetManifest::decode(&fs::read(&manifest_path).unwrap()).unwrap();
    assert_eq!(decoded.base_url(), "https://cdn.example.com/assets");
    assert_eq!(decoded.len(), 4);
    assert!(decoded.lookup("logo.png").unwrap().unwrap().is_bundled());
    assert!(decoded.lookup("icons/home.svg").unwrap().unwrap().is_bundled());
    assert!(decoded.lookup("media/hero.mp4").unwrap().unwrap().is_remote());
    assert!(!decoded.lookup("media/hero.mp4").unwrap().unwrap().is_bundled());

    // 2. Switch back to bundle mode: copies all files locally and cleans up stale assets.nvmanifest.
    let bundle_report = stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &bundle_root,
        cdn_out_dir: &out_dir,
        assets: &AssetsSection::default(),
        bundle_is_assets_dir: false,
    })
    .unwrap();
    assert_eq!(bundle_report.bundled_paths.len(), 4);
    assert!(bundle_report.remote_paths.is_empty());
    assert_eq!(bundle_report.manifest_path, None);
    assert!(!bundle_root.join(ASSET_MANIFEST_FILENAME).exists());
    assert!(bundle_root.join("assets/media/hero.mp4").is_file());

    // 3. Remote mode on a fresh bundle: nothing bundled, everything in cdn-assets + manifest.
    let remote_bundle = tmp.path().join("remote_bundle");
    let remote_out = tmp.path().join("remote_out");
    let remote_cfg = AssetsSection {
        mode: AssetDeliveryMode::Remote,
        base_url: Some("https://cdn.example.com/v2".to_owned()),
        bundle_include: vec!["logo.png".to_owned()],
    };
    let remote_report = stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &remote_bundle,
        cdn_out_dir: &remote_out,
        assets: &remote_cfg,
        bundle_is_assets_dir: false,
    })
    .unwrap();
    assert!(remote_report.bundled_paths.is_empty());
    assert_eq!(remote_report.remote_paths.len(), 4);
    assert!(!remote_bundle.join("assets").exists());
    assert!(remote_bundle.join(ASSET_MANIFEST_FILENAME).is_file());
}

#[test]
fn stage_assets_android_apk_zip_entries_include_manifest_inside_assets_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    let apk_assets = tmp.path().join("apk_assets");
    let out_dir = tmp.path().join("out");
    seed_sample_assets(&app_dir);

    let hybrid_cfg = AssetsSection {
        mode: AssetDeliveryMode::Hybrid,
        base_url: Some("https://cdn.example.com/assets".to_owned()),
        bundle_include: vec!["logo.png".to_owned()],
    };
    stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &apk_assets,
        cdn_out_dir: &out_dir,
        assets: &hybrid_cfg,
        bundle_is_assets_dir: true,
    })
    .unwrap();

    let entries = collect_apk_asset_zip_entries(&apk_assets).unwrap();
    let names: Vec<&str> = entries.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, vec!["assets/assets.nvmanifest", "assets/logo.png"]);
}

#[cfg(unix)]
#[test]
fn discover_app_assets_rejects_escaping_symlink() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    fs::create_dir_all(app_dir.join("assets")).unwrap();
    let outside = tmp.path().join("secret.txt");
    fs::write(&outside, b"top-secret").unwrap();
    symlink(&outside, app_dir.join("assets/leak.txt")).unwrap();

    let err = discover_app_assets(&app_dir).unwrap_err();
    assert!(err.contains("escapes"), "unexpected error: {err}");
}

#[cfg(unix)]
#[test]
fn discover_app_assets_rejects_internal_directory_symlink_cycle() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    fs::create_dir_all(app_dir.join("assets/sub")).unwrap();
    fs::write(app_dir.join("assets/sub/ok.txt"), b"ok").unwrap();
    symlink("..", app_dir.join("assets/sub/loop")).unwrap();

    let err = discover_app_assets(&app_dir).unwrap_err();
    assert!(err.contains("cycle"), "unexpected error: {err}");
}

#[test]
fn stage_assets_cleans_stale_bundled_and_cdn_files_across_mode_switches() {
    let tmp = tempfile::tempdir().unwrap();
    let app_dir = tmp.path().join("app");
    let bundle_root = tmp.path().join("bundle");
    let out_dir = tmp.path().join("out");
    seed_sample_assets(&app_dir);

    // 1. Bundle mode: populates bundle/assets/*, no cdn-assets/.
    stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &bundle_root,
        cdn_out_dir: &out_dir,
        assets: &AssetsSection::default(),
        bundle_is_assets_dir: false,
    })
    .unwrap();
    assert!(bundle_root.join("assets/logo.png").is_file());
    assert!(!out_dir.join(CDN_ASSETS_DIR).exists());

    // 2. Switch to Remote mode: removes stale bundle/assets/ dir, emits cdn-assets/ + manifest.
    let remote_cfg = AssetsSection {
        mode: AssetDeliveryMode::Remote,
        base_url: Some("https://cdn.example.com/v1".to_owned()),
        bundle_include: Vec::new(),
    };
    stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &bundle_root,
        cdn_out_dir: &out_dir,
        assets: &remote_cfg,
        bundle_is_assets_dir: false,
    })
    .unwrap();
    assert!(!bundle_root.join("assets").exists(), "stale bundled assets/ dir must be removed");
    assert!(bundle_root.join(ASSET_MANIFEST_FILENAME).is_file());
    assert!(out_dir.join(CDN_ASSETS_DIR).is_dir());

    // 3. Switch back to Bundle mode: removes stale cdn-assets/ and assets.nvmanifest, restores assets/.
    stage_assets(&AssetStageSpec {
        manifest_dir: &app_dir,
        bundle_root: &bundle_root,
        cdn_out_dir: &out_dir,
        assets: &AssetsSection::default(),
        bundle_is_assets_dir: false,
    })
    .unwrap();
    assert!(bundle_root.join("assets/logo.png").is_file());
    assert!(!bundle_root.join(ASSET_MANIFEST_FILENAME).exists());
    assert!(!out_dir.join(CDN_ASSETS_DIR).exists(), "stale cdn-assets/ must be removed");
}
