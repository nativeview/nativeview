use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nativeview_cli::manifest::{
    AndroidShell, AppSection, ManifestAppInfo, NvManifest, SplashHold, SplashSection,
};
use nativeview_image::cache::{decode_png, encode_rgba_png};

use super::android::compose::synthesize_compose_project;
use super::android::tools::{detect_android_jar, detect_android_sdk_root, detect_build_tools};
use super::apple::xcode_proj::{emit_ios_xcode_project, render_pbxproj};
use super::apple::xcode_script::IosXcodeProjectSpec;
use super::android::resources::{
    sync_android_resources, render_android_colors_xml, render_android_layer_xml,
    render_android_styles_v31_xml, render_android_styles_xml, ANDROID_DENSITIES,
};
#[cfg(target_os = "macos")]
use super::apple::assets::{compile_ios_xcassets, generate_ios_xcassets};
use super::apple::assets::stage_macos_resources;
use super::artwork::{Artwork, Image, ImageFormat, write_windows_logos};
use super::web_bundle::{stage_web_pwa_manifest, stage_web_splash};

const SAMPLE_RECT_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#1E40FF"/>
      <stop offset="100%" stop-color="#38BDF8"/>
    </linearGradient>
  </defs>
  <rect x="4" y="4" width="192" height="92" rx="16" fill="url(#g)" stroke="#FFFFFF" stroke-width="6"/>
  <circle cx="100" cy="50" r="26" fill="#FFFFFF" fill-opacity="0.9"/>
</svg>"##;

const SAMPLE_SQUARE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="0" y="0" width="100" height="100" fill="#1E40FF"/>
  <circle cx="50" cy="50" r="30" fill="#FFFFFF"/>
</svg>"##;

fn make_sample_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        pixels.extend_from_slice(&rgba);
    }
    encode_rgba_png(width, height, &pixels).expect("encode sample PNG")
}

fn non_transparent_pixels(png_bytes: &[u8]) -> usize {
    let decoded = decode_png(png_bytes).expect("decode rasterized PNG");
    decoded.rgba().as_chunks::<4>().0.iter().filter(|px| px[3] > 0).count()
}

#[test]
fn rasterizes_svg_and_png_deterministically_at_1x_2x_3x() {
    // 2:1 aspect ratio SVG at logical width 120 -> 120x60, 240x120, 360x180
    for (scale, expected_w, expected_h) in [(1.0_f32, 120, 60), (2.0, 240, 120), (3.0, 360, 180)] {
        let a = Image::decode(SAMPLE_RECT_SVG, ImageFormat::Svg).unwrap().splash(120, scale)
            .expect("rasterize SVG");
        let b = Image::decode(SAMPLE_RECT_SVG, ImageFormat::Svg).unwrap().splash(120, scale)
            .expect("rasterize SVG repeat");
        assert_eq!(a.width, expected_w);
        assert_eq!(a.height, expected_h);
        assert_eq!(a.bytes, b.bytes, "SVG rasterization must be byte-deterministic");
        let decoded = decode_png(&a.bytes).expect("valid PNG");
        assert_eq!((decoded.width(), decoded.height()), (expected_w, expected_h));
        assert!(non_transparent_pixels(&a.bytes) > ((expected_w * expected_h) as usize / 2));
    }

    // 4:2 PNG source scaled to logical width 100 -> 100x50, 200x100, 300x150
    let src_png = make_sample_png(80, 40, [0x22, 0xCC, 0x88, 0xFF]);
    for (scale, expected_w, expected_h) in [(1.0_f32, 100, 50), (2.0, 200, 100), (3.0, 300, 150)] {
        let a = Image::decode(&src_png, ImageFormat::Png).unwrap().splash(100, scale)
            .expect("rasterize PNG");
        let b = Image::decode(&src_png, ImageFormat::Png).unwrap().splash(100, scale)
            .expect("rasterize PNG repeat");
        assert_eq!((a.width, a.height), (expected_w, expected_h));
        assert_eq!(a.bytes, b.bytes, "PNG scaling must be byte-deterministic");
        let decoded = decode_png(&a.bytes).expect("valid PNG");
        assert_eq!((decoded.width(), decoded.height()), (expected_w, expected_h));
        // Center pixel matches source color.
        let center_idx = (((expected_h / 2) * expected_w + (expected_w / 2)) * 4) as usize;
        assert_eq!(&decoded.rgba()[center_idx..center_idx + 4], &[0x22, 0xCC, 0x88, 0xFF]);
    }
}

#[test]
fn android_adaptive_splash_icon_pads_inside_circular_safe_zone() {
    for &(qual, scale) in ANDROID_DENSITIES {
        let out = Image::decode(SAMPLE_SQUARE_SVG, ImageFormat::Svg).unwrap().android_splash(120, scale)
            .expect("rasterize android splash icon");
        let expected_side = (288.0 * scale).round() as u32;
        assert_eq!((out.width, out.height), (expected_side, expected_side), "density {qual}");
        let decoded = decode_png(&out.bytes).expect("decode android PNG");
        let rgba = decoded.rgba();

        // Top-left corner (0,0) must be transparent (outside safe circle).
        assert_eq!(rgba[3], 0, "corner must be transparent at {qual}");
        // Center pixel must be opaque white from the inner circle.
        let c = (((expected_side / 2) * expected_side + (expected_side / 2)) * 4) as usize;
        assert_eq!(rgba[c + 3], 255, "center pixel must be opaque at {qual}");

        // Every non-transparent pixel must lie inside the central 2/3 circular safe zone.
        let half = (expected_side as f32) * 0.5;
        let max_safe_r = (expected_side as f32) / 3.0 + 1.5; // +1.5px AA tolerance
        for y in 0..expected_side {
            for x in 0..expected_side {
                let alpha = rgba[((y * expected_side + x) * 4 + 3) as usize];
                if alpha > 0 {
                    let dx = (x as f32 + 0.5) - half;
                    let dy = (y as f32 + 0.5) - half;
                    let dist = dx.hypot(dy);
                    assert!(
                        dist <= max_safe_r,
                        "pixel ({x},{y}) alpha={alpha} at {qual} escaped circular safe zone (dist={dist:.1} > {max_safe_r:.1})"
                    );
                }
            }
        }
    }
}

#[test]
fn generates_android_res_xml_and_compose_sync_prunes_stale_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let assets = dir.path().join("assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("mark.svg"), SAMPLE_SQUARE_SVG).unwrap();
    fs::write(assets.join("mark-dark.png"), make_sample_png(64, 64, [255, 255, 255, 255])).unwrap();

    let colors_xml = render_android_colors_xml("#1E40FF");
    assert!(colors_xml.contains("<color name=\"nv_splash_bg\">#1E40FF</color>"));
    let styles_xml = render_android_styles_xml();
    assert!(styles_xml.contains("name=\"Theme.NvSplash\""));
    assert!(styles_xml.contains("@drawable/nv_splash_layer"));
    let v31_xml = render_android_styles_v31_xml(true);
    assert!(v31_xml.contains("android:windowSplashScreenBackground"));
    assert!(v31_xml.contains("android:windowSplashScreenAnimatedIcon"));
    assert!(!render_android_styles_v31_xml(false).contains("windowSplashScreenAnimatedIcon"));
    assert!(render_android_layer_xml(true).contains("@drawable/nv_splash_icon"));
    assert!(!render_android_layer_xml(false).contains("nv_splash_icon"));

    let manifest = NvManifest::parse_toml(
        r##"
[app]
name = "Splash Compose"
id = "io.github.nativeview.splashcompose"

[app.splash]
background = "#1E40FF"
dark_background = "#0F172A"
image = "assets/mark.svg"
dark_image = "assets/mark-dark.png"
image_width = 120
hold = "manual"
"##,
    )
    .unwrap();
    let info = ManifestAppInfo::new("splash-compose", "0.1.0", "splash_compose");
    let proj_dir = dir.path().join("compose-proj");
    // The app lives in a temporary folder; the Android pack comes from this repository.
    let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let proj = synthesize_compose_project(
        &proj_dir,
        dir.path(),
        &sdk,
        dir.path(),
        &manifest,
        &info,
        &[],
    )
    .expect("synthesize compose project with splash");

    // Compose settings.gradle.kts must includeBuild nativeview-splash-android so standard-android resolves.
    let settings_kts = fs::read_to_string(&proj.settings_gradle).expect("read settings.gradle.kts");
    assert!(
        settings_kts.contains("packages/modules/splash/android")
            && settings_kts.contains("nativeview-splash-android"),
        "Compose settings.gradle.kts missing nativeview-splash-android:\n{settings_kts}"
    );

    let res = proj.project_dir.join("src/main/res");
    assert!(res.join("values/colors.xml").is_file());
    assert!(res.join("values-night/colors.xml").is_file());
    assert!(res.join("values/styles.xml").is_file());
    assert!(res.join("values-v31/styles.xml").is_file());
    assert!(res.join("drawable/nv_splash_layer.xml").is_file());
    for &(qual, _) in ANDROID_DENSITIES {
        assert!(res.join(format!("drawable-{qual}/nv_splash_icon.png")).is_file());
        assert!(res.join(format!("drawable-night-{qual}/nv_splash_icon.png")).is_file());
    }

    // Removing [app.splash] cleans all generated splash resources cleanly.
    let plain = NvManifest::parse_toml("[app]\nid = \"io.github.nativeview.splashcompose\"\n").unwrap();
    synthesize_compose_project(&proj_dir, dir.path(), &sdk, dir.path(), &plain, &info, &[])
        .expect("re-synthesize without splash");
    assert!(!res.join("values/colors.xml").exists());
    assert!(!res.join("values-night/colors.xml").exists());
    assert!(!res.join("drawable-xhdpi/nv_splash_icon.png").exists());
}

#[test]
fn writes_windows_logos_from_splash_or_plain_squares() {
    use nativeview_cli::manifest::WINDOWS_LOGOS;
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("logo.svg"), SAMPLE_RECT_SVG).unwrap();
    let splash = SplashSection {
        background: "#1E40FF".into(),
        dark_background: None,
        image: Some("logo.svg".into()),
        dark_image: None,
        image_width: 120,
        hold: SplashHold::FirstFrame,
    };
    let logo = |out: &std::path::Path, rel: &str| {
        decode_png(&fs::read(out.join(rel.replace('\\', "/"))).expect("logo written")).expect("valid PNG")
    };

    let with_image = dir.path().join("with-image");
    let mut app = AppSection { splash: Some(splash), ..Default::default() };
    write_windows_logos(dir.path(), &app, &with_image).expect("logos");
    for (rel, side) in WINDOWS_LOGOS {
        let png = logo(&with_image, rel);
        assert_eq!((png.width(), png.height()), (*side, *side), "{rel}");
        let px = png.rgba().as_chunks::<4>().0;
        assert_eq!(px[0], [0x1E, 0x40, 0xFF, 255], "corner shows the splash background");
        assert!(px.iter().any(|p| *p != px[0]), "{rel} draws the image");
    }

    let plain = dir.path().join("plain");
    app.splash.as_mut().unwrap().image = None;
    write_windows_logos(dir.path(), &app, &plain).expect("logos");
    let png = logo(&plain, WINDOWS_LOGOS[0].0);
    assert!(png.rgba().as_chunks::<4>().0.iter().all(|p| *p == [0x1E, 0x40, 0xFF, 255]));

    let bare = dir.path().join("bare");
    write_windows_logos(dir.path(), &AppSection::default(), &bare).expect("logos");
    assert_eq!(non_transparent_pixels(&fs::read(bare.join("Assets/StoreLogo.png")).unwrap()), 0);
}

#[test]
fn stages_macos_resources_and_web_splash_assets_and_xcode_resources_phase() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("branding")).unwrap();
    fs::write(dir.path().join("branding/logo.svg"), SAMPLE_RECT_SVG).unwrap();
    fs::write(
        dir.path().join("branding/logo-dark.png"),
        make_sample_png(120, 60, [240, 240, 255, 255]),
    )
    .unwrap();

    let splash = SplashSection {
        background: "#1E40FF".into(),
        dark_background: Some("#0F172A".into()),
        image: Some("branding/logo.svg".into()),
        dark_image: Some("branding/logo-dark.png".into()),
        image_width: 120,
        hold: SplashHold::FirstFrame,
    };

    // macOS Contents/Resources/
    let res_dir = dir.path().join("App.app/Contents/Resources");
    let app = AppSection { splash: Some(splash.clone()), ..Default::default() };
    let mut artwork = Artwork::new(dir.path());
    stage_macos_resources(&mut artwork, &app, &res_dir).expect("stage macos resources");
    let img_1x = decode_png(&fs::read(res_dir.join("NvSplashImage.png")).unwrap()).unwrap();
    let img_2x = decode_png(&fs::read(res_dir.join("NvSplashImage@2x.png")).unwrap()).unwrap();
    assert_eq!((img_1x.width(), img_1x.height()), (120, 60));
    assert_eq!((img_2x.width(), img_2x.height()), (240, 120));
    assert!(res_dir.join("NvSplashImageDark.png").is_file());
    assert!(res_dir.join("NvSplashImageDark@2x.png").is_file());
    let mut h1 = Vec::new();
    artwork.append_stamp(&app, &mut h1).unwrap();
    assert!(!h1.is_empty());

    // Web staging copies non-assets/ splash images under assets/ and injects index.html.
    let web_stage = dir.path().join("web-stage");
    fs::create_dir_all(&web_stage).unwrap();
    fs::write(
        web_stage.join("index.html"),
        "<!doctype html><html><head><title>App</title></head><body><main></main></body></html>",
    )
    .unwrap();
    stage_web_splash(&mut artwork, &web_stage, "index.html", &splash).expect("stage web splash");
    assert!(web_stage.join("assets/branding/logo.svg").is_file());
    assert!(web_stage.join("assets/branding/logo-dark.png").is_file());
    let staged_html = fs::read_to_string(web_stage.join("index.html")).unwrap();
    assert!(staged_html.contains("id=\"nv-splash\""));
    assert!(staged_html.contains("src=\"assets/branding/logo.svg\""));
    assert!(staged_html.contains("srcset=\"assets/branding/logo-dark.png\""));

    // Web PWA manifest emission & <link rel="manifest"> injection.
    let pwa_manifest = NvManifest::parse_toml(
        r##"
[app]
name = "Splash PWA"
[app.splash]
background = "#1E40FF"
"##,
    )
    .unwrap();
    let pwa_info = ManifestAppInfo::new("splash-pwa", "0.1.0", "splash_pwa");
    stage_web_pwa_manifest(&web_stage, "index.html", &pwa_manifest, &pwa_info)
        .expect("stage web PWA manifest");
    let emitted_manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(web_stage.join("manifest.webmanifest")).unwrap())
            .unwrap();
    assert_eq!(emitted_manifest["background_color"], "#1E40FF");
    assert_eq!(emitted_manifest["theme_color"], "#1E40FF");
    let linked_html = fs::read_to_string(web_stage.join("index.html")).unwrap();
    assert!(linked_html.contains("<link rel=\"manifest\" href=\"manifest.webmanifest\">"));

    // Declarative [app.splash] automatically adds "splash" to AppContext.host_modules (sorted & deduped).
    let mut ctx = crate::cargo_env::AppContext {
        manifest_path: dir.path().join("Cargo.toml"),
        manifest_dir: dir.path().to_path_buf(),
        workspace_root: dir.path().to_path_buf(),
        target_directory: dir.path().join("target"),
        package_id: "demo@0.1.0".into(),
        package_name: "demo".into(),
        package_version: "0.1.0".into(),
        lib_name: "demo".into(),
        has_rlib: false,
        has_web_feature: true,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        has_lockfile: true,
        host_modules: vec!["webview".into(), "camera".into()],
        module_permissions: Vec::new(),
        path_deps: Vec::new(), library_roots: Vec::new(),
    };
    ctx.apply_manifest_host_modules(&NvManifest::default());
    assert_eq!(ctx.host_modules, vec!["webview", "camera"]);
    ctx.apply_manifest_host_modules(&pwa_manifest);
    assert_eq!(ctx.host_modules, vec!["camera", "splash", "webview"]);
    ctx.apply_manifest_host_modules(&pwa_manifest);
    assert_eq!(ctx.host_modules, vec!["camera", "splash", "webview"]);

    // Xcode pbxproj includes Assets.xcassets in PBXResourcesBuildPhase and passes plutil -lint.
    let xcode_dir = dir.path().join("xcode");
    let info_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict><key>CFBundleExecutable</key><string>SplashApp</string></dict>\n</plist>\n";
    let spec = IosXcodeProjectSpec {
        out_dir: &xcode_dir,
        executable: "SplashApp",
        display_name: "Splash App",
        bundle_id: "io.github.nativeview.splashapp",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: None,
        info_plist_xml: info_plist,
        entitlements_xml: None,
        pair_only: true,
        static_app: false,
        frameworks: &["UIKit".to_owned()],
        link_flags: &[],
        app_manifest_path: &dir.path().join("Cargo.toml"),
        app_package_name: "splash-app",
        app_lib_name: "splash_app",
        cargo_target_dir: dir.path(),
        framework_bundle_id: "io.github.nativeview.splashapp.nvapp",
        app: &app,
        app_clip: None,
        size_opt: false,
    };
    let out = emit_ios_xcode_project(&spec).expect("emit xcodeproj with Assets.xcassets");
    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(pbx.contains("folder.assetcatalog"));
    assert!(pbx.contains("PBXResourcesBuildPhase"));
    assert!(pbx.contains("Assets.xcassets in Resources"));
    assert_eq!(pbx, render_pbxproj(&spec).0);
    assert!(!pbx.contains("ASSETCATALOG_COMPILER_APPICON_NAME"));
    let icon_only = AppSection { icon: Some("branding/logo.svg".into()), ..Default::default() };
    let icon_spec = IosXcodeProjectSpec { app: &icon_only, ..spec.clone() };
    emit_ios_xcode_project(&icon_spec).unwrap();
    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert_eq!(pbx.matches("ASSETCATALOG_COMPILER_APPICON_NAME = AppIcon;").count(), 2);
    assert_eq!(pbx.matches("isa = PBXResourcesBuildPhase;").count(), 1);
    let catalog = xcode_dir.join("Assets.xcassets");
    let icon_set = catalog.join("AppIcon.appiconset");
    let set: serde_json::Value = serde_json::from_slice(&fs::read(icon_set.join("Contents.json")).unwrap()).unwrap();
    let image = &set["images"][0];
    assert_eq!(image["size"], "1024x1024");
    assert_eq!(image["idiom"], "universal");
    assert_eq!(image["platform"], "ios");
    let png = fs::read(icon_set.join(image["filename"].as_str().unwrap())).unwrap();
    assert_eq!(png[25], 2, "iOS marketing icon must be RGB without alpha");
    let decoded = decode_png(&png).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (1024, 1024));
    assert_eq!(&decoded.rgba()[..4], &[255; 4], "white padding around wide artwork");
    assert!(!catalog.join("NvSplashImage.imageset").exists());
    emit_ios_xcode_project(&spec).unwrap();
    assert!(!icon_set.exists());
    assert!(catalog.join("NvSplashImage.imageset").exists());
    emit_ios_xcode_project(&IosXcodeProjectSpec { app: &AppSection::default(), ..spec }).unwrap();
    assert!(!catalog.exists());
    assert!(!fs::read_to_string(&out.pbxproj_path).unwrap().contains("Assets.xcassets"));
}

#[cfg(target_os = "macos")]
#[test]
fn live_actool_compiles_ios_xcassets_to_assets_car() {
    let has_actool = Command::new("xcrun")
        .args(["--find", "actool"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_actool {
        eprintln!("skipping live actool test: `xcrun --find actool` unavailable");
        return;
    }

    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("assets")).unwrap();
    fs::write(dir.path().join("assets/light.svg"), SAMPLE_RECT_SVG).unwrap();
    fs::write(
        dir.path().join("assets/dark.png"),
        make_sample_png(120, 60, [255, 255, 255, 255]),
    )
    .unwrap();

    // Test 3 variants live through actool: full (light+dark), color-only, and standalone dark_image.
    let cases = [
        (
            "full",
            SplashSection {
                background: "#1E40FF".into(),
                dark_background: Some("#0F172A".into()),
                image: Some("assets/light.svg".into()),
                dark_image: Some("assets/dark.png".into()),
                image_width: 120,
                hold: SplashHold::FirstFrame,
            },
        ),
        (
            "color_only",
            SplashSection {
                background: "#112233".into(),
                dark_background: None,
                image: None,
                dark_image: None,
                image_width: 120,
                hold: SplashHold::Manual,
            },
        ),
        (
            "dark_image_only",
            SplashSection {
                background: "#0B1120".into(),
                dark_background: Some("#020617".into()),
                image: None,
                dark_image: Some("assets/dark.png".into()),
                image_width: 96,
                hold: SplashHold::FirstFrame,
            },
        ),
    ];

    for (label, splash) in cases {
        let xcassets = dir.path().join(format!("{label}.xcassets"));
        let app_dir = dir.path().join(format!("{label}.app"));
        fs::create_dir_all(&app_dir).unwrap();
        generate_ios_xcassets(dir.path(), &AppSection { splash: Some(splash), ..Default::default() }, &xcassets)
            .unwrap_or_else(|e| panic!("generate_ios_xcassets ({label}) failed: {e}"));
        let car = compile_ios_xcassets(&xcassets, &app_dir, "iphonesimulator", "17.0")
            .unwrap_or_else(|e| panic!("actool compile ({label}) failed: {e}"));
        let meta = fs::metadata(&car).expect("Assets.car metadata");
        assert!(meta.len() > 0, "Assets.car for {label} must be non-empty");
    }

    // End-to-end iOS Simulator .app packaging with [app.splash] produces signed Assets.car + Info.plist.
    let manifest = NvManifest::parse_toml(
        r##"
[app]
name = "Splash Sim"
id = "io.github.nativeview.splashsim"
executable = "SplashSim"

[app.splash]
background = "#1E40FF"
dark_background = "#0F172A"
image = "assets/light.svg"
dark_image = "assets/dark.png"
image_width = 120
hold = "manual"
"##,
    )
    .unwrap();
    let info = ManifestAppInfo::new("splash-sim", "0.1.0", "splash_sim");
    let signing = crate::build::signing::apple::ResolvedAppleSigning {
        platform: crate::build::signing::apple::ApplePlatform::IosSim,
        mode: crate::build::signing::apple::ResolvedAppleMode::Adhoc,
        team_id: None,
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    };
    let out_dir = dir.path().join("sim-out");
    let bundle = crate::build::apple::ios_bundle::package_ios_sim_app_bundle(
        &out_dir,
        dir.path(),
        &manifest,
        &info,
        std::path::Path::new("/usr/bin/true"),
        None,
        &signing,
        false,
        false,
        None,
    )
    .expect("package_ios_sim_app_bundle with [app.splash]");
    assert!(bundle.app_bundle.join("Assets.car").is_file(), "Assets.car must be compiled into .app");
    let plist = fs::read_to_string(&bundle.plist_path).unwrap();
    assert!(plist.contains("<key>UIColorName</key>\n    <string>NvSplashBackground</string>"));
    assert!(plist.contains("<key>UIImageName</key>\n    <string>NvSplashImage</string>"));
    assert!(plist.contains("<key>NvSplashHold</key>\n  <string>manual</string>"));
}

#[test]
fn live_aapt2_links_launcher_icons_and_splash_resources() {
    let Ok(sdk_root) = detect_android_sdk_root() else {
        eprintln!("skipping live aapt2 test: Android SDK not configured");
        return;
    };
    let (Ok(bt), Ok(android_jar)) = (detect_build_tools(&sdk_root), detect_android_jar(&sdk_root)) else {
        eprintln!("skipping live aapt2 test: build-tools or android.jar missing");
        return;
    };

    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("assets")).unwrap();
    fs::write(dir.path().join("assets/light.svg"), SAMPLE_SQUARE_SVG).unwrap();
    fs::write(
        dir.path().join("assets/dark.png"),
        make_sample_png(64, 64, [240, 240, 255, 255]),
    )
    .unwrap();

    let info = ManifestAppInfo::new("nv-splash-android", "0.1.0", "nv_splash_android");
    let cases = [
        (
            "full",
            r##"
[app]
name = "Splash Android"
id = "io.github.nativeview.splashandroid"
icon = "assets/dark.png"

[app.splash]
background = "#1E40FF"
dark_background = "#0F172A"
image = "assets/light.svg"
dark_image = "assets/dark.png"
image_width = 120
hold = "manual"
"##,
        ),
        (
            "icon_only",
            "[app]\nid = 'io.github.nativeview.icononly'\nicon = 'assets/light.svg'",
        ),
        (
            "color_only",
            r##"
[app]
name = "Splash Color"
id = "io.github.nativeview.splashcolor"

[app.splash]
background = "#112233"
"##,
        ),
        (
            "dark_image_only",
            r##"
[app]
name = "Splash Dark"
id = "io.github.nativeview.splashdark"

[app.splash]
background = "#0F172A"
dark_image = "assets/dark.png"
"##,
        ),
    ];

    for (label, toml) in cases {
        let manifest = NvManifest::parse_toml(toml).unwrap();
        let case_dir = dir.path().join(label);
        let res_dir = case_dir.join("res");
        fs::create_dir_all(&case_dir).unwrap();
        sync_android_resources(dir.path(), &manifest.app, &res_dir)
            .unwrap_or_else(|e| panic!("sync_android_resources ({label}) failed: {e}"));

        let manifest_path = case_dir.join("AndroidManifest.xml");
        fs::write(
            &manifest_path,
            manifest
                .emit_android_manifest_xml_for(&info, AndroidShell::View)
                .expect("android manifest"),
        )
        .unwrap();

        let compiled_zip = case_dir.join("compiled_res.zip");
        let compile_out = Command::new(&bt.aapt2)
            .args(["compile", "--dir"])
            .arg(&res_dir)
            .arg("-o")
            .arg(&compiled_zip)
            .output()
            .expect("invoke aapt2 compile");
        assert!(
            compile_out.status.success(),
            "aapt2 compile ({label}) failed:\n{}{}",
            String::from_utf8_lossy(&compile_out.stdout),
            String::from_utf8_lossy(&compile_out.stderr),
        );

        let out_apk: PathBuf = case_dir.join("out.apk");
        let link_out = Command::new(&bt.aapt2)
            .arg("link")
            .arg("-I")
            .arg(&android_jar)
            .arg("--manifest")
            .arg(&manifest_path)
            .args(["--min-sdk-version", "24", "--target-sdk-version", "35", "-o"])
            .arg(&out_apk)
            .arg(&compiled_zip)
            .output()
            .expect("invoke aapt2 link");
        assert!(
            link_out.status.success(),
            "aapt2 link ({label}) failed:\n{}{}",
            String::from_utf8_lossy(&link_out.stdout),
            String::from_utf8_lossy(&link_out.stderr),
        );
        let dump = Command::new(&bt.aapt2)
            .args(["dump", "badging"]).arg(&out_apk).output().unwrap();
        assert!(dump.status.success(), "{label}: {}", String::from_utf8_lossy(&dump.stderr));
        let badging = String::from_utf8(dump.stdout).unwrap();
        let icons: Vec<_> = badging.lines().filter(|l| l.starts_with("application-icon-")).collect();
        if manifest.app.icon.is_some() {
            for dpi in [160, 240, 320, 480, 640] {
                assert!(icons.iter().any(|l| l.starts_with(&format!("application-icon-{dpi}:"))
                    && l.ends_with("/nv_launcher.png'")), "{label}: {badging}");
            }
        } else {
            assert!(icons.is_empty(), "{label}: {badging}");
        }
    }
}
