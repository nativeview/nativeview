//! Unit tests for thin `web-pkg`, `rn-pkg`, `nitro-ui-pkg` builders, dynamic iOS `.framework`
//! XCFramework commands, `nv build --kit rn|nitro-ui`, platform selection, safety guards, and
//! generated manifest validity (`package.json`, `.podspec`, `Package.swift`, `build.gradle`, `nitro.json`).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;
use nativeview_codegen::{IosFrameworkPlistMeta, emit_ios_framework_info_plist};
use serde_json::{Value, json};

use super::manifests::{
    emit_android_library_manifest_xml, emit_apple_export_anchor_h, emit_apple_export_anchor_m,
    emit_nitro_android_build_gradle, emit_nitro_package_swift, emit_nitro_pkg_index_ts,
    emit_nitro_pkg_package_json, emit_rn_android_build_gradle, emit_rn_pkg_index_ts,
    emit_rn_pkg_package_json, emit_rn_podspec, emit_web_pkg_index_ts, emit_web_pkg_package_json,
    emit_web_pkg_tsconfig_json,
};
use super::{AndroidAbi, ExportContext, ExportPlatformSelection, prepare_clean_out_dir};
use crate::build::pipeline::{
    AppBuildOptions, AppRunOptions, BuildTarget, run_build_command, run_run_command,
};
use crate::cargo_env::{self, AppSelector, resolve_app_and_sdk};

#[test]
fn platform_selection_defaults_and_parsing() {
    let mac_dbg = ExportPlatformSelection::parse(None, "macos", false).unwrap();
    assert!(mac_dbg.ios_sim);
    assert!(!mac_dbg.ios_device);
    assert_eq!(mac_dbg.android_abis, vec![AndroidAbi::Arm64V8a]);
    assert!(!mac_dbg.explicit);

    let mac_rel = ExportPlatformSelection::parse(None, "macos", true).unwrap();
    assert!(mac_rel.ios_sim);
    assert!(mac_rel.ios_device);
    assert_eq!(mac_rel.android_abis, vec![AndroidAbi::Arm64V8a, AndroidAbi::X86_64]);

    let linux_dbg = ExportPlatformSelection::parse(None, "linux", false).unwrap();
    assert!(!linux_dbg.ios_sim);
    assert!(!linux_dbg.ios_device);
    assert_eq!(linux_dbg.android_abis, vec![AndroidAbi::Arm64V8a]);

    let custom =
        ExportPlatformSelection::parse(Some("ios-sim,android-x86_64"), "macos", false).unwrap();
    assert!(custom.ios_sim);
    assert!(!custom.ios_device);
    assert_eq!(custom.android_abis, vec![AndroidAbi::X86_64]);
    assert!(custom.explicit);

    let none = ExportPlatformSelection::parse(Some("none"), "macos", true).unwrap();
    assert!(!none.has_ios());
    assert!(none.android_abis.is_empty());

    assert!(ExportPlatformSelection::parse(Some("bogus-abi"), "macos", false).is_err());
}

#[test]
fn dry_run_plans_and_manifest_validity_for_embed_card() {
    let root = cargo_env::find_workspace_root();
    let card_dir = root.join("examples/embed-card");

    let web_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("web-pkg".into()),
            shell: None,
            kit: None,
            platforms: None,
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("web-pkg dry-run");
    assert!(web_plan.contains("Export Package Plan (web-pkg)"));
    assert!(web_plan.contains("@nativeview/embed-card@0.1.0"));
    assert!(web_plan.contains("@nativeview/web (peerDependency)"));
    assert!(web_plan.contains("views:    EmbedCard"));
    assert!(web_plan.contains("/pkg/embed_card_web.js, embed_card_web_bg.wasm, .d.ts"));
    assert!(!web_plan.contains("vendor/nv-host"), "web-pkg must not vendor host-ts");

    let rn_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("rn-pkg".into()),
            shell: None,
            kit: None,
            platforms: Some("ios-sim,android-arm64".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("rn-pkg dry-run");
    assert!(rn_plan.contains("rn-pkg (React Native Fabric, peer @nativeview/rn"));
    assert!(rn_plan.contains("src/<Name>NativeComponent.ts"));
    assert!(rn_plan.contains("NvEmbedCard.podspec (depends on NativeViewReactNative)"));
    assert!(!rn_plan.contains("NvExportAnchor"), "rn-pkg must not emit dead NvExportAnchor");
    assert!(rn_plan.contains("--crate-type cdylib"));
    assert!(rn_plan.contains("-Wl,-install_name,@rpath/NvEmbedCardCore.framework/NvEmbedCardCore"));
    assert!(rn_plan.contains("NvEmbedCardCore.xcframework"));
    assert!(rn_plan.contains("libembed_card.so"));
    assert!(!rn_plan.contains("libnv_android_shell.so,libembed_card.so"));
    assert!(!rn_plan.contains("xcf-bridge"), "must use dynamic .framework, not staticlib bridge");

    let nitro_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("nitro-ui-pkg".into()),
            shell: None,
            kit: None,
            platforms: Some("ios,android".into()),
            release: true,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("nitro-ui-pkg dry-run");
    assert!(nitro_plan.contains("nitro-ui-pkg (margelo/nitro-ui bare, peer @nativeview/nitro-ui"));
    assert!(nitro_plan.contains("Package.swift (depends on ../app-nativeviewhost)"));
    assert!(nitro_plan.contains("nitro.json (environment: bare)"));
    assert!(nitro_plan.contains("android/src/main/java/com/margelo/nitro/"));
    assert!(!nitro_plan.contains("CMakeLists.txt"));
    assert!(nitro_plan.contains("aarch64-apple-ios-sim"));
    assert!(nitro_plan.contains("x86_64-apple-ios"));
    assert!(nitro_plan.contains("aarch64-apple-ios"));
    assert!(nitro_plan.contains("strip=debuginfo"), "release mobile cdylib builds must strip debuginfo");

    // Reject `nv run` on export package targets and `--platforms` on `web-pkg`.
    let run_err = run_run_command(
        AppRunOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("web-pkg".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: false,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .expect_err("nv run must reject web-pkg");
    assert!(run_err.contains("use `nv build --target web-pkg`"));

    let plat_err = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("web-pkg".into()),
            shell: None,
            kit: None,
            platforms: Some("ios-sim".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect_err("--platforms must be rejected on web-pkg");
    assert!(plat_err.contains("--platforms is only supported"));

    // Verify all generated manifest contents against live `examples/embed-card` metadata.
    let (app, sdk) = resolve_app_and_sdk(
        &AppSelector { app_path: Some(card_dir.clone()), package: None },
        Some(&root),
        &root,
        None,
    )
    .expect("resolve embed-card");
    let manifest = NvManifest::load_for_dir(&app.manifest_dir).expect("load embed-card nativeview.toml");
    let ctx = ExportContext::resolve(&app, &manifest).expect("resolve export context");

    // Safety guard refuses dangerous `--out` targets.
    for unsafe_out in [Path::new("."), Path::new(".."), Path::new("/"), &card_dir, &root] {
        assert!(
            prepare_clean_out_dir(unsafe_out, &app, &sdk).is_err(),
            "prepare_clean_out_dir must reject {}",
            unsafe_out.display()
        );
    }

    // 1. Thin `web-pkg` manifests (peer `@nativeview/web`, zero vendor dir)
    let web_pkg_json: Value =
        serde_json::from_str(&emit_web_pkg_package_json(&ctx).unwrap()).expect("web package.json");
    assert_eq!(web_pkg_json["name"], "@nativeview/embed-card");
    assert_eq!(web_pkg_json["type"], "module");
    assert!(web_pkg_json.get("imports").is_none());
    assert!(web_pkg_json.get("dependencies").is_none());
    assert_eq!(web_pkg_json["peerDependencies"]["@nativeview/web"], ">=0.1.0");
    assert_eq!(web_pkg_json["peerDependencies"]["react"], ">=19.0.0");
    assert_eq!(web_pkg_json["files"], json!(["src", "pkg"]));
    let web_tsc: Value =
        serde_json::from_str(&emit_web_pkg_tsconfig_json().unwrap()).expect("web tsconfig");
    assert_eq!(web_tsc["compilerOptions"]["moduleResolution"], "Bundler");
    let web_idx = emit_web_pkg_index_ts(&ctx.spec).unwrap();
    assert!(web_idx.contains("./nv-embed-card.generated.js"));
    assert!(web_idx.contains("export { EmbedCard } from './EmbedCard.generated';"));
    assert!(!web_idx.contains(".tsx"));

    // 2. Thin `rn-pkg` manifests (peer `@nativeview/rn`, pod `NativeViewReactNative`, `:nativeview_rn`)
    let rn_pkg_json: Value =
        serde_json::from_str(&emit_rn_pkg_package_json(&ctx).unwrap()).expect("rn package.json");
    assert_eq!(rn_pkg_json["peerDependencies"]["@nativeview/rn"], ">=0.1.0");
    assert_eq!(rn_pkg_json["peerDependencies"]["react"], ">=19.0.0");
    assert_eq!(rn_pkg_json["peerDependencies"]["react-native"], ">=0.87.0");
    assert_eq!(rn_pkg_json["codegenConfig"]["name"], "EmbedCardSpec");
    assert_eq!(rn_pkg_json["codegenConfig"]["type"], "components");
    assert_eq!(rn_pkg_json["codegenConfig"]["jsSrcsDir"], "src");
    assert_eq!(
        rn_pkg_json["codegenConfig"]["ios"]["componentProvider"]["EmbedCard"],
        "EmbedCardComponentView"
    );
    assert_eq!(rn_pkg_json["codegenConfig"]["android"]["javaPackageName"], "io.github.nativeview.embed_card");

    let podspec = emit_rn_podspec(&ctx, &manifest).unwrap();
    assert!(podspec.contains("s.name         = \"NvEmbedCard\""));
    assert!(podspec.contains("s.platforms    = { :ios => \"16.0\" }"));
    assert!(podspec.contains("s.dependency \"NativeViewReactNative\""));
    assert!(podspec.contains("s.source_files = \"ios/*.{h,mm}\""));
    assert!(podspec.contains("s.vendored_frameworks = \"ios/NvEmbedCardCore.xcframework\""));
    assert!(!podspec.contains("ios/nv-host"), "rn-pkg podspec must not vendor shared host");
    assert!(podspec.contains("NV_WITH_RN_FABRIC=1"));
    assert!(podspec.contains("install_modules_dependencies(s)"));

    let explicit_manifest = NvManifest::parse_toml("[apple]\nmin_ios = \"16.4\"\n").unwrap();
    assert!(
        emit_rn_podspec(&ctx, &explicit_manifest)
            .unwrap()
            .contains("s.platforms    = { :ios => \"16.4\" }")
    );
    assert_eq!(manifest.apple.resolved_nitro_min_ios(), "16.0");
    assert_eq!(explicit_manifest.apple.resolved_nitro_min_ios(), "16.0");
    let lower_ios_manifest = NvManifest::parse_toml("[apple]\nmin_ios = \"15.1\"\n").unwrap();
    assert_eq!(lower_ios_manifest.apple.resolved_nitro_min_ios(), "15.1");
    assert_ne!(
        super::native_libs::ios_xcf_target_dir(&root.join("target"), "15.1"),
        super::native_libs::ios_xcf_target_dir(&root.join("target"), "16.0"),
        "rn-pkg (15.1) and nitro-ui-pkg (16.0) must use separate Cargo target dirs"
    );

    let rn_gradle = emit_rn_android_build_gradle(&ctx, &manifest).unwrap();
    assert!(rn_gradle.contains("apply plugin: \"com.facebook.react\""));
    assert!(rn_gradle.contains("namespace \"io.github.nativeview.embed_card\""));
    assert!(rn_gradle.contains("implementation project(\":nativeview_rn\")"));
    assert!(rn_gradle.contains("com.facebook.react:react-android"));
    assert!(!rn_gradle.contains("compose"), "rn-pkg must have zero Jetpack Compose");
    let rn_idx = emit_rn_pkg_index_ts(&ctx.spec).unwrap();
    assert!(rn_idx.contains("./EmbedCardNativeComponent';"));
    assert!(!rn_idx.contains(".generated"));
    assert_eq!(
        emit_android_library_manifest_xml().unwrap(),
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest />\n"
    );

    // 3. Thin `nitro-ui-pkg` manifests (peer `@nativeview/nitro-ui`, sibling `../app-nativeviewhost`)
    let nitro_pkg_json: Value = serde_json::from_str(&emit_nitro_pkg_package_json(&ctx).unwrap())
        .expect("nitro package.json");
    assert_eq!(nitro_pkg_json["exports"]["."], "./src/index.ts");
    assert_eq!(
        nitro_pkg_json["imports"]["#nitro/*"],
        "./nitrogen/generated/shared/javascript/*.cjs"
    );
    assert!(nitro_pkg_json.get("dependencies").is_none());
    assert_eq!(nitro_pkg_json["peerDependencies"]["@nativeview/nitro-ui"], ">=0.1.0");
    assert_eq!(nitro_pkg_json["peerDependencies"]["nitro-core"], ">=1.0.0-alpha.0");
    assert_eq!(nitro_pkg_json["peerDependencies"]["nitro-ui-renderer"], ">=0.3.0");
    assert_eq!(nitro_pkg_json["peerDependencies"]["react"], ">=19");

    let pkg_swift = emit_nitro_package_swift(&ctx, &manifest).unwrap();
    assert!(pkg_swift.contains("// swift-tools-version: 6.4"));
    assert!(pkg_swift.contains("let name = \"NvEmbedCard\""));
    assert!(pkg_swift.contains("platforms: [.iOS(.v16)]"), "NitroUIApp requires iOS <= 16");
    assert!(pkg_swift.contains(".package(path: \"../app-nativeviewhost\")"));
    assert!(pkg_swift.contains(".product(name: \"NativeViewHost\", package: \"app-nativeviewhost\")"));
    assert!(pkg_swift.contains(".product(name: \"NativeViewAppleHost\", package: \"app-nativeviewhost\")"));
    assert!(pkg_swift.contains("path: \"ios/\\(name)Core.xcframework\""));
    assert!(pkg_swift.contains("name: \"\\(name)Anchor\""));
    assert!(pkg_swift.contains("path: \"ios/anchor\""));
    assert!(!pkg_swift.contains("ios/nv-host"), "nitro-ui-pkg must not vendor NativeViewHost/NativeViewAppleHost");
    assert!(!pkg_swift.contains("NV_WITH_RN_FABRIC"), "nitro-ui-pkg must use plain UIView mode");

    let anchor_h = emit_apple_export_anchor_h(&ctx).unwrap();
    let anchor_m = emit_apple_export_anchor_m(&ctx).unwrap();
    assert!(anchor_h.contains("nv_export_interface_embed_card(void)"));
    assert!(anchor_m.contains(
        "dlopen(\"@rpath/NvEmbedCardCore.framework/NvEmbedCardCore\", RTLD_NOW | RTLD_LOCAL)"
    ));
    assert!(anchor_m.contains("dlsym(handle, \"nv_get_interface\")"));
    assert!(!anchor_m.contains("extern const void"), "anchor must use dlopen/dlsym, not bare extern");
    assert!(
        !anchor_m.contains("nv_runtime_get_interface"),
        "component anchor must not anchor runtime symbol"
    );

    let plist = emit_ios_framework_info_plist(&IosFrameworkPlistMeta {
        framework_name: "NvEmbedCardCore",
        bundle_id: "io.github.nativeview.export.NvEmbedCard",
        version: "0.1.0",
        min_ios: "15.1",
        platform_name: "iPhoneSimulator",
    })
    .unwrap();
    assert!(plist.contains("<string>FMWK</string>"));
    assert!(plist.contains("<string>NvEmbedCardCore</string>"));
    assert!(plist.contains("<string>io.github.nativeview.export.NvEmbedCard</string>"));
    assert!(plist.contains("<string>15.1</string>"));
    assert!(plist.contains("<string>iPhoneSimulator</string>"));

    let nitro_gradle = emit_nitro_android_build_gradle().unwrap();
    assert!(nitro_gradle.contains("buildscript.sourceFile.parentFile"));
    assert!(nitro_gradle.contains("jniLibs.srcDir("));
    assert!(!nitro_gradle.contains("com.android.library"));
    assert!(!nitro_gradle.contains("react-android"));
    assert!(!nitro_gradle.contains("compose"));
    assert!(emit_nitro_pkg_index_ts(&ctx.spec).unwrap().contains("export * from './EmbedCard';"));

    let direct_nitro_json =
        nativeview_codegen::emit_nitro_json_with_module_name(&ctx.spec, Some(&ctx.ios_module_name));
    let parsed_nitro: Value =
        serde_json::from_str(&direct_nitro_json.content).expect("valid direct nitro.json");
    assert_eq!(parsed_nitro["environment"], "bare");
    assert_eq!(parsed_nitro["apple"]["moduleName"], "NvEmbedCard");
    assert_eq!(parsed_nitro["android"]["cxxLibName"], "NvEmbedCard");
    assert_eq!(parsed_nitro["android"]["namespace"], json!(["io", "github", "nativeview", "embed_card"]));
    assert!(parsed_nitro.get("autolinking").is_none());

    // 4. Live `--platforms none` thin staging check for rn-pkg & nitro-ui-pkg (ZERO vendoring!).
    let tmp = std::env::temp_dir().join(format!("nv-export-pkg-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let rn_out = tmp.join("rn-pkg");
    let nitro_out = tmp.join("nitro-ui-pkg");
    for (target, out_dir) in [(BuildTarget::RnPkg, &rn_out), (BuildTarget::NitroUiPkg, &nitro_out)] {
        run_build_command(
            AppBuildOptions {
                app_path: Some(root.join("examples/embed-card")),
                package: None,
                target: Some(target.as_str().to_owned()),
                shell: None,
                kit: None,
                platforms: Some("none".into()),
                release: false,
                out: Some(PathBuf::from(out_dir)),
                sdk_root: Some(root.clone()),
                dry_run: false,
                ..Default::default()
            },
            &root,
        )
        .expect("thin source/manifest package staging succeeds");
    }
    assert!(rn_out.join("src/EmbedCardNativeComponent.ts").is_file());
    assert!(!rn_out.join("src/EmbedCardNativeComponent.generated.ts").exists());
    let rn_mm = fs::read_to_string(rn_out.join("ios/EmbedCardComponentView.generated.mm"))
        .expect("EmbedCardComponentView.generated.mm");
    assert!(rn_mm.contains(
        "dlopen(\"@rpath/NvEmbedCardCore.framework/NvEmbedCardCore\", RTLD_NOW | RTLD_LOCAL)"
    ));
    assert!(!rn_out.join("ios/NvExportAnchor.h").exists(), "rn-pkg must not emit dead NvExportAnchor.h");
    assert!(!rn_out.join("ios/NvExportAnchor.m").exists(), "rn-pkg must not emit dead NvExportAnchor.m");
    assert!(!rn_out.join("ios/nv-host").exists(), "rn-pkg must not vendor ios/nv-host");
    assert!(rn_out.join("NvEmbedCard.podspec").is_file());
    assert!(
        rn_out
            .join("android/src/main/java/io/github/nativeview/embed_card/EmbedCardViewManager.generated.kt")
            .is_file()
    );
    assert!(
        rn_out
            .join("android/src/main/java/io/github/nativeview/embed_card/EmbedCardReactPackage.generated.kt")
            .is_file()
    );
    assert!(
        !rn_out.join("android/src/main/java/io/github/nativeview/android/NvAndroidViewSurface.java").exists(),
        "rn-pkg must not vendor NvAndroidViewSurface"
    );

    assert!(nitro_out.join("src/specs/NativeEmbedCard.nitro.ts").is_file());
    assert!(nitro_out.join("ios/HybridNativeEmbedCard.swift").is_file());
    assert!(nitro_out.join("ios/anchor/include/NvExportAnchor.h").is_file());
    assert!(nitro_out.join("ios/anchor/NvExportAnchor.m").is_file());
    assert!(!nitro_out.join("ios/nv-host").exists(), "nitro-ui-pkg must not vendor ios/nv-host");
    assert!(nitro_out.join("Package.swift").is_file());
    assert!(nitro_out.join("nitro.json").is_file());
    assert!(nitro_out.join("android/build.gradle").is_file());
    assert!(
        nitro_out
            .join("android/src/main/java/com/margelo/nitro/io/github/nativeview/embed_card/HybridNativeEmbedCard.kt")
            .is_file()
    );
    assert!(
        !nitro_out
            .join("android/src/main/java/io/github/nativeview/android/NvAndroidViewSurface.java")
            .exists(),
        "nitro-ui-pkg must not vendor NvAndroidViewSurface"
    );

    // 5. `nv build --kit rn|nitro-ui` dry-run plans & conflict validation.
    let rn_kit_plan = run_build_command(
        AppBuildOptions {
            app_path: None,
            package: None,
            target: None,
            shell: None,
            kit: Some("rn".into()),
            platforms: Some("ios-sim,android-arm64".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("rn kit dry-run");
    assert!(rn_kit_plan.contains("Host Kit Runtime Plan (rn, @nativeview/rn)"));
    assert!(rn_kit_plan.contains("android/nv-host/java"));
    assert!(rn_kit_plan.contains("NvRuntime.xcframework"));
    assert!(rn_kit_plan.contains("-Wl,-install_name,@rpath/NvRuntime.framework/NvRuntime"));
    assert!(rn_kit_plan.contains("libnv_android_shell.so") && rn_kit_plan.contains("libnativeview_image.so"));
    assert!(rn_kit_plan.contains("-DNV_IMAGE_CACHE_PREBUILT_LIB=") && rn_kit_plan.contains("android/src/main/jniLibs/arm64-v8a/libnativeview_image.so"));

    let nitro_kit_plan = run_build_command(
        AppBuildOptions {
            app_path: None,
            package: None,
            target: None,
            shell: None,
            kit: Some("nitro-ui".into()),
            platforms: Some("ios-sim,android-arm64".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("nitro-ui kit dry-run");
    assert!(nitro_kit_plan.contains("Host Kit Runtime Plan (nitro-ui, @nativeview/nitro-ui)"));
    assert!(nitro_kit_plan.contains("host-swift"));
    assert!(nitro_kit_plan.contains("android/nv-host/java"));
    assert!(nitro_kit_plan.contains("NvRuntime.xcframework"));
    assert!(nitro_kit_plan.contains("libnv_android_shell.so") && nitro_kit_plan.contains("android/src/main/jniLibs/arm64-v8a/libnativeview_image.so"));

    // Checked-in `@nativeview/nitro-ui` kit manifest invariants (must match `../app-nativeviewhost` + bare autolinking).
    let kit_nitro: Value = serde_json::from_str(
        &fs::read_to_string(root.join("hosts/nitro-ui-kit/nitro.json")).expect("read kit nitro.json"),
    )
    .expect("valid kit nitro.json");
    assert_eq!(kit_nitro["environment"], "bare");
    assert_eq!(kit_nitro["apple"]["moduleName"], "NativeViewHost");
    assert_eq!(kit_nitro["android"]["cxxLibName"], "NativeViewHost");
    let kit_pkg: Value = serde_json::from_str(
        &fs::read_to_string(root.join("hosts/nitro-ui-kit/package.json")).expect("read kit package.json"),
    )
    .expect("valid kit package.json");
    assert_eq!(
        kit_pkg["imports"]["#nitro/*"],
        "./nitrogen/generated/shared/javascript/*.cjs"
    );

    // Live `--kit nitro-ui --platforms none` staging emits Clang modulemap + transitive C headers + Java host.
    let kit_stage_out = tmp.join("nitro-ui-kit-stage");
    run_build_command(
        AppBuildOptions {
            app_path: None,
            package: None,
            target: None,
            shell: None,
            kit: Some("nitro-ui".into()),
            platforms: Some("none".into()),
            release: false,
            out: Some(kit_stage_out.clone()),
            sdk_root: Some(root.clone()),
            dry_run: false,
            ..Default::default()
        },
        &root,
    )
    .expect("nitro-ui kit --platforms none staging succeeds");
    assert!(kit_stage_out.join("ios/nv-host/public-headers/module.modulemap").is_file());
    assert!(kit_stage_out.join("ios/nv-host/public-headers/NativeViewAppleHost.h").is_file());
    assert!(kit_stage_out.join("ios/nv-host/public-headers/nv/host/api.h").is_file());
    assert!(
        kit_stage_out
            .join("ios/nv-host/public-headers/nv/generated/nv_runtime_abi.generated.h")
            .is_file()
    );
    assert!(
        kit_stage_out
            .join("android/nv-host/java/io/github/nativeview/android/NvAndroidViewSurface.java")
            .is_file()
    );

    assert!(
        run_build_command(
            AppBuildOptions {
                app_path: Some(card_dir),
                package: None,
                target: None,
                shell: None,
                kit: Some("rn".into()),
                platforms: None,
                release: false,
                out: None,
                sdk_root: Some(root.clone()),
                dry_run: true,
                ..Default::default()
            },
            &root,
        )
        .is_err(),
        "--kit must reject APP_PATH"
    );

    // 6. Multi-view RN index.ts avoids TS2308 collisions on NativeProps/Commands/shared types.
    let multi_spec = nativeview_codegen::parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "com.acme.widgets")]
pub mod widgets {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum SharedTone { Cool = 0, Warm = 1 }

    #[nv_hybrid_view(name = "SparkChart")]
    pub trait SparkChartSpec {
        #[prop(default = SharedTone::Cool)]
        fn tone(&self) -> SharedTone;
        #[event]
        fn on_tap(&self, idx: i32);
        fn clear(&self);
    }

    #[nv_hybrid_view(name = "MetricTile")]
    pub trait MetricTileSpec {
        #[prop(default = SharedTone::Warm)]
        fn tone(&self) -> SharedTone;
        #[event]
        fn on_tap(&self, idx: i32);
        fn clear(&self);
    }
}
"#,
    )
    .expect("parse multi-view spec");
    let multi_rn_idx = emit_rn_pkg_index_ts(&multi_spec).unwrap();
    assert!(!multi_rn_idx.contains("export *"));
    assert!(multi_rn_idx.contains("type NativeProps as SparkChartNativeProps"));
    assert!(multi_rn_idx.contains("type NativeProps as MetricTileNativeProps"));
    assert!(multi_rn_idx.contains("Commands as SparkChartCommands"));
    assert!(multi_rn_idx.contains("Commands as MetricTileCommands"));
    assert!(multi_rn_idx.contains("TapEvent as SparkChartTapEvent"));
    assert!(multi_rn_idx.contains("TapEvent as MetricTileTapEvent"));
    assert_eq!(multi_rn_idx.matches("SharedTone").count(), 1);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn rn_kit_podspec_and_android_autolinking_contracts() {
    let root = cargo_env::find_workspace_root();
    let rn_kit = root.join("hosts/rn-kit");

    let podspec = fs::read_to_string(rn_kit.join("NativeViewReactNative.podspec")).expect("podspec");
    assert!(
        podspec.contains(r#"header_mappings_dir = "ios/nv-host/include""#),
        "NativeViewReactNative.podspec must expose nested C++ headers via header_mappings_dir"
    );
    assert!(
        !podspec.contains("hosts/rn-kit"),
        "NativeViewReactNative.podspec must not hardcode monorepo-relative hosts/rn-kit paths"
    );
    assert!(
        !podspec.contains("NvRuntimeAnchor"),
        "NativeViewReactNative.podspec must not compile dead NvRuntimeAnchor"
    );
    assert!(!rn_kit.join("ios/NvRuntimeAnchor.h").exists());
    assert!(!rn_kit.join("ios/RuntimeAnchor.m").exists());

    let rn_pkg_java = fs::read_to_string(
        rn_kit.join("android/src/main/java/io/github/nativeview/react_native/NvReactNativePackage.java"),
    )
    .expect("NvReactNativePackage.java for RN Android autolinking");
    assert!(rn_pkg_java.contains("extends BaseReactPackage"));

    let kit_gradle = fs::read_to_string(rn_kit.join("android/build.gradle")).expect("build.gradle");
    assert!(
        kit_gradle.contains("projectDir.canonicalFile"),
        "hosts/rn-kit/android/build.gradle must canonicalize projectDir for symlinked file: deps"
    );
    assert!(
        kit_gradle.contains(r#"new File(nvKitAndroidDir, "nv-host/java")"#),
        "hosts/rn-kit/android/build.gradle must prefer staged android/nv-host/java for non-symlinked installs"
    );
    assert!(kit_gradle.contains("com.facebook.react:react-android"));

    let rn_kit_stage = std::env::temp_dir().join(format!("nv-rn-kit-stage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&rn_kit_stage);
    run_build_command(
        AppBuildOptions {
            app_path: None,
            package: None,
            target: None,
            shell: None,
            kit: Some("rn".into()),
            platforms: Some("none".into()),
            release: false,
            out: Some(rn_kit_stage.clone()),
            sdk_root: Some(root.clone()),
            dry_run: false,
            ..Default::default()
        },
        &root,
    )
    .expect("rn kit --platforms none staging succeeds");
    assert!(
        rn_kit_stage
            .join("android/nv-host/java/io/github/nativeview/android/NvAndroidViewSurface.java")
            .is_file()
    );
    let _ = fs::remove_dir_all(&rn_kit_stage);

    let example = rn_kit.join("example");
    assert!(example.join("ios/NvRnKitExample.xcodeproj/project.pbxproj").is_file());
    assert!(example.join("ios/NvRnKitExample/AppDelegate.swift").is_file());
    assert!(example.join("android/gradlew").is_file());
    assert!(example.join("android/gradle.properties").is_file());
    assert!(
        example
            .join("android/app/src/main/java/io/github/nativeview/rn_kit_example/MainApplication.kt")
            .is_file()
    );
    let tsconfig = fs::read_to_string(example.join("tsconfig.json")).expect("tsconfig.json");
    assert!(tsconfig.contains(r#""preserveSymlinks": true"#));
}
