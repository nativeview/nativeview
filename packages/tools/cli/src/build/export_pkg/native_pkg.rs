//! Shared mobile package builders & `--dry-run` planners for `--target rn-pkg` (React Native
//! Fabric) and `--target nitro-ui-pkg` (`margelo/nitro-ui` 0.3.0 `"environment": "bare"`).

use std::path::{Path, PathBuf};

use nve_cli::manifest::NveManifest;
use nve_codegen::ExportTarget;

use super::manifests::{
    emit_android_library_manifest_xml, emit_nitro_android_build_gradle,
    emit_nitro_apple_umbrella_h, emit_nitro_export_anchor_h,
    emit_nitro_export_anchor_m, emit_nitro_package_swift, emit_nitro_pkg_index_ts,
    emit_nitro_pkg_package_json, emit_rn_android_build_gradle, emit_rn_pkg_index_ts,
    emit_rn_pkg_package_json, emit_rn_podspec, patch_nitro_json_module_name,
};
use super::native_libs::{
    android_cmake_configure_args, android_host_cache_dir, build_mobile_native_libs,
    discover_android_ndk, has_rust_target_installed, ios_combined_staticlib_spec,
    ios_xcf_bridge_dir, ios_xcf_staticlib_stem, ios_xcf_target_dir, IOS_DEVICE_RUST_TARGET,
    IOS_SIM_X86_64_RUST_TARGET,
};
use super::{
    copy_tree_filtered, prepare_clean_out_dir, write_text_file, BuiltExportPackage, ExportContext,
    ExportPlatformSelection,
};
use crate::build::host_cache::modules_cache_key;
use crate::build::apple::ios_bundle::IOS_SIM_RUST_TARGET;
use crate::build::pipeline::{BuildTarget, ResolvedBuildPlan};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::{AppContext, NveSdkRoot};

/// Optional host modules bundled by staged Apple/Android export packages out of the box.
const SUPPORTED_EXPORT_HOST_MODULES: &[&str] = &["canvas", "svg"];

fn validate_export_host_modules(app: &AppContext, target: BuildTarget) -> Result<(), String> {
    let unsupported: Vec<&str> = app
        .host_modules
        .iter()
        .map(String::as_str)
        .filter(|m| !SUPPORTED_EXPORT_HOST_MODULES.contains(m))
        .collect();
    if !unsupported.is_empty() {
        return Err(format!(
            "--target {} does not yet bundle optional native host module(s): {} (supported: {})",
            target.as_str(),
            unsupported.join(", "),
            SUPPORTED_EXPORT_HOST_MODULES.join(", ")
        ));
    }
    Ok(())
}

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
        manifest.apple.resolved_rn_min_ios(),
        ctx,
        plan,
        platforms,
        &[
            "src/<Name>NativeComponent.ts + src/index.ts".to_owned(),
            format!(
                "ios/<Name>ComponentView.generated.mm + {}.podspec (NVE_WITH_RN_FABRIC=1)",
                ctx.ios_module_name
            ),
            format!(
                "android/src/main/java/{}/<Name>{{ViewManager,ReactPackage}}.generated.kt + android/build.gradle",
                ctx.android_package.replace('.', "/")
            ),
            format!(
                "package.json (with RN codegenConfig name={})",
                nve_codegen::rn_codegen_spec_name(&ctx.spec)
            ),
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
    let nitro_pkg = format!(
        "com.margelo.nitro.{}",
        ctx.android_package
            .strip_prefix("com.margelo.nitro.")
            .unwrap_or(&ctx.android_package)
    );
    format_mobile_pkg_plan(
        "nitro-ui-pkg (margelo/nitro-ui bare, zero React Native, zero Jetpack Compose)",
        app,
        sdk_root,
        manifest,
        manifest.apple.resolved_nitro_min_ios(),
        ctx,
        plan,
        platforms,
        &[
            "src/specs/Native<Name>.nitro.ts + src/<Name>.ts + src/index.ts".to_owned(),
            "ios/HybridNative<Name>.swift + Package.swift (plain UIView, no NVE_WITH_RN_FABRIC)".to_owned(),
            format!(
                "android/src/main/java/{}/HybridNative<Name>.kt + android/build.gradle",
                nitro_pkg.replace('.', "/")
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
    min_ios: &str,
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
        "  ios     {}/ios/nve-host (packages/backends/apple, ios-shell/RCTNveComponentView, host-cxx + canvas/svg headers)\n",
        plan.out_dir.display()
    ));
    out.push_str(&format!(
        "  android {}/android/src/main/java (host-java + backends/android NveAndroidViewSurface)\n\n",
        plan.out_dir.display()
    ));

    out.push_str("[3/4] iOS XCFramework (single combined staticlib shim)\n");
    if platforms.has_ios() {
        let bridge_dir = ios_xcf_bridge_dir(&app.target_directory, app, min_ios);
        let xcf_target_dir = ios_xcf_target_dir(&app.target_directory, min_ios);
        let has_x64_sim =
            platforms.ios_sim && has_rust_target_installed(IOS_SIM_X86_64_RUST_TARGET, &app.workspace_root);
        for (enabled, triple) in [
            (platforms.ios_sim, IOS_SIM_RUST_TARGET),
            (has_x64_sim, IOS_SIM_X86_64_RUST_TARGET),
            (platforms.ios_device, IOS_DEVICE_RUST_TARGET),
        ] {
            if !enabled {
                continue;
            }
            let combined_cmd = ios_combined_staticlib_spec(
                &bridge_dir,
                &ctx.ios_module_name,
                &xcf_target_dir,
                triple,
                plan.release,
                None,
                min_ios,
            )
            .cargo_args()
            .join(" ");
            out.push_str(&format!("  cmd  cargo {combined_cmd}\n"));
        }
        if has_x64_sim {
            let lib_stem = ios_xcf_staticlib_stem(&ctx.ios_module_name);
            out.push_str(&format!(
                "  cmd  lipo -create ... -output {}/universal-sim/lib{lib_stem}.a\n",
                bridge_dir.display()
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
                ctx.crate_lib_stem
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
    validate_export_host_modules(app, BuildTarget::RnPkg)?;
    prepare_clean_out_dir(out_dir, app, sdk_root)?;
    println!("==> Ensuring generated ABI headers and Java/Swift host files...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    println!("==> Generating React Native Fabric wrappers...");
    let pkg_path = ctx.android_package.replace('.', "/");
    let android_java = out_dir.join("android/src/main/java").join(&pkg_path);
    for view in &ctx.spec.views {
        let out = nve_codegen::generate_export_rn(&ctx.spec, view)
            .map_err(|e| format!("export_rn failed for '{}': {e}", view.name))?;
        // `react-native-codegen` matches strictly `^.*NativeComponent\.(ts|tsx|js|jsx)$`.
        write_text_file(
            &out_dir.join("src").join(format!("{}NativeComponent.ts", view.name)),
            &out.native_component_ts.content,
        )?;
        write_text_file(
            &out_dir.join("ios").join(&out.ios_component_view_mm.relative_path),
            &out.ios_component_view_mm.content,
        )?;
        write_text_file(
            &android_java.join(&out.android_view_manager_kt.relative_path),
            &out.android_view_manager_kt.content,
        )?;
    }
    let (pkg_file, pkg_content) =
        nve_codegen::targets::kotlin_java::export_rn_android::emit_android_combined_react_package_kt(
            &ctx.spec,
        );
    write_text_file(&android_java.join(pkg_file), &pkg_content)?;

    write_text_file(&out_dir.join("src/index.ts"), &emit_rn_pkg_index_ts(&ctx.spec)?)?;
    write_text_file(&out_dir.join("package.json"), &emit_rn_pkg_package_json(ctx)?)?;
    write_text_file(
        &out_dir.join(format!("{}.podspec", ctx.ios_module_name)),
        &emit_rn_podspec(ctx, manifest)?,
    )?;
    write_text_file(
        &out_dir.join("android/build.gradle"),
        &emit_rn_android_build_gradle(ctx, manifest)?,
    )?;
    write_text_file(
        &out_dir.join("android/src/main/AndroidManifest.xml"),
        &emit_android_library_manifest_xml()?,
    )?;

    stage_shared_mobile_hosts(sdk_root.path(), out_dir, ctx, false)?;
    let notes = build_mobile_native_libs(
        app,
        sdk_root,
        manifest,
        ctx,
        out_dir,
        release,
        platforms,
        manifest.apple.resolved_rn_min_ios(),
    )?;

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
    validate_export_host_modules(app, BuildTarget::NitroUiPkg)?;
    prepare_clean_out_dir(out_dir, app, sdk_root)?;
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

    write_text_file(&out_dir.join("src/index.ts"), &emit_nitro_pkg_index_ts(&ctx.spec)?)?;
    write_text_file(&out_dir.join("package.json"), &emit_nitro_pkg_package_json(ctx)?)?;
    write_text_file(
        &out_dir.join("Package.swift"),
        &emit_nitro_package_swift(ctx, manifest)?,
    )?;
    write_text_file(
        &out_dir.join("android/build.gradle"),
        &emit_nitro_android_build_gradle()?,
    )?;

    stage_shared_mobile_hosts(sdk_root.path(), out_dir, ctx, true)?;
    let notes = build_mobile_native_libs(
        app,
        sdk_root,
        manifest,
        ctx,
        out_dir,
        release,
        platforms,
        manifest.apple.resolved_nitro_min_ios(),
    )?;

    Ok(BuiltExportPackage {
        target: BuildTarget::NitroUiPkg,
        out_dir: out_dir.to_path_buf(),
        package_name: ctx.npm_package_name.clone(),
        version: ctx.version.clone(),
        views: ctx.spec.views.iter().map(|v| v.name.clone()).collect(),
        notes,
    })
}

fn stage_shared_mobile_hosts(
    sdk_root: &Path,
    out_dir: &Path,
    ctx: &ExportContext,
    nitro_swiftpm: bool,
) -> Result<(), String> {
    println!("==> Staging shared Apple & pure-Android host runtime sources...");
    let ios_host = out_dir.join("ios/nve-host");
    copy_tree_filtered(&sdk_root.join("packages/backends/apple"), &ios_host.join("apple"), &|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            return !matches!(name, "Tests" | "tests" | ".build" | "build");
        }
        // Exclude macOS AppKit-only sources from iOS RN/NitroUI packages.
        if name.starts_with("NveAppKitSurfaceView")
            || name.starts_with("NveMacInputField")
            || name.starts_with("NveMacLabelField")
        {
            return false;
        }
        // In SwiftPM (`nitro-ui-pkg`), public ObjC headers are unified under `public-headers/`.
        if nitro_swiftpm
            && matches!(name, "NveAppleComponentViewBase.h" | "NveUiKitSurfaceView.h")
        {
            return false;
        }
        matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp" | "m" | "mm"))
    })?;

    if nitro_swiftpm {
        let pub_headers = ios_host.join("public-headers");
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNveComponentView.h"),
            &pub_headers.join("RCTNveComponentView.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("packages/backends/apple/NveUiKitSurfaceView.h"),
            &pub_headers.join("NveUiKitSurfaceView.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("packages/backends/apple/NveAppleComponentViewBase.h"),
            &pub_headers.join("NveAppleComponentViewBase.h"),
        )?;
        copy_file_ensuring_parent(
            &sdk_root.join("hosts/ios-shell/RCTNveComponentView.mm"),
            &ios_host.join("ios-shell/RCTNveComponentView.mm"),
        )?;
        write_text_file(&pub_headers.join("NveAppleHost.h"), &emit_nitro_apple_umbrella_h()?)?;
        write_text_file(&pub_headers.join("NveExportAnchor.h"), &emit_nitro_export_anchor_h(ctx)?)?;
        write_text_file(
            &ios_host.join("ios-shell/NveExportAnchor.m"),
            &emit_nitro_export_anchor_m(ctx)?,
        )?;
    } else {
        for f in ["RCTNveComponentView.h", "RCTNveComponentView.mm"] {
            copy_file_ensuring_parent(
                &sdk_root.join("hosts/ios-shell").join(f),
                &ios_host.join("ios-shell").join(f),
            )?;
        }
    }

    // Stage C/C++ host + canvas + svg headers WITHOUT `module.modulemap` so `module CNveAbi` is
    // defined strictly once (inside `<IosModuleName>.xcframework/.../Headers/module.modulemap`).
    let include_dst = ios_host.join("include");
    for hdr_root in [
        sdk_root.join("packages/core/host-cxx/include"),
        sdk_root.join("packages/modules/canvas/cxx/include"),
        sdk_root.join("packages/modules/svg/cxx/include"),
    ] {
        copy_tree_filtered(&hdr_root, &include_dst, &|p| {
            p.is_dir() || matches!(p.extension().and_then(|e| e.to_str()), Some("h" | "hpp"))
        })?;
    }

    if nitro_swiftpm {
        copy_tree_filtered(
            &sdk_root.join("packages/core/host-swift/Sources/NveHost"),
            &ios_host.join("host-swift"),
            &|p| p.is_dir() || p.extension().and_then(|e| e.to_str()) == Some("swift"),
        )?;
    }

    let android_java = out_dir.join("android/src/main/java");
    for src_root in [
        sdk_root.join("packages/core/host-java/src/main/java"),
        sdk_root.join("packages/backends/android/src/main/java"),
    ] {
        copy_tree_filtered(&src_root, &android_java, &|p| {
            p.is_dir() || matches!(p.extension().and_then(|e| e.to_str()), Some("java" | "kt"))
        })?;
    }
    Ok(())
}
