use super::*;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::xcode_script::IosAppClipXcodeSpec;

const SAMPLE_INFO_PLIST: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>Demo</string>\n</dict>\n</plist>\n";
const SAMPLE_CLIP_PLIST: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>DemoClip</string>\n  <key>NSAppClip</key>\n  <dict/>\n</dict>\n</plist>\n";
const SAMPLE_CLIP_ENT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>com.apple.developer.parent-application-identifiers</key>\n  <array><string>A1B2C3D4E5.io.example.demo</string></array>\n</dict>\n</plist>\n";

#[test]
fn emits_valid_deterministic_ios_xcodeproj_with_rust_phase_and_embed_framework() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("nv-xcode-proj-test-{nanos}"));
    let frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned(), "Security".to_owned()];
    let link_flags = vec!["-liconv".to_owned()];
    let ent = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>com.apple.security.application-groups</key>\n  <array><string>group.io.nativeview.studio</string></array>\n</dict>\n</plist>\n";

    let spec = IosXcodeProjectSpec {
        out_dir: &dir,
        executable: "StudioApp",
        display_name: "Studio App",
        bundle_id: "io.github.nativeview.studio",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: Some("A1B2C3D4E5"),
        info_plist_xml: SAMPLE_INFO_PLIST,
        entitlements_xml: Some(ent),
        pair_only: false,
        static_app: false,
        frameworks: &frameworks,
        link_flags: &link_flags,
        extra_framework_bundles: &[],
        privacy_manifest_xml: Some(SAMPLE_INFO_PLIST),
        app_manifest_path: Path::new("/repo/examples/studio/Cargo.toml"),
        app_package_name: "nativeview-studio-workspace",
        app_lib_name: "nativeview_studio_workspace",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.github.nativeview.studio.nvapp",
        app: &Default::default(),
        app_clip: None,
        size_opt: false,
    };
    let out = emit_ios_xcode_project(&spec).expect("emit xcodeproj");
    assert!(out.pbxproj_path.is_file());
    assert!(out.scheme_path.is_file());
    assert!(out.main_m_path.is_file());
    assert!(out.entitlements_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(out.build_script_path.as_ref().is_some_and(|p| p.is_file()));

    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(pbx.contains("CODE_SIGN_STYLE = Automatic;"));
    assert!(pbx.contains("DEVELOPMENT_TEAM = \"A1B2C3D4E5\";"));
    assert!(pbx.contains("ENABLE_USER_SCRIPT_SANDBOXING = NO;"));
    assert!(pbx.contains("CodeSignOnCopy"));
    assert!(pbx.contains("NvApp.framework"));
    assert!(pbx.contains("[NV] Build Rust App"));
    assert!(pbx.contains("\"-framework\",\n\t\t\t\t\t\"UIKit\","));
    assert!(pbx.contains("\"-liconv\""));

    let script = fs::read_to_string(out.build_script_path.unwrap()).unwrap();
    assert!(script.contains("NV_SKIP_CARGO_PHASE"));
    assert!(script.contains("<string>io.github.nativeview.studio.nvapp</string>"));
    assert!(script.contains("@rpath/NvApp.framework/NvApp"));
    assert!(script.contains("STRIP_ARGS=\"-C debuginfo=2 -C strip=none\""));
    assert!(!script.contains("strip=debuginfo"));
    let dsym_pos = script.find("dsymutil \"$FW_DIR/NvApp\" -o \"$DSYM_OUT\"").expect("main dsymutil");
    let strip_pos = script.find("strip -x \"$FW_DIR/NvApp\"").expect("main strip");
    assert!(dsym_pos < strip_pos, "dsymutil must run before strip -x");
    assert!(script.contains("DWARF_DSYM_FOLDER_PATH"));
    assert!(script.contains("NvApp.framework.dSYM"));

    let (pbx2, _, _) = render_pbxproj(&spec);
    assert_eq!(pbx, pbx2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pair_only_xcodeproj_omits_rust_build_phase_and_nvapp_framework() {
    let spec = IosXcodeProjectSpec {
        out_dir: Path::new("/tmp/unused"),
        executable: "NvPairShell",
        display_name: "NV Pair Shell",
        bundle_id: "io.github.nativeview.pair",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: None,
        info_plist_xml: "",
        entitlements_xml: None,
        pair_only: true,
        static_app: false,
        frameworks: &["UIKit".to_owned()],
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "app",
        app_lib_name: "app",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.github.nativeview.pair.nvapp",
        app: &Default::default(),
        app_clip: None,
        size_opt: false,
    };
    let (pbx, _, clip_id) = render_pbxproj(&spec);
    assert!(clip_id.is_none());
    assert!(!pbx.contains("NvApp.framework"));
    assert!(!pbx.contains("[NV] Build Rust App"));
    assert!(pbx.contains("DEVELOPMENT_TEAM = \"\";"));
}

#[test]
fn embeds_updater_config_statically_and_rejects_standalone_dylibs_per_tn2435() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("nv-xcode-updater-test-{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(UPDATER_CONFIG_FILENAME), b"{\"enabled\":true}").unwrap();

    // With updater + OTA guest statically linked into `libnv_ios_host.a`, Xcode embeds
    // `nv_updater_config.json`, links system frameworks (`UIKit`, `Foundation`, `Security`),
    // and emits ZERO standalone `.dylib` references.
    let frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned(), "Security".to_owned()];
    let spec = IosXcodeProjectSpec {
        out_dir: &dir,
        executable: "StudioStatic",
        display_name: "Studio Static",
        bundle_id: "io.github.nativeview.studio",
        version: "1.2.3",
        build_number: None,
        min_ios: "17.0",
        team_id: Some("A1B2C3D4E5"),
        info_plist_xml: SAMPLE_INFO_PLIST,
        entitlements_xml: None,
        pair_only: false,
        static_app: true,
        frameworks: &frameworks,
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "studio",
        app_lib_name: "studio",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.github.nativeview.studio.nvapp",
        app: &Default::default(),
        app_clip: None,
        size_opt: false,
    };
    let out = emit_ios_xcode_project(&spec).expect("emit static xcodeproj with updater staging");
    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(pbx.contains("nv_updater_config.json in Resources"));
    assert!(pbx.contains("isa = PBXResourcesBuildPhase;"));
    assert!(pbx.contains("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_host.a"));
    assert!(pbx.contains("\"-framework\",\n\t\t\t\t\t\"Security\","));
    assert!(!pbx.contains("compiled.mach-o.dylib"));
    assert!(!pbx.contains(".dylib"));
    assert!(!pbx.contains("NvApp.framework"));

    // Staging any bare `.dylib` inside `Frameworks/` MUST fail closed per Apple TN2435!
    fs::create_dir_all(dir.join("Frameworks")).unwrap();
    fs::write(dir.join("Frameworks/libnativeview_updater.dylib"), b"macho-stub").unwrap();
    let err = emit_ios_xcode_project(&spec).unwrap_err();
    assert!(err.contains("TN2435") && err.contains("libnativeview_updater.dylib"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emits_valid_xcodeproj_with_embedded_app_clip_target_and_scheme() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("nv-xcode-clip-test-{nanos}"));
    let frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned()];
    let clip_features = vec!["native-clip".to_owned()];

    let spec = IosXcodeProjectSpec {
        out_dir: &dir,
        executable: "Demo",
        display_name: "Demo",
        bundle_id: "io.example.demo",
        version: "0.1.0",
        build_number: Some("42"),
        min_ios: "17.0",
        team_id: Some("A1B2C3D4E5"),
        info_plist_xml: SAMPLE_INFO_PLIST,
        entitlements_xml: None,
        pair_only: false,
        static_app: false,
        frameworks: &frameworks,
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "demo",
        app_lib_name: "demo",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.example.demo.nvapp",
        app: &Default::default(),
        app_clip: Some(IosAppClipXcodeSpec {
            executable: "DemoClip",
            display_name: "Demo",
            bundle_id: "io.example.demo.Clip",
            info_plist_xml: SAMPLE_CLIP_PLIST,
            entitlements_xml: SAMPLE_CLIP_ENT,
            invocation_url: Some("https://example.com/demo"),
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            no_default_features: true,
            features: &clip_features,
            profile: None,
            distinct_framework: true,
            framework_bundle_id: "io.example.demo.Clip.nvapp",
            host_lib_name: "libnv_ios_host.a",
            frameworks: &frameworks,
            link_flags: &[],
            extra_framework_bundles: &[],
            privacy_manifest_xml: None,
            assets_stage_rel_dir: None,
        }),
        size_opt: false,
    };
    let out = emit_ios_xcode_project(&spec).expect("emit clip xcodeproj");
    assert!(out.clip_info_plist_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(out.clip_entitlements_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(out.clip_build_script_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(out.clip_scheme_path.as_ref().is_some_and(|p| p.is_file()));

    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(pbx.contains("com.apple.product-type.application.on-demand-install-capable"));
    assert!(pbx.contains("$(CONTENTS_FOLDER_PATH)/AppClips"));
    assert!(pbx.contains("Embed App Clips"));
    assert!(pbx.contains("ClipFrameworks"));
    assert!(pbx.contains("SKIP_INSTALL = YES;"));
    assert!(pbx.contains("INFOPLIST_FILE = ClipInfo.plist;"));
    assert!(pbx.contains("CURRENT_PROJECT_VERSION = \"42\";"));
    assert!(pbx.contains("MARKETING_VERSION = \"0.1.0\";"));

    let clip_scheme = fs::read_to_string(out.clip_scheme_path.unwrap()).unwrap();
    assert!(clip_scheme.contains("_XCAppClipURL"));
    assert!(clip_scheme.contains("https://example.com/demo"));

    let clip_script = fs::read_to_string(out.clip_build_script_path.unwrap()).unwrap();
    assert!(clip_script.contains("--no-default-features"));
    assert!(clip_script.contains("--features 'native-clip'"));
    assert!(clip_script.contains("ClipFrameworks/NvApp.framework"));
    assert!(clip_script.contains("<key>CFBundleVersion</key>\n  <string>42</string>"));
    assert!(clip_script.contains("<key>CFBundleShortVersionString</key>\n  <string>0.1.0</string>"));
    assert!(clip_script.contains("-C debuginfo=2 -C strip=none -C opt-level=s"));
    assert!(!clip_script.contains("strip=symbols"));
    let dsym_pos = clip_script.find("dsymutil \"$FW_DIR/NvApp\" -o \"$DSYM_OUT\"").expect("clip dsymutil");
    let strip_pos = clip_script.find("strip -x \"$FW_DIR/NvApp\"").expect("clip strip");
    assert!(dsym_pos < strip_pos, "clip dsymutil must run before strip -x");
    assert!(clip_script.contains("DWARF_DSYM_FOLDER_PATH"));
    assert!(clip_script.contains("NvAppClip.framework.dSYM"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emits_clip_target_with_distinct_host_archive_and_custom_profile() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("nv-xcode-clip-opt-test-{nanos}"));
    let main_frameworks = vec!["UIKit".to_owned(), "AVFoundation".to_owned(), "Charts".to_owned()];
    let clip_frameworks = vec!["UIKit".to_owned(), "Foundation".to_owned()];
    let clip_link_flags = vec!["-lz".to_owned()];

    let spec = IosXcodeProjectSpec {
        out_dir: &dir,
        executable: "Demo",
        display_name: "Demo",
        bundle_id: "io.example.demo",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: Some("A1B2C3D4E5"),
        info_plist_xml: SAMPLE_INFO_PLIST,
        entitlements_xml: None,
        pair_only: false,
        static_app: false,
        frameworks: &main_frameworks,
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "demo",
        app_lib_name: "demo",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.example.demo.nvapp",
        app: &Default::default(),
        app_clip: Some(IosAppClipXcodeSpec {
            executable: "DemoClip",
            display_name: "Demo",
            bundle_id: "io.example.demo.Clip",
            info_plist_xml: SAMPLE_CLIP_PLIST,
            entitlements_xml: SAMPLE_CLIP_ENT,
            invocation_url: None,
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            no_default_features: false,
            features: &[],
            profile: Some("clip"),
            distinct_framework: true,
            framework_bundle_id: "io.example.demo.Clip.nvapp",
            host_lib_name: "libnv_ios_clip_host.a",
            frameworks: &clip_frameworks,
            link_flags: &clip_link_flags,
            extra_framework_bundles: &[],
            privacy_manifest_xml: Some(SAMPLE_CLIP_PLIST),
            assets_stage_rel_dir: None,
        }),
        size_opt: false,
    };
    let out = emit_ios_xcode_project(&spec).expect("emit clip opt xcodeproj");
    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(pbx.contains("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_host.a"));
    assert!(pbx.contains("$(PROJECT_DIR)/HostLibs/$(PLATFORM_NAME)/libnv_ios_clip_host.a"));
    assert!(pbx.contains("\"-lz\""));

    let clip_script = fs::read_to_string(out.clip_build_script_path.unwrap()).unwrap();
    assert!(clip_script.contains("HostLibs/$PLATFORM/libnv_ios_clip_host.a"));
    assert!(clip_script.contains("PROFILE='clip'"));
    assert!(clip_script.contains("CARGO_PROFILE_FLAG=\"--profile $PROFILE\""));
    assert!(clip_script.contains("STRIP_ARGS=\"-C debuginfo=2 -C strip=none\""));
    assert!(!clip_script.contains("-C opt-level=s"));
    let dsym_pos = clip_script.find("dsymutil \"$FW_DIR/NvApp\" -o \"$DSYM_OUT\"").expect("custom profile dsymutil");
    let strip_pos = clip_script.find("strip -x \"$FW_DIR/NvApp\"").expect("custom profile strip");
    assert!(dsym_pos < strip_pos, "custom profile dsymutil must run before strip -x");

    let mut size_spec = spec;
    size_spec.size_opt = true;
    size_spec.app_clip = None;
    let size_out = emit_ios_xcode_project(&size_spec).expect("emit size_opt xcodeproj");
    let size_script = fs::read_to_string(size_out.build_script_path.unwrap()).unwrap();
    assert!(size_script.contains("profile.nv-size.debug=2"));
    assert!(size_script.contains("profile.nv-size.strip=\\\"none\\\""));
    assert!(!size_script.contains("strip=\\\"symbols\\\""));
    assert!(size_script.contains("dsymutil \"$FW_DIR/NvApp\" -o \"$DSYM_OUT\""));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn emits_distinct_main_and_clip_asset_refs_when_clip_overrides_assets() {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("nv-xcode-clip-assets-test-{nanos}"));
    fs::create_dir_all(dir.join("assets")).unwrap();
    fs::write(dir.join("assets/logo.png"), b"main-logo").unwrap();
    let clip_stage = dir.join("clip-assets-stage");
    fs::create_dir_all(clip_stage.join("assets")).unwrap();
    fs::write(clip_stage.join("assets/logo.png"), b"clip-logo").unwrap();
    fs::write(clip_stage.join("assets.nvmanifest"), b"NVAM0001").unwrap();

    let frameworks = vec!["UIKit".to_owned()];
    let spec = IosXcodeProjectSpec {
        out_dir: &dir,
        executable: "Demo",
        display_name: "Demo",
        bundle_id: "io.example.demo",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: Some("A1B2C3D4E5"),
        info_plist_xml: "",
        entitlements_xml: None,
        pair_only: true,
        static_app: false,
        frameworks: &frameworks,
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "demo",
        app_lib_name: "demo",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.example.demo.nvapp",
        app: &Default::default(),
        app_clip: Some(IosAppClipXcodeSpec {
            executable: "DemoClip",
            display_name: "Demo",
            bundle_id: "io.example.demo.Clip",
            info_plist_xml: "",
            entitlements_xml: "",
            invocation_url: None,
            app_manifest_path: Path::new("/repo/Cargo.toml"),
            app_package_name: "demo",
            app_lib_name: "demo",
            no_default_features: false,
            features: &[],
            profile: None,
            distinct_framework: false,
            framework_bundle_id: "io.example.demo.Clip.nvapp",
            host_lib_name: "libnv_ios_host.a",
            frameworks: &frameworks,
            link_flags: &[],
            extra_framework_bundles: &[],
            privacy_manifest_xml: None,
            assets_stage_rel_dir: Some("clip-assets-stage"),
        }),
        size_opt: false,
    };
    let (pbx, _, _) = render_pbxproj(&spec);
    let main_assets_ref = pbx_id("fileref:assets:Demo");
    let clip_assets_ref = pbx_id("fileref:clip:assets:DemoClip");
    let clip_manifest_ref = pbx_id("fileref:clip:assets.nvmanifest:DemoClip");
    let main_assets_build = pbx_id("buildfile:resources:assets:Demo");
    let clip_assets_build = pbx_id("buildfile:clip:assets:DemoClip");
    let clip_manifest_build = pbx_id("buildfile:clip:assets.nvmanifest:DemoClip");

    assert_ne!(main_assets_ref, clip_assets_ref);
    assert!(pbx.contains("path = \"clip-assets-stage\";"));
    assert!(pbx.contains(&format!("{main_assets_build} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {main_assets_ref} /* assets */; }};")));
    assert!(pbx.contains(&format!("{clip_assets_build} /* assets in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_assets_ref} /* assets */; }};")));
    assert!(pbx.contains(&format!("{clip_manifest_build} /* assets.nvmanifest in Resources */ = {{isa = PBXBuildFile; fileRef = {clip_manifest_ref} /* assets.nvmanifest */; }};")));

    let _ = fs::remove_dir_all(&dir);
}
