//! Unit tests for `web-pkg`, `rn-pkg`, and `nitro-ui-pkg` dry-run plans, platform selection,
//! and generated manifest validity (`package.json`, `.podspec`, `Package.swift`, `build.gradle`,
//! `nitro.json`).

use std::fs;
use std::path::PathBuf;

use nve_cli::manifest::NveManifest;
use serde_json::Value;

use super::manifests::{
    emit_android_library_manifest_xml, emit_nitro_android_build_gradle, emit_nitro_package_swift,
    emit_nitro_pkg_index_ts, emit_nitro_pkg_package_json, emit_rn_android_build_gradle,
    emit_rn_pkg_index_ts, emit_rn_pkg_package_json, emit_rn_podspec, emit_web_pkg_index_ts,
    emit_web_pkg_package_json, emit_web_pkg_tsconfig_json, patch_nitro_json_module_name,
};
use super::{AndroidAbi, ExportContext, ExportPlatformSelection};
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
    assert!(web_plan.contains("@nve/embed-card@0.1.0"));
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
    assert!(rn_plan.contains("NveEmbedCard.podspec (NVE_WITH_RN_FABRIC=1)"));
    assert!(rn_plan.contains("NveEmbedCard.xcframework"));
    assert!(rn_plan.contains("libnve_android_shell.so,libembed_card.so"));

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
    let (app, _sdk) = resolve_app_and_sdk(
        &AppSelector { app_path: Some(card_dir), package: None },
        Some(&root),
        &root,
        None,
    )
    .expect("resolve embed-card");
    let manifest = NveManifest::load_for_dir(&app.manifest_dir).expect("load embed-card nve.toml");
    let ctx = ExportContext::resolve(&app, &manifest).expect("resolve export context");

    // 1. web-pkg manifests
    let web_pkg_json: Value =
        serde_json::from_str(&emit_web_pkg_package_json(&ctx).unwrap()).expect("web package.json");
    assert_eq!(web_pkg_json["name"], "@nve/embed-card");
    assert_eq!(web_pkg_json["type"], "module");
    assert_eq!(web_pkg_json["dependencies"]["@nve/host"], "file:./vendor/nve-host");
    assert_eq!(web_pkg_json["peerDependencies"]["react"], ">=18");
    let web_tsc: Value =
        serde_json::from_str(&emit_web_pkg_tsconfig_json().unwrap()).expect("web tsconfig");
    assert_eq!(web_tsc["compilerOptions"]["paths"]["@nve/host"][0], "./vendor/nve-host/src/index.ts");
    let web_idx = emit_web_pkg_index_ts(&ctx.spec);
    assert!(web_idx.contains("./nve-embed-card.generated.js"));
    assert!(web_idx.contains("export { EmbedCard } from './EmbedCard.generated.tsx';"));

    // 2. rn-pkg manifests
    let rn_pkg_json: Value =
        serde_json::from_str(&emit_rn_pkg_package_json(&ctx).unwrap()).expect("rn package.json");
    assert_eq!(rn_pkg_json["codegenConfig"]["name"], "NveEmbedCardSpec");
    assert_eq!(rn_pkg_json["codegenConfig"]["type"], "components");
    assert_eq!(rn_pkg_json["codegenConfig"]["jsSrcsDir"], "src");
    assert_eq!(rn_pkg_json["codegenConfig"]["android"]["javaPackageName"], "dev.nve.embed_card");

    let podspec = emit_rn_podspec(&ctx, &manifest);
    assert!(podspec.contains("s.name         = \"NveEmbedCard\""));
    assert!(podspec.contains("s.vendored_frameworks = \"ios/NveEmbedCard.xcframework\""));
    assert!(podspec.contains("NVE_WITH_RN_FABRIC=1"));
    assert!(podspec.contains("install_modules_dependencies(s)"));

    let rn_gradle = emit_rn_android_build_gradle(&ctx, &manifest);
    assert!(rn_gradle.contains("namespace \"dev.nve.embed_card\""));
    assert!(rn_gradle.contains("com.facebook.react:react-android"));
    assert!(!rn_gradle.contains("compose"), "rn-pkg must have zero Jetpack Compose");
    assert!(emit_rn_pkg_index_ts(&ctx.spec).contains("EmbedCardNativeComponent.generated"));
    assert!(emit_android_library_manifest_xml(&ctx).contains("package=\"dev.nve.embed_card\""));

    // 3. nitro-ui-pkg manifests
    let nitro_pkg_json: Value =
        serde_json::from_str(&emit_nitro_pkg_package_json(&ctx).unwrap()).expect("nitro package.json");
    assert_eq!(
        nitro_pkg_json["imports"]["#nitro/*"],
        "./nitrogen/generated/shared/javascript/*.cjs"
    );
    assert_eq!(nitro_pkg_json["scripts"]["specs"], "bun run --bun nitrogen");

    let pkg_swift = emit_nitro_package_swift(&ctx, &manifest);
    assert!(pkg_swift.contains("name: \"NveEmbedCard\""));
    assert!(pkg_swift.contains("NitroModules"));
    assert!(pkg_swift.contains("NitroUIRenderer"));
    assert!(pkg_swift.contains("NveHost"));
    assert!(pkg_swift.contains("ios/NveEmbedCard.xcframework"));
    assert!(pkg_swift.contains("ios-shell/RCTNveComponentView.mm"));
    assert!(!pkg_swift.contains("NVE_WITH_RN_FABRIC"), "nitro-ui-pkg must use plain UIView mode");

    let nitro_gradle = emit_nitro_android_build_gradle(&ctx, &manifest);
    assert!(nitro_gradle.contains("com.margelo.nitro:nitro-core"));
    assert!(nitro_gradle.contains("com.margelo.nitro:nitro-ui-renderer"));
    assert!(!nitro_gradle.contains("react-android"), "nitro-ui-pkg must have zero React Native");
    assert!(!nitro_gradle.contains("compose"), "nitro-ui-pkg must have zero Jetpack Compose");
    assert!(emit_nitro_pkg_index_ts(&ctx.spec).contains("export * from './EmbedCard';"));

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
    assert_eq!(patched_nitro["android"]["namespace"], "dev.nve.embed_card");
    assert_eq!(patched_nitro["autolinking"]["NativeEmbedCard"]["swift"], "HybridNativeEmbedCard");

    // 4. Live `--platforms none` staging smoke check for rn-pkg & nitro-ui-pkg (fast, zero SDK req).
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
    assert!(rn_out.join("src/EmbedCardNativeComponent.generated.ts").is_file());
    assert!(rn_out.join("ios/EmbedCardComponentView.generated.mm").is_file());
    assert!(rn_out.join("NveEmbedCard.podspec").is_file());
    assert!(rn_out.join("android/src/main/java/dev/nve/embed_card/EmbedCardViewManager.generated.kt").is_file());
    assert!(rn_out.join("android/src/main/java/dev/nve/android/NveAndroidViewSurface.java").is_file());
    assert!(nitro_out.join("src/specs/NativeEmbedCard.nitro.ts").is_file());
    assert!(nitro_out.join("ios/HybridNativeEmbedCard.swift").is_file());
    assert!(nitro_out.join("Package.swift").is_file());
    assert!(nitro_out.join("nitro.json").is_file());
    assert!(nitro_out.join("android/src/main/java/dev/nve/embed_card/HybridNativeEmbedCard.kt").is_file());
    let _ = fs::remove_dir_all(&tmp);
}
