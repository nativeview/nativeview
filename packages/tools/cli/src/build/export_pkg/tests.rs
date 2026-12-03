//! Unit tests for `web-pkg`, `rn-pkg`, and `nitro-ui-pkg` dry-run plans, platform selection,
//! safety guards, and generated manifest validity (`package.json`, `.podspec`, `Package.swift`,
//! `build.gradle`, `nitro.json`).

use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::NveManifest;
use serde_json::{json, Value};

use super::manifests::{
    emit_android_library_manifest_xml, emit_nitro_android_build_gradle,
    emit_nitro_export_anchor_h, emit_nitro_export_anchor_m, emit_nitro_package_swift,
    emit_nitro_pkg_index_ts, emit_nitro_pkg_package_json, emit_rn_android_build_gradle,
    emit_rn_pkg_index_ts, emit_rn_pkg_package_json, emit_rn_podspec, emit_web_pkg_index_ts,
    emit_web_pkg_package_json, emit_web_pkg_tsconfig_json, patch_nitro_json_module_name,
};
use super::{prepare_clean_out_dir, AndroidAbi, ExportContext, ExportPlatformSelection};
use crate::build::pipeline::{
    run_build_command, run_run_command, AppBuildOptions, AppRunOptions, BuildTarget,
};
use crate::cargo_env::{self, resolve_app_and_sdk, AppSelector};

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

    let custom = ExportPlatformSelection::parse(Some("ios-sim,android-x86_64"), "macos", false).unwrap();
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
            platforms: None,
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("web-pkg dry-run");
    assert!(web_plan.contains("Export Package Plan (web-pkg)"));
    assert!(web_plan.contains("@nativeview/embed-card@0.1.0"));
    assert!(web_plan.contains("views:    EmbedCard"));
    assert!(web_plan.contains("wasm-bindgen --target web --out-name embed_card_web"));
    assert!(web_plan.contains("vendor/nve-host"));

    let rn_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("rn-pkg".into()),
            shell: None,
            platforms: Some("ios-sim,android-arm64".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("rn-pkg dry-run");
    assert!(rn_plan.contains("rn-pkg (React Native Fabric, zero Jetpack Compose)"));
    assert!(rn_plan.contains("src/<Name>NativeComponent.ts"));
    assert!(rn_plan.contains("NveEmbedCard.podspec (NVE_WITH_RN_FABRIC=1)"));
    assert!(rn_plan.contains("NveEmbedCard.xcframework"));
    assert!(rn_plan.contains("libnve_android_shell.so,libembed_card.so"));
    assert!(!rn_plan.contains("libtool -static"), "must build one combined Rust staticlib");

    let nitro_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("nitro-ui-pkg".into()),
            shell: None,
            platforms: Some("ios,android".into()),
            release: true,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("nitro-ui-pkg dry-run");
    assert!(nitro_plan.contains("nitro-ui-pkg (margelo/nitro-ui bare"));
    assert!(nitro_plan.contains("Package.swift (plain UIView, no NVE_WITH_RN_FABRIC)"));
    assert!(nitro_plan.contains("nitro.json (environment: bare)"));
    assert!(nitro_plan.contains("android/src/main/java/com/margelo/nitro/"));
    assert!(!nitro_plan.contains("CMakeLists.txt"), "stale CMakeLists.txt must not appear in dry-run plan");
    assert!(nitro_plan.contains("aarch64-apple-ios-sim"));
    assert!(nitro_plan.contains("aarch64-apple-ios"));

    // Reject `nve run` on export package targets and `--platforms` on `web-pkg`.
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
        },
        &root,
    )
    .expect_err("nve run must reject web-pkg");
    assert!(run_err.contains("use `nve build --target web-pkg`"));

    let plat_err = run_build_command(
        AppBuildOptions {
            app_path: Some(card_dir.clone()),
            package: None,
            target: Some("web-pkg".into()),
            shell: None,
            platforms: Some("ios-sim".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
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
    let manifest = NveManifest::load_for_dir(&app.manifest_dir).expect("load embed-card nve.toml");
    let ctx = ExportContext::resolve(&app, &manifest).expect("resolve export context");

    // Safety guard refuses dangerous `--out` targets.
    for unsafe_out in [Path::new("."), Path::new(".."), Path::new("/"), &card_dir, &root] {
        assert!(
            prepare_clean_out_dir(unsafe_out, &app, &sdk).is_err(),
            "prepare_clean_out_dir must reject {}",
            unsafe_out.display()
        );
    }

    // 1. web-pkg manifests
    let web_pkg_json: Value =
        serde_json::from_str(&emit_web_pkg_package_json(&ctx).unwrap()).expect("web package.json");
    assert_eq!(web_pkg_json["name"], "@nativeview/embed-card");
    assert_eq!(web_pkg_json["type"], "module");
    assert_eq!(web_pkg_json["imports"]["#nve-host"], "./vendor/nve-host/src/index.ts");
    assert!(web_pkg_json.get("dependencies").is_none());
    assert_eq!(web_pkg_json["peerDependencies"]["react"], ">=18");
    let web_tsc: Value =
        serde_json::from_str(&emit_web_pkg_tsconfig_json().unwrap()).expect("web tsconfig");
    assert_eq!(web_tsc["compilerOptions"]["moduleResolution"], "Bundler");
    let web_idx = emit_web_pkg_index_ts(&ctx.spec).unwrap();
    assert!(web_idx.contains("./nve-embed-card.generated.js"));
    assert!(web_idx.contains("export { EmbedCard } from './EmbedCard.generated';"));
    assert!(!web_idx.contains(".tsx"));

    // 2. rn-pkg manifests
    let rn_pkg_json: Value =
        serde_json::from_str(&emit_rn_pkg_package_json(&ctx).unwrap()).expect("rn package.json");
    assert_eq!(rn_pkg_json["codegenConfig"]["name"], "EmbedCardSpec");
    assert_eq!(rn_pkg_json["codegenConfig"]["type"], "components");
    assert_eq!(rn_pkg_json["codegenConfig"]["jsSrcsDir"], "src");
    assert_eq!(
        rn_pkg_json["codegenConfig"]["ios"]["componentProvider"]["EmbedCard"],
        "EmbedCardComponentView"
    );
    assert_eq!(rn_pkg_json["codegenConfig"]["android"]["javaPackageName"], "dev.nve.embed_card");

    let podspec = emit_rn_podspec(&ctx, &manifest).unwrap();
    assert!(podspec.contains("s.name         = \"NveEmbedCard\""));
    assert!(podspec.contains("s.platforms    = { :ios => \"15.1\" }"));
    assert!(podspec.contains("s.vendored_frameworks = \"ios/NveEmbedCard.xcframework\""));
    assert!(podspec.contains("\"Security\", \"CoreFoundation\""));
    assert!(podspec.contains("s.libraries  = \"iconv\", \"c++\""));
    assert!(podspec.contains("s.user_target_xcconfig"));
    assert!(podspec.contains("NVE_WITH_RN_FABRIC=1"));
    assert!(podspec.contains("install_modules_dependencies(s)"));

    let explicit_manifest = NveManifest::parse_toml("[apple]\nmin_ios = \"16.4\"\n").unwrap();
    assert!(
        emit_rn_podspec(&ctx, &explicit_manifest)
            .unwrap()
            .contains("s.platforms    = { :ios => \"16.4\" }")
    );
    assert_eq!(super::native_libs::ios_xcf_staticlib_stem(&ctx.ios_module_name), "NveEmbedCardCore");
    assert_eq!(manifest.apple.resolved_nitro_min_ios(), "16.0");
    assert_eq!(explicit_manifest.apple.resolved_nitro_min_ios(), "16.0");
    let lower_ios_manifest = NveManifest::parse_toml("[apple]\nmin_ios = \"15.1\"\n").unwrap();
    assert_eq!(lower_ios_manifest.apple.resolved_nitro_min_ios(), "15.1");
    assert_ne!(
        super::native_libs::ios_xcf_target_dir(&root.join("target"), "15.1"),
        super::native_libs::ios_xcf_target_dir(&root.join("target"), "16.0"),
        "rn-pkg (15.1) and nitro-ui-pkg (16.0) must use separate Cargo target dirs"
    );

    let rn_gradle = emit_rn_android_build_gradle(&ctx, &manifest).unwrap();
    assert!(rn_gradle.contains("apply plugin: \"com.facebook.react\""));
    assert!(rn_gradle.contains("namespace \"dev.nve.embed_card\""));
    assert!(rn_gradle.contains("com.facebook.react:react-android"));
    assert!(!rn_gradle.contains("compose"), "rn-pkg must have zero Jetpack Compose");
    let rn_idx = emit_rn_pkg_index_ts(&ctx.spec).unwrap();
    assert!(rn_idx.contains("./EmbedCardNativeComponent';"));
    assert!(!rn_idx.contains(".generated"));
    assert_eq!(
        emit_android_library_manifest_xml().unwrap(),
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest />\n"
    );

    // 3. nitro-ui-pkg manifests (`margelo/nitro-ui` 0.3.0 bare contract)
    let nitro_pkg_json: Value =
        serde_json::from_str(&emit_nitro_pkg_package_json(&ctx).unwrap()).expect("nitro package.json");
    assert_eq!(nitro_pkg_json["exports"]["."], "./src/index.ts");
    assert_eq!(
        nitro_pkg_json["imports"]["#nitro/*"],
        "./nitrogen/generated/shared/javascript/*.cjs"
    );
    assert!(
        nitro_pkg_json.get("dependencies").is_none(),
        "nitro-ui-pkg must declare nitro-core and nitro-ui-renderer as peerDependencies"
    );
    assert_eq!(nitro_pkg_json["peerDependencies"]["nitro-core"], ">=1.0.0-alpha.0");
    assert_eq!(nitro_pkg_json["peerDependencies"]["nitro-ui-renderer"], ">=0.3.0");
    assert_eq!(nitro_pkg_json["peerDependencies"]["react"], ">=19");
    assert_eq!(nitro_pkg_json["scripts"]["specs"], "bun run --bun nitrogen");

    let pkg_swift = emit_nitro_package_swift(&ctx, &manifest).unwrap();
    assert!(pkg_swift.contains("// swift-tools-version: 6.4"));
    assert!(pkg_swift.contains("let name = \"NveEmbedCard\""));
    assert!(pkg_swift.contains("platforms: [.iOS(.v16)]"), "NitroUIApp requires iOS <= 16");
    assert!(pkg_swift.contains(".package(path: \"../nitro-core\")"));
    assert!(pkg_swift.contains(".package(path: \"../nitro-ui-renderer\")"));
    assert!(pkg_swift.contains(".package(path: \"../nitro-ui-layout\")"));
    assert!(pkg_swift.contains("NitroModules"));
    assert!(pkg_swift.contains("NitroUIRenderer"));
    assert!(pkg_swift.contains("NitroLayout"));
    assert!(pkg_swift.contains("NveHost"));
    assert!(pkg_swift.contains("publicHeadersPath: \"public-headers\""));
    assert!(pkg_swift.contains("ios-shell/NveExportAnchor.m"));
    assert!(pkg_swift.contains("\\(name)Cxx"));
    assert!(pkg_swift.contains("\\(name)AppleCxx"));
    assert!(pkg_swift.contains("\\(name)SwiftBridge"));
    assert!(pkg_swift.contains("nitrogen/generated"));
    assert!(pkg_swift.contains(".linkedFramework(\"Security\")"));
    assert!(pkg_swift.contains(".linkedLibrary(\"iconv\")"));
    assert!(pkg_swift.contains(".swiftLanguageMode(.v5)"));
    assert!(pkg_swift.contains("-strict-concurrency=minimal"));
    assert!(pkg_swift.contains(".enableUpcomingFeature(\"InternalImportsByDefault\")"));
    assert!(pkg_swift.contains(".interoperabilityMode(.Cxx)"));
    assert!(pkg_swift.contains("-clang-header-expose-decls=has-expose-attr-or-stdlib"));
    assert!(!pkg_swift.contains("NVE_WITH_RN_FABRIC"), "nitro-ui-pkg must use plain UIView mode");

    assert!(emit_nitro_export_anchor_h(&ctx).unwrap().contains("nve_export_interface_embed_card(void)"));
    assert!(emit_nitro_export_anchor_m(&ctx).unwrap().contains("return &nve_get_interface;"));

    let nitro_gradle = emit_nitro_android_build_gradle().unwrap();
    assert!(nitro_gradle.contains("buildscript.sourceFile.parentFile"));
    assert!(nitro_gradle.contains("jniLibs.srcDir("));
    assert!(!nitro_gradle.contains("com.android.library"), "applied onto :runtime, must not re-apply library plugin");
    assert!(!nitro_gradle.contains("com.margelo.nitro:"), "must not use fake Maven coords");
    assert!(!nitro_gradle.contains("react-android"), "nitro-ui-pkg must have zero React Native");
    assert!(!nitro_gradle.contains("compose"), "nitro-ui-pkg must have zero Jetpack Compose");
    assert!(emit_nitro_pkg_index_ts(&ctx.spec).unwrap().contains("export * from './EmbedCard';"));

    // 3b. iOS xcf-bridge templates
    let bridge_toml = super::native_libs::emit_xcf_bridge_cargo_toml(
        "nve_xcf_bridge_embed_card_ios16_0",
        "NveEmbedCardCore",
        "embed-card",
        &card_dir,
        &root.join("packages/core/runtime"),
        "[patch.crates-io]\nfoo = { path = \"bar\" }\n",
    )
    .unwrap();
    assert!(bridge_toml.contains("name = \"nve_xcf_bridge_embed_card_ios16_0\""));
    assert!(bridge_toml.contains("name = \"NveEmbedCardCore\""));
    assert!(bridge_toml.contains("crate-type = [\"staticlib\"]"));
    assert!(bridge_toml.contains("[patch.crates-io]"));
    let bridge_lib = super::native_libs::emit_xcf_bridge_lib_rs(&ctx).unwrap();
    assert!(bridge_lib.contains("pub use nve_runtime_crate::nve_runtime_get_interface;"));
    assert!(bridge_lib.contains("fn nve_get_interface(interface_id: u32)"));
    assert!(bridge_lib.contains("static KEEP_VIEW_0:"));

    let nitro_bundle =
        nve_codegen::export_target(&ctx.spec, nve_codegen::ExportTarget::NitroUi).unwrap();
    let raw_nitro_json = nitro_bundle
        .files
        .iter()
        .find(|f| f.relative_path == "nitro.json")
        .expect("nitro.json emitted");
    let patched_nitro: Value = serde_json::from_str(
        &patch_nitro_json_module_name(&raw_nitro_json.content, &ctx.ios_module_name).unwrap(),
    )
    .expect("valid patched nitro.json");
    assert_eq!(patched_nitro["environment"], "bare");
    assert_eq!(patched_nitro["apple"]["moduleName"], "NveEmbedCard");
    assert_eq!(patched_nitro["android"]["cxxLibName"], "NveEmbedCard");
    assert_eq!(patched_nitro["android"]["namespace"], json!(["dev", "nve", "embed_card"]));
    assert!(patched_nitro.get("autolinking").is_none(), "Nitrogen v1 rejects legacy autolinking key");

    // 4. Live `--platforms none` staging smoke check for rn-pkg & nitro-ui-pkg.
    let tmp = std::env::temp_dir().join(format!("nve-export-pkg-test-{}", std::process::id()));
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
                platforms: Some("none".into()),
                release: false,
                out: Some(PathBuf::from(out_dir)),
                sdk_root: Some(root.clone()),
                dry_run: false,
            },
            &root,
        )
        .expect("source/manifest package staging succeeds");
    }
    assert!(rn_out.join("src/EmbedCardNativeComponent.ts").is_file());
    assert!(!rn_out.join("src/EmbedCardNativeComponent.generated.ts").exists());
    let rn_mm = fs::read_to_string(rn_out.join("ios/EmbedCardComponentView.generated.mm")).unwrap();
    assert!(rn_mm.contains("#include <react/renderer/core/LayoutConstraints.h>"));
    assert!(rn_mm.contains("#import <react/renderer/components/EmbedCardSpec/Props.h>"));
    assert!(rn_out.join("ios/nve-host/include/nve/canvas/canvas.hpp").is_file());
    assert!(rn_out.join("ios/nve-host/include/nve/svg/svg.hpp").is_file());
    assert!(!rn_out.join("ios/nve-host/include/module.modulemap").exists());
    assert!(rn_out.join("NveEmbedCard.podspec").is_file());
    let rn_vm_kt = fs::read_to_string(
        rn_out.join("android/src/main/java/dev/nve/embed_card/EmbedCardViewManager.generated.kt"),
    )
    .unwrap();
    assert!(rn_vm_kt.contains("package dev.nve.embed_card\n"));
    let rn_pkg_kt = fs::read_to_string(
        rn_out.join("android/src/main/java/dev/nve/embed_card/EmbedCardReactPackage.generated.kt"),
    )
    .unwrap();
    assert!(rn_pkg_kt.contains("package dev.nve.embed_card\n"));
    assert!(rn_out.join("android/src/main/java/dev/nve/android/NveAndroidViewSurface.java").is_file());

    assert!(nitro_out.join("src/specs/NativeEmbedCard.nitro.ts").is_file());
    assert!(nitro_out.join("ios/HybridNativeEmbedCard.swift").is_file());
    assert!(nitro_out.join("ios/nve-host/public-headers/NveAppleHost.h").is_file());
    assert!(nitro_out.join("ios/nve-host/public-headers/NveExportAnchor.h").is_file());
    assert!(nitro_out.join("ios/nve-host/public-headers/RCTNveComponentView.h").is_file());
    assert!(nitro_out.join("ios/nve-host/public-headers/NveUiKitSurfaceView.h").is_file());
    assert!(nitro_out.join("ios/nve-host/public-headers/NveAppleComponentViewBase.h").is_file());
    assert!(nitro_out.join("ios/nve-host/ios-shell/NveExportAnchor.m").is_file());
    assert!(!rn_out.join("ios/nve-host/apple/NveAppKitSurfaceView.mm").exists());
    assert!(!nitro_out.join("ios/nve-host/apple/NveAppKitSurfaceView.mm").exists());
    assert!(!nitro_out.join("ios/nve-host/include/module.modulemap").exists());
    assert!(nitro_out.join("Package.swift").is_file());
    assert!(nitro_out.join("nitro.json").is_file());
    assert!(nitro_out.join("android/build.gradle").is_file());
    assert!(!nitro_out.join("android/CMakeLists.txt").exists());
    assert!(
        nitro_out
            .join("android/src/main/java/com/margelo/nitro/dev/nve/embed_card/HybridNativeEmbedCard.kt")
            .is_file()
    );
    let staged_base_h =
        fs::read_to_string(nitro_out.join("ios/nve-host/public-headers/NveAppleComponentViewBase.h"))
            .unwrap();
    assert!(staged_base_h.contains("__has_include(\"NveAppleSceneReconciler.h\")"));
    let staged_text_core = fs::read_to_string(
        nitro_out.join("ios/nve-host/apple/Sources/NveAppleCore/nve_apple_text_core.m"),
    )
    .unwrap();
    assert!(staged_text_core.contains("#include <nve/generated/nve_abi.generated.h>"));

    // 5. Multi-view RN index.ts avoids TS2308 collisions on NativeProps/Commands/shared types.
    let multi_spec = nve_codegen::parse_hybrid_rust_spec(
        r#"
#[nve_hybrid_spec(namespace = "com.acme.widgets")]
pub mod widgets {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum SharedTone { Cool = 0, Warm = 1 }

    #[nve_hybrid_view(name = "SparkChart")]
    pub trait SparkChartSpec {
        #[prop(default = SharedTone::Cool)]
        fn tone(&self) -> SharedTone;
        #[event]
        fn on_tap(&self, idx: i32);
        fn clear(&self);
    }

    #[nve_hybrid_view(name = "MetricTile")]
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
    assert!(!multi_rn_idx.contains("export *"), "multi-view RN index must not use export *:\n{multi_rn_idx}");
    assert!(multi_rn_idx.contains("type NativeProps as SparkChartNativeProps"));
    assert!(multi_rn_idx.contains("type NativeProps as MetricTileNativeProps"));
    assert!(multi_rn_idx.contains("Commands as SparkChartCommands"));
    assert!(multi_rn_idx.contains("Commands as MetricTileCommands"));
    assert!(multi_rn_idx.contains("TapEvent as SparkChartTapEvent"));
    assert!(multi_rn_idx.contains("TapEvent as MetricTileTapEvent"));
    assert_eq!(
        multi_rn_idx.matches("SharedTone").count(),
        1,
        "shared enum must be exported once:\n{multi_rn_idx}"
    );
    let _ = fs::remove_dir_all(&tmp);
}
