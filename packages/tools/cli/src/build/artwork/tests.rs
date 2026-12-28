use std::fs;

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WINDOWS_LOGOS, WindowsArch};
use nativeview_image::cache::{decode_png, encode_rgba_png};

use super::{Artwork, linux_icon_png, write_windows_logos};

const WIDE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 4">
<rect width="8" height="4" fill="#204060"/></svg>"##;

#[test]
fn desktop_logos_prefer_the_icon_and_fit_without_stretching() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("50% blue.SVG"), WIDE).unwrap();
    let manifest = NvManifest::parse_toml(
        r##"
[app]
icon = "50% blue.SVG"
[app.splash]
background = "#FACED0"
image = "other.png"
"##,
    )
    .unwrap();
    let info = ManifestAppInfo::new("probe", "1.0.0", "probe");
    let xml = manifest.emit_windows_appxmanifest(&info, "probe.exe", WindowsArch::X64);
    write_windows_logos(root, &manifest.app, root).unwrap();

    let check = |png: &[u8], side| {
        let image = decode_png(png).unwrap();
        assert_eq!((image.width(), image.height()), (side, side));
        let pixels = image.rgba().as_chunks::<4>().0;
        let edge = (side * (side / 2)) as usize;
        assert_eq!(pixels[edge], [32, 64, 96, 255]);
        assert_eq!(pixels[edge - 1], [32, 64, 96, 255]);
        assert_eq!(pixels[(side * (side / 8)) as usize][3], 0);
        assert_eq!(pixels[(side * (side * 7 / 8)) as usize][3], 0);
    };
    for &(path, side) in WINDOWS_LOGOS {
        assert!(xml.contains(path));
        check(&fs::read(root.join(path.replace('\\', "/"))).unwrap(), side);
    }
    check(&linux_icon_png(root, &manifest.app).unwrap(), 256);
}

#[test]
fn cached_artwork_uses_one_snapshot_for_icon_and_splash() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut artwork = Artwork::new(root);
    let file = root.join("tall.pNg");
    fs::write(
        &file,
        encode_rgba_png(4, 8, &[20, 40, 60, 128].repeat(32)).unwrap(),
    )
    .unwrap();
    let first = artwork.image("tall.pNg").unwrap();
    let png = decode_png(&first.icon(64).unwrap()).unwrap();
    let pixels = png.rgba().as_chunks::<4>().0;
    assert_eq!(pixels[32 * 64][3], 0);
    assert_eq!(pixels[32 * 64 + 32], [20, 40, 60, 128]);
    fs::remove_file(file).unwrap();
    let splash = artwork.image("tall.pNg").unwrap().splash(64, 1.0).unwrap();
    assert_eq!((splash.width, splash.height), (64, 128));
    assert_eq!(artwork.files.len(), 1);
    assert!(Artwork::new(root).image("tall.pNg").is_err());
}

#[test]
fn app_artwork_rejects_missing_invalid_or_external_inputs() {
    for invalid in [
        "../escape.svg",
        "/abs.png",
        "C:/bad.png",
        "a\\b.svg",
        "mark.jpg",
        "mark.svg?1",
        "",
    ] {
        let err = NvManifest::parse_toml(&format!("[app]\nicon = {invalid:?}")).unwrap_err();
        assert!(err.to_string().contains("app.icon"), "{err}");
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut artwork = Artwork::new(root);
    for rel in ["missing.svg", "bad.svg", "bad.png", "external.svg"] {
        if rel == "external.svg" {
            fs::write(
                root.join(rel),
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
<image href="../escape.png" width="10" height="10"/></svg>"#,
            )
            .unwrap();
        } else if rel != "missing.svg" {
            fs::write(root.join(rel), b"invalid").unwrap();
        }
        let err = artwork.image(rel).err().expect("broken artwork must fail");
        assert!(err.contains(rel), "{err}");
        if rel == "external.svg" {
            assert!(err.contains("external image"), "{err}");
        }
    }
}

#[cfg(unix)]
#[test]
fn artwork_symlinks_must_stay_inside_the_app() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    fs::create_dir(&root).unwrap();
    fs::write(dir.path().join("outside.svg"), WIDE).unwrap();
    fs::write(root.join("inside.svg"), WIDE).unwrap();
    symlink("../outside.svg", root.join("escape.svg")).unwrap();
    symlink("inside.svg", root.join("safe.svg")).unwrap();
    symlink("..", root.join("link")).unwrap();
    let mut artwork = Artwork::new(&root);
    artwork.image("safe.svg").unwrap();
    for rel in ["escape.svg", "link/outside.svg", "../outside.svg"] {
        let err = artwork.image(rel).err().expect("escaped the app");
        assert!(err.contains("traversal"), "{err}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_dev_cache_tracks_icon_contents_and_signed_resources() {
    use crate::build::apple::macos_bundle::{package_or_reuse_macos_dev_bundle, run_checked};
    use crate::build::host_cache::HostShell;
    use std::path::Path;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("out");
    let icon = root.join("icon.svg");
    fs::write(&icon, WIDE).unwrap();
    let info = ManifestAppInfo::new("probe", "1.0.0", "probe");
    let app = NvManifest::parse_toml("[app]\nexecutable = 'Probe'\nicon = 'icon.svg'").unwrap();
    let try_package = |manifest: &NvManifest| {
        package_or_reuse_macos_dev_bundle(
            &out,
            root,
            manifest,
            &info,
            HostShell::Skia,
            Path::new("/usr/bin/true"),
        )
    };
    let package = |manifest| try_package(manifest).unwrap().1;
    assert!(!package(&app));
    let bundle = out.join("Probe.app");
    let contents = bundle.join("Contents");
    let plist = fs::read_to_string(contents.join("Info.plist")).unwrap();
    assert!(plist.contains("<key>CFBundleIconFile</key>\n  <string>AppIcon.icns</string>"));
    let file = contents.join("Resources/AppIcon.icns");
    let original = fs::read(&file).unwrap();
    assert!(original.starts_with(b"icns"));
    assert!(!contents.join("Resources/AppIcon.iconset").exists());
    let unpack = root.join("Probe.iconset");
    run_checked(
        "iconutil",
        &[
            "-c".into(),
            "iconset".into(),
            "-o".into(),
            unpack.display().to_string(),
            file.display().to_string(),
        ],
    )
    .unwrap();
    for (name, side) in [("icon_16x16.png", 16), ("icon_512x512@2x.png", 1024)] {
        let image = decode_png(&fs::read(unpack.join(name)).unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (side, side));
        let pixels = image.rgba().as_chunks::<4>().0;
        assert_eq!(pixels[0][3], 0);
        assert_eq!(
            pixels[(side * side / 2 + side / 2) as usize],
            [32, 64, 96, 255]
        );
    }
    assert!(package(&app));
    fs::write(&icon, WIDE.replace("#204060", "#008040")).unwrap();
    assert!(!package(&app));
    assert_ne!(original, fs::read(&file).unwrap());
    assert!(package(&app));
    fs::remove_file(&file).unwrap();
    assert!(!package(&app));
    run_checked(
        "codesign",
        &[
            "--verify".into(),
            "--deep".into(),
            "--strict".into(),
            bundle.display().to_string(),
        ],
    )
    .unwrap();
    let plain = NvManifest::parse_toml("[app]\nexecutable = 'Probe'").unwrap();
    assert!(!package(&plain));
    assert!(!file.exists());
    assert!(package(&plain));
    fs::write(&icon, b"broken svg").unwrap();
    assert!(try_package(&app).is_err());
    assert!(!out.join(".bundle-stamp").exists());
    assert!(
        !package(&plain),
        "a failed rebuild left a reusable unsigned package"
    );
    assert!(
        !fs::read_to_string(contents.join("Info.plist"))
            .unwrap()
            .contains("CFBundleIcon")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn signed_simulator_icon_matches_actool_plist_with_and_without_splash() {
    use crate::build::apple::ios_bundle::package_ios_sim_app_bundle;
    use crate::build::signing::apple::{ApplePlatform, ResolvedAppleMode, ResolvedAppleSigning};
    use std::path::Path;
    use std::process::Command;

    if !Command::new("xcrun")
        .args(["--find", "actool"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        nativeview_test_support::skip("actool", "iOS artwork packaging skipped because actool is unavailable");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let out = root.join("A Developer's Build");
    let info = ManifestAppInfo::new("probe", "1.0.0", "probe");
    fs::write(root.join("icon.svg"), WIDE).unwrap();
    let signing = ResolvedAppleSigning {
        platform: ApplePlatform::IosSim,
        mode: ResolvedAppleMode::Adhoc,
        team_id: None,
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    };
    for splash in [
        "",
        "[app.splash]\nbackground = '#1E40FF'\nimage = 'icon.svg'",
    ] {
        let app = NvManifest::parse_toml(&format!("[app]\nicon = 'icon.svg'\n{splash}")).unwrap();
        let bundle = package_ios_sim_app_bundle(
            &out,
            root,
            &app,
            &info,
            Path::new("/usr/bin/true"),
            None,
            &signing,
            false,
            false,
            None,
        )
        .unwrap();
        let plist = Command::new("plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(&bundle.plist_path)
            .output()
            .unwrap();
        assert!(plist.status.success());
        let meta: serde_json::Value = serde_json::from_slice(&plist.stdout).unwrap();
        assert_eq!(meta["CFBundleIdentifier"], app.resolved_id(&info));
        assert_eq!(
            meta["UILaunchScreen"]["UIImageName"].as_str(),
            (!splash.is_empty()).then_some("NvSplashImage")
        );
        let bundle = &bundle.app_bundle;
        assert!(bundle.join("Assets.car").is_file());
        assert!(!bundle.join(".nv-actool-partial.plist").exists());
        assert!(!bundle.join("Assets.xcassets").exists());
        let filenames: Vec<_> = fs::read_dir(bundle)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        for key in ["CFBundleIcons", "CFBundleIcons~ipad"] {
            let primary = &meta[key]["CFBundlePrimaryIcon"];
            assert_eq!(primary["CFBundleIconName"], "AppIcon", "{meta}");
            for name in primary["CFBundleIconFiles"].as_array().unwrap() {
                let stem = name.as_str().unwrap();
                assert!(
                    filenames
                        .iter()
                        .any(|f| f.starts_with(stem) && f.ends_with(".png")),
                    "{stem}: {filenames:?}"
                );
            }
        }
        assert!(
            Command::new("codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(bundle)
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn view_and_compose_share_launcher_resources_and_prune_removed_icons() {
    use crate::build::android::compose::synthesize_compose_project;
    use nativeview_cli::manifest::AndroidShell;
    use std::time::UNIX_EPOCH;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let project = root.join("compose");
    let info = ManifestAppInfo::new("probe", "1.0.0", "probe");
    let icon = root.join("icon.png");
    let write = |rgba: [u8; 4]| {
        fs::write(&icon, encode_rgba_png(8, 8, &rgba.repeat(64)).unwrap()).unwrap();
    };
    write([30, 75, 120, 255]);
    let sdk = crate::cargo_env::find_workspace_root();
    let build = |manifest: &NvManifest| {
        synthesize_compose_project(&project, root, &sdk, root, manifest, &info, &[]).unwrap()
    };
    let app = NvManifest::parse_toml("[app]\nid = 'org.test.probe'\nicon = 'icon.png'").unwrap();
    let proj = build(&app);
    let res = project.join("src/main/res");
    assert!(!res.join("values/styles.xml").exists());
    for xml in [
        app.emit_android_manifest_xml_for(&info, AndroidShell::View).expect("android manifest"),
        fs::read_to_string(&proj.manifest_xml).unwrap(),
    ] {
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let node = doc
            .descendants()
            .find(|n| n.has_tag_name("application"))
            .unwrap();
        let ns = "http://schemas.android.com/apk/res/android";
        assert_eq!(node.attribute((ns, "icon")), Some("@mipmap/nv_launcher"));
        assert!(!xml.contains("Theme.NvSplash"));
    }

    let path = |qual| res.join(format!("mipmap-{qual}/nv_launcher.png"));
    for (qual, side) in [
        ("mdpi", 48),
        ("hdpi", 72),
        ("xhdpi", 96),
        ("xxhdpi", 144),
        ("xxxhdpi", 192),
    ] {
        let image = decode_png(&fs::read(path(qual)).unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), (side, side));
        let mid = (side * side / 2 + side / 2) as usize;
        assert_eq!(image.rgba().as_chunks::<4>().0[mid], [30, 75, 120, 255]);
    }
    let file = path("mdpi");
    let sentinel = file.with_file_name("other.png");
    fs::write(&sentinel, b"untouched").unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(UNIX_EPOCH)
        .unwrap();
    let mtime = || fs::metadata(&file).unwrap().modified().unwrap();
    let before = mtime();
    build(&app);
    assert_eq!(mtime(), before, "unchanged Gradle input was rewritten");

    write([220, 130, 10, 255]);
    let mut both = app.clone();
    both.app.splash =
        NvManifest::parse_toml("[app.splash]\nbackground = '#010203'\nimage = 'icon.png'")
            .unwrap()
            .app
            .splash;
    build(&both);
    let center = decode_png(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        center.rgba().as_chunks::<4>().0[24 * 48 + 24],
        [220, 130, 10, 255]
    );
    assert!(res.join("drawable-mdpi/nv_splash_icon.png").is_file());
    both.app.icon = None;
    build(&both);
    assert!(
        !fs::read_to_string(&proj.manifest_xml)
            .unwrap()
            .contains("android:icon")
    );
    for qual in ["mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"] {
        assert!(!path(qual).exists());
    }
    assert!(res.join("drawable-mdpi/nv_splash_icon.png").is_file());
    assert_eq!(fs::read(sentinel).unwrap(), b"untouched");
}

#[test]
fn web_manifests_resolve_to_png_files_without_a_splash() {
    use crate::build::web_bundle::{stage_web_icons, stage_web_pwa_manifest};
    use nativeview_cli::manifest::WebSection;
    use serde_json::Value;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let pwa = root.join("pwa");
    let ext = root.join("extension");
    fs::create_dir_all(pwa.join("pages")).unwrap();
    fs::create_dir(&ext).unwrap();
    fs::write(root.join("logo.svg"), WIDE).unwrap();
    fs::write(
        pwa.join("pages/main.html"),
        "<html><head></head><body></body></html>",
    )
    .unwrap();
    let app = NvManifest::parse_toml(
        "[app]\nicon = 'logo.svg'\n[web]\nindex = 'pages/main.html'\n[web.extension]",
    )
    .unwrap();
    let info = ManifestAppInfo::new("probe", "1.0.0", "probe");
    let mut artwork = Artwork::new(root);
    let source = artwork.image(app.app.icon.as_deref().unwrap()).unwrap();
    stage_web_icons(&pwa, source, &WebSection::PWA_ICON_SIZES).unwrap();
    stage_web_pwa_manifest(&pwa, &app.web.index, &app, &info).unwrap();
    let html = fs::read_to_string(pwa.join(&app.web.index)).unwrap();
    assert!(html.contains("href=\"../manifest.webmanifest\""));
    assert!(!html.contains("nv-splash"));
    let web: Value =
        serde_json::from_slice(&fs::read(pwa.join("manifest.webmanifest")).unwrap()).unwrap();
    let icons = web["icons"].as_array().unwrap();
    assert_eq!(icons.len(), 2);
    assert!(web.get("background_color").is_none());
    for (item, side) in icons.iter().zip([192, 512]) {
        assert_eq!(item["sizes"], format!("{side}x{side}"));
        assert_eq!(item["type"], "image/png");
        let png = decode_png(&fs::read(pwa.join(item["src"].as_str().unwrap())).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (side, side));
    }
    stage_web_icons(&ext, source, &WebSection::EXTENSION_ICON_SIZES).unwrap();
    let mv3: Value = serde_json::from_str(&app.emit_web_mv3_manifest_json(&info).unwrap()).unwrap();
    assert_eq!(mv3["icons"], mv3["action"]["default_icon"]);
    for side in [16, 32, 48, 128] {
        let path = ext.join(mv3["icons"][side.to_string()].as_str().unwrap());
        let png = decode_png(&fs::read(path).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (side, side));
    }
    let collision = ext.join(WebSection::icon_filename(16));
    fs::write(&collision, b"authored file").unwrap();
    assert!(stage_web_icons(&ext, source, &WebSection::EXTENSION_ICON_SIZES).is_err());
    assert_eq!(fs::read(&collision).unwrap(), b"authored file");
    let plain = NvManifest::parse_toml("[web.extension]").unwrap();
    for json in [
        plain.emit_web_pwa_manifest_json(&info),
        plain.emit_web_mv3_manifest_json(&info),
    ] {
        let manifest: Value = serde_json::from_str(&json.unwrap()).unwrap();
        assert!(manifest.get("icons").is_none());
    }
}

#[test]
fn inherited_manifest_owns_artwork_until_the_leaf_declares_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let leaf = root.join("cdylib");
    fs::create_dir(&leaf).unwrap();
    let manifest =
        "[app]\nicon = 'mark.svg'\n[app.splash]\nbackground = '#112233'\nimage = 'mark.svg'";
    fs::write(root.join("nativeview.toml"), manifest).unwrap();
    fs::write(root.join("mark.svg"), WIDE).unwrap();
    fs::write(leaf.join("mark.svg"), "bad").unwrap();
    let inherited = NvManifest::load_for_dir(&leaf).unwrap();
    let bytes = linux_icon_png(&leaf, &inherited.app).unwrap();
    assert_eq!(decode_png(&bytes).unwrap().width(), 256);
    let mut stamp = Vec::new();
    let mut artwork = Artwork::new(&leaf);
    artwork.append_stamp(&inherited.app, &mut stamp).unwrap();
    assert_eq!(artwork.files.len(), 1);
    fs::write(leaf.join("nativeview.toml"), manifest).unwrap();
    let local = NvManifest::load_for_dir(&leaf).unwrap();
    assert!(
        linux_icon_png(&leaf, &local.app)
            .unwrap_err()
            .contains("mark.svg")
    );
    fs::remove_file(leaf.join("mark.svg")).unwrap();
    assert!(
        linux_icon_png(&leaf, &local.app)
            .unwrap_err()
            .contains("not found")
    );
    fs::remove_file(leaf.join("nativeview.toml")).unwrap();
    fs::remove_file(root.join("nativeview.toml")).unwrap();
    assert_eq!(NvManifest::app_dir_for(&leaf), leaf);
}

#[test]
fn xcode_validates_all_images_before_replacing_a_working_catalog() {
    use crate::build::apple::assets::generate_ios_xcassets;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let catalog = root.join("Assets.xcassets");
    let manifest = NvManifest::parse_toml(
        "[app]\nicon = 'icon.svg'\n[app.splash]\nbackground = '#112233'\ndark_image = 'dark.svg'",
    ).unwrap();
    fs::write(root.join("icon.svg"), WIDE).unwrap();
    fs::write(root.join("dark.svg"), WIDE).unwrap();
    generate_ios_xcassets(root, &manifest.app, &catalog).unwrap();
    let icon = catalog.join("AppIcon.appiconset/AppIcon.png");
    let splash = catalog.join("NvSplashImage.imageset/splash-dark@3x.png");
    let expected_icon = fs::read(&icon).unwrap();
    let expected_splash = fs::read(&splash).unwrap();
    for bad in ["icon.svg", "dark.svg"] {
        fs::write(root.join(bad), "bad image").unwrap();
        assert!(generate_ios_xcassets(root, &manifest.app, &catalog).is_err());
        assert_eq!(fs::read(&icon).unwrap(), expected_icon);
        assert_eq!(fs::read(&splash).unwrap(), expected_splash);
        fs::write(root.join(bad), WIDE).unwrap();
    }
}

#[test]
fn xcode_regeneration_preserves_a_foreign_icon_set() {
    use crate::build::apple::assets::generate_ios_xcassets;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let catalog = root.join("Assets.xcassets");
    let icon_set = catalog.join("AppIcon.appiconset");
    fs::create_dir_all(&icon_set).unwrap();
    fs::write(icon_set.join("authored.png"), b"keep").unwrap();
    let app = NvManifest::parse_toml("[app]\nicon = 'mark.svg'").unwrap();
    fs::write(root.join("mark.svg"), WIDE).unwrap();
    assert!(generate_ios_xcassets(root, &app.app, &catalog).is_err());
    let splash = NvManifest::parse_toml("[app.splash]\nbackground = '#112233'").unwrap();
    generate_ios_xcassets(root, &splash.app, &catalog).unwrap();
    generate_ios_xcassets(root, &Default::default(), &catalog).unwrap();
    assert_eq!(fs::read(icon_set.join("authored.png")).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn cached_resource_outputs_do_not_follow_links() {
    use crate::build::android::resources::sync_android_resources;
    use crate::build::apple::assets::generate_ios_xcassets;
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let foreign = root.join("foreign");
    fs::create_dir(&foreign).unwrap();
    let app = NvManifest::parse_toml("[app]\nicon = 'mark.svg'").unwrap();
    fs::write(root.join("mark.svg"), WIDE).unwrap();
    for dir in ["Assets", "mipmap-mdpi", "Assets.xcassets"] {
        symlink(&foreign, root.join(dir)).unwrap();
    }
    assert!(write_windows_logos(root, &app.app, root).is_err());
    assert!(sync_android_resources(root, &app.app, root).is_err());
    assert!(generate_ios_xcassets(root, &app.app, &root.join("Assets.xcassets")).is_err());
    assert_eq!(fs::read_dir(foreign).unwrap().count(), 0);
}
