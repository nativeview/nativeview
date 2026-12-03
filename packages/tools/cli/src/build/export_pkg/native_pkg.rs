//! Shared mobile package builders & `--dry-run` planners for `--target rn-pkg` (React Native
//! Fabric) and `--target nitro-ui-pkg` (`margelo/nitro-ui` 0.3.0 `"environment": "bare"`).

use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::NveManifest;
use nve_codegen::ExportTarget;

use super::manifests::{
    emit_android_library_manifest_xml, emit_nitro_android_build_gradle, emit_nitro_package_swift,
    emit_nitro_pkg_index_ts, emit_nitro_pkg_package_json, emit_rn_android_build_gradle,
    emit_rn_pkg_index_ts, emit_rn_pkg_package_json, emit_rn_podspec, patch_nitro_json_module_name,
};
use super::native_libs::{
    android_cmake_configure_args, android_host_cache_dir, build_mobile_native_libs,
    discover_android_ndk, ios_app_staticlib_spec, ios_runtime_staticlib_spec,
    IOS_DEVICE_RUST_TARGET,
};
use super::{
    copy_tree_filtered, write_text_file, BuiltExportPackage, ExportContext,
    ExportPlatformSelection,
};
use crate::build::host_cache::modules_cache_key;
use crate::build::ios_bundle::IOS_SIM_RUST_TARGET;
use crate::build::pipeline::{BuildTarget, ResolvedBuildPlan};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{AppContext, NveSdkRoot};

/// Formats the deterministic `--dry-run` plan for `--target rn-pkg`.
pub(crate) fn format_rn_pkg_plan(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    plan: &ResolvedBuildPlan,
    platforms: &ExportPlatformSelection,
) -> String {
    format_mobile_pkg_plan(
        "rn-pkg (React Native Fabric, zero Jetpack Compose)",
        app,
        sdk_root,
        manifest,
        ctx,
        plan,
        platforms,
        &[
            "src/<Name>NativeComponent.generated.ts + src/index.ts".to_owned(),
            format!(
                "ios/<Name>ComponentView.generated.mm + {}.podspec (NVE_WITH_RN_FABRIC=1)",
                ctx.ios_module_name
            ),
            format!(
                "android/src/main/java/{}/<Name>{{ViewManager,ReactPackage}}.generated.kt + android/build.gradle",
                ctx.android_package.replace('.', "/")
            ),
            "package.json (with RN codegenConfig)".to_owned(),
        ],
    )
}

/// Formats the deterministic `--dry-run` plan for `--target nitro-ui-pkg`.
pub(crate) fn format_nitro_ui_pkg_plan(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    plan: &ResolvedBuildPlan,
    platforms: &ExportPlatformSelection,
) -> String {
    format_mobile_pkg_plan(
        "nitro-ui-pkg (margelo/nitro-ui bare, zero React Native, zero Jetpack Compose)",
        app,
        sdk_root,
        manifest,
        ctx,
        plan,
        platforms,
        &[
            "src/specs/Native<Name>.nitro.ts + src/<Name>.ts + src/index.ts".to_owned(),
            "ios/HybridNative<Name>.swift + Package.swift (plain UIView, no NVE_WITH_RN_FABRIC)".to_owned(),
            format!(
                "android/src/main/java/{}/HybridNative<Name>.kt + android/build.gradle",
                ctx.android_package.replace('.', "/")
            ),
            "nitro.json (environment: bare) + package.json (#nitro/* imports)".to_owned(),
        ],
    )
}

#[allow(clippy::too_many_arguments)]
fn format_mobile_pkg_plan(
    heading: &str,
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    plan: &ResolvedBuildPlan,
    platforms: &ExportPlatformSelection,
    codegen_outputs: &[String],
) -> String {
    let profile = if plan.release { "release" } else { "debug" };
    let mut out = format!(
        "Native View Engine — Export Package Plan ({heading})\n  app:        {} (lib={})\n  spec:       {}\n  views:      {}\n  package:    {}@{}\n  ios_module: {}\n  android:    {}\n  modules:    {}\n  platforms:  {}\n  sdk_root:   {}\n  profile:    {profile}\n  out_dir:    {}\n\n",
        app.package_name,
        app.lib_name,
        ctx.spec_path.display(),
        ctx.view_names().join(", "),
        ctx.npm_package_name,
        ctx.version,
        ctx.ios_module_name,
        ctx.android_package,
        modules_cache_key(&app.host_modules),
        platforms.summary_label(),
        sdk_root.path().display(),
        plan.out_dir.display(),
    );

    out.push_str("[1/4] Codegen & package manifests\n");
    for line in codegen_outputs {
        out.push_str(&format!("  emit {}/{line}\n", plan.out_dir.display()));
    }
    out.push('\n');

    out.push_str("[2/4] Stage shared native host sources\n");
    out.push_str(&format!(
        "  ios     {}/ios/nve-host (apple-common, ios-shell/RCTNveComponentView, host-cxx/include)\n",
        plan.out_dir.display()
    ));
    out.push_str(&format!(
        "  android {}/android/src/main/java (host-java + host-android NveAndroidViewSurface)\n\n",
        plan.out_dir.display()
    ));

    out.push_str("[3/4] iOS XCFramework\n");
    if platforms.has_ios() {
        let min_ios = manifest.apple.min_ios.as_str();
        for (enabled, triple) in [
            (platforms.ios_sim, IOS_SIM_RUST_TARGET),
            (platforms.ios_device, IOS_DEVICE_RUST_TARGET),
        ] {
            if !enabled {
                continue;
            }
            let app_cmd =
                ios_app_staticlib_spec(app, triple, plan.release, None, min_ios).cargo_args().join(" ");
            let rt_cmd = ios_runtime_staticlib_spec(
                sdk_root.path(),
                &app.target_directory,
                triple,
                plan.release,
                None,
                min_ios,
            )
            .cargo_args()
            .join(" ");
            out.push_str(&format!("  cmd  cargo {app_cmd}\n"));
            out.push_str(&format!("  cmd  cargo {rt_cmd}\n"));
            out.push_str(&format!(
                "  cmd  libtool -static -o <slice>/lib{}.a <app.a> <nve_runtime.a>\n",
                ctx.ios_module_name
            ));
        }
        out.push_str(&format!(
            "  cmd  xcodebuild -create-xcframework ... -output {}/ios/{}.xcframework\n\n",
            plan.out_dir.display(),
            ctx.ios_module_name
        ));
    } else {
        out.push_str("  skip (iOS not selected in --platforms)\n\n");
    }

    out.push_str("[4/4] Android JNI libraries\n");
    if platforms.android_abis.is_empty() {
        out.push_str("  skip (Android not selected in --platforms)\n");
    } else {
        let ndk = discover_android_ndk().unwrap_or_else(|| PathBuf::from("<ANDROID_NDK_HOME>"));
        for &abi in &platforms.android_abis {
            let build_dir =
                android_host_cache_dir(&app.target_directory, abi, plan.release, &app.host_modules);
            let rt_lib = app
                .target_directory
                .join(abi.rust_triple())
                .join(profile)
                .join("libnve_runtime.a");
            let cfg = android_cmake_configure_args(
                &sdk_root.path().join("hosts").join("android-shell"),
                &build_dir,
                &ndk,
                abi,
                manifest.android.min_sdk,
                plan.release,
                &app.host_modules,
                &rt_lib,
                true,
            );
            out.push_str(&format!("  abi  {} ({})\n", abi.jni_dir(), abi.rust_triple()));
            out.push_str(&format!(
                "  cmd  cargo build -p {} --target {}{}\n",
                app.package_name,
                abi.rust_triple(),
                if plan.release { " --release" } else { "" }
            ));
            out.push_str(&format!("  cmd  cmake {}\n", cfg.join(" ")));
            out.push_str(&format!(
                "  out  {}/android/src/main/jniLibs/{}/{{libnve_android_shell.so,lib{}.so}}\n",
                plan.out_dir.display(),
                abi.jni_dir(),
                ctx.primary_view_snake
            ));
        }
    }
    out
}

/// Executes a live `--target rn-pkg` build into `out_dir`.
pub(crate) fn build_rn_pkg(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
) -> Result<BuiltExportPackage, String> {
    prepare_clean_out_dir(out_dir)?;
    println!("==> Ensuring generated ABI headers and Java/Swift host files...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    println!("==> Generating React Native Fabric wrappers...");
    let pkg_path = ctx.android_package.replace('.', "/");
    for view in &ctx.spec.views {
        let out = nve_codegen::generate_export_rn(&ctx.spec, view)
            .map_err(|e| format!("export_rn failed for '{}': {e}", view.name))?;
        write_text_file(
            &out_dir.join("src").join(&out.native_component_ts.relative_path),
            &out.native_component_ts.content,
        )?;
        write_text_file(
            &out_dir.join("ios").join(&out.ios_component_view_mm.relative_path),
            &out.ios_component_view_mm.content,
        )?;
        let android_java = out_dir.join("android/src/main/java").join(&pkg_path);
        write_text_file(
            &android_java.join(&out.android_view_manager_kt.relative_path),
            &out.android_view_manager_kt.content,
        )?;
        write_text_file(
            &android_java.join(&out.android_react_package_kt.relative_path),
            &out.android_react_package_kt.content,
        )?;
    }

    write_text_file(&out_dir.join("src/index.ts"), &emit_rn_pkg_index_ts(&ctx.spec))?;
    write_text_file(&out_dir.join("package.json"), &emit_rn_pkg_package_json(ctx)?)?;
    write_text_file(
        &out_dir.join(format!("{}.podspec", ctx.ios_module_name)),
        &emit_rn_podspec(ctx, manifest),
    )?;
    write_text_file(
        &out_dir.join("android/build.gradle"),
        &emit_rn_android_build_gradle(ctx, manifest),
    )?;
    write_text_file(
        &out_dir.join("android/src/main/AndroidManifest.xml"),
        &emit_android_library_manifest_xml(ctx),
    )?;

    stage_shared_mobile_hosts(sdk_root.path(), out_dir, false)?;
    let notes = build_mobile_native_libs(app, sdk_root, manifest, ctx, out_dir, release, platforms)?;

    Ok(BuiltExportPackage {
        target: BuildTarget::RnPkg,
        out_dir: out_dir.to_path_buf(),
        package_name: ctx.npm_package_name.clone(),
        version: ctx.version.clone(),
        views: ctx.spec.views.iter().map(|v| v.name.clone()).collect(),
        notes,
    })
}

/// Executes a live `--target nitro-ui-pkg` build into `out_dir`.
pub(crate) fn build_nitro_ui_pkg(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    manifest: &NveManifest,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
    platforms: &ExportPlatformSelection,
) -> Result<BuiltExportPackage, String> {
    prepare_clean_out_dir(out_dir)?;
    println!("==> Ensuring generated ABI headers and Java/Swift host files...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    println!("==> Generating margelo/nitro-ui bare wrappers...");
    let bundle = nve_codegen::export_target(&ctx.spec, ExportTarget::NitroUi)
        .map_err(|e| format!("export_nitro_ui failed: {e}"))?;
    for file in &bundle.files {
        if file.relative_path == "nitro.json" {
            let patched = patch_nitro_json_module_name(&file.content, &ctx.ios_module_name)?;
            write_text_file(&out_dir.join("nitro.json"), &patched)?;
        } else {
            write_text_file(&out_dir.join(&file.relative_path), &file.content)?;
        }
    }

    write_text_file(&out_dir.join("src/index.ts"), &emit_nitro_pkg_index_ts(&ctx.spec))?;
    write_text_file(&out_dir.join("package.json"), &emit_nitro_pkg_package_json(ctx)?)?;
    write_text_file(
        &out_dir.join("Package.swift"),
        &emit_nitro_package_swift(ctx, manifest),
    )?;
    write_text_file(
        &out_dir.join("android/build.gradle"),
        &emit_nitro_android_build_gradle(ctx, manifest),
    )?;
    write_text_file(
        &out_dir.join("android/src/main/AndroidManifest.xml"),
        &emit_android_library_manifest_xml(ctx),
    )?;

    stage_shared_mobile_hosts(sdk_root.path(), out_dir, true)?;
    let notes = build_mobile_native_libs(app, sdk_root, manifest, ctx, out_dir, release, platforms)?;

    Ok(BuiltExportPackage {
        target: BuildTarget::NitroUiPkg,
        out_dir: out_dir.to_path_buf(),
        package_name: ctx.npm_package_name.clone(),
        version: ctx.version.clone(),
        views: ctx.spec.views.iter().map(|v| v.name.clone()).collect(),
        notes,
    })
}

fn prepare_clean_out_dir(out_dir: &Path) -> Result<(), String> {
    if out_dir.exists() {
        fs::remove_dir_all(out_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", out_dir.display()))?;
    }
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))
}

fn stage_shared_mobile_hosts(
    sdk_root: &Path,
    out_dir: &Path,
    include_swift_host: bool,
) -> Result<(), String> {
    println!("==> Staging shared Apple & pure-Android host runtime sources...");
    let ios_host = out_dir.join("ios/nve-host");
    copy_tree_filtered(&sdk_root.join("hosts/apple-common"), &ios_host.join("apple-common"), &|p| {
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            return !matches!(name, "Tests" | "tests" | "build" | ".build");
        }
        matches!(
            p.extension().and_then(|e| e.to_str()),
            Some("h" | "hpp" | "m" | "mm" | "modulemap")
        )
    })?;
    for f in ["RCTNveComponentView.h", "RCTNveComponentView.mm"] {
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell").join(f),
            &ios_host.join("ios-shell").join(f),
        )?;
    }
    copy_tree_filtered(
        &sdk_root.join("packages/core/host-cxx/include"),
        &ios_host.join("include"),
        &|p| {
            p.is_dir()
                || matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("h" | "hpp" | "modulemap")
                )
        },
    )?;
    if include_swift_host {
        copy_tree_filtered(
            &sdk_root.join("packages/core/host-swift/Sources/NveHost"),
            &ios_host.join("host-swift"),
            &|p| p.is_dir() || p.extension().and_then(|e| e.to_str()) == Some("swift"),
        )?;
    }

    let android_java = out_dir.join("android/src/main/java");
    for src_root in [
        sdk_root.join("packages/core/host-java/src/main/java"),
        sdk_root.join("packages/core/host-android/src/main/java"),
    ] {
        copy_tree_filtered(&src_root, &android_java, &|p| {
            p.is_dir() || matches!(p.extension().and_then(|e| e.to_str()), Some("java" | "kt"))
        })?;
    }
    Ok(())
}
