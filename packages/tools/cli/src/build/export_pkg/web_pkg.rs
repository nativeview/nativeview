//! Turnkey `--target web-pkg` builder: WASM cdylib + `wasm-bindgen --target web` +
//! `generate_export_web_component` + vendored `@nativeview/host` erasable TS runtime + npm manifests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::manifests::{
    emit_web_pkg_index_ts, emit_web_pkg_package_json, emit_web_pkg_tsconfig_json,
};
use super::{
    copy_tree_filtered, prepare_clean_out_dir, write_text_file, BuiltExportPackage, ExportContext,
};
use crate::build::pipeline::{app_wasm_spec, BuildTarget, ResolvedBuildPlan, WASM_TARGET};
use crate::cargo_env::{build_artifact, AppContext, NveSdkRoot};
use crate::web_shell;

/// Runs `wasm-bindgen --target web --out-dir <out_dir> --out-name <out_name> <wasm_input>`
/// emitting `.js`, `_bg.wasm`, and `.d.ts` bindings for embeddable npm web packages.
fn run_wasm_bindgen_web_pkg(
    wasm_bindgen_bin: &str,
    wasm_input: &Path,
    out_dir: &Path,
    out_name: &str,
) -> Result<(), String> {
    let status = Command::new(wasm_bindgen_bin)
        .args(["--target", "web", "--out-name", out_name, "--out-dir"])
        .arg(out_dir)
        .arg(wasm_input)
        .status()
        .map_err(|e| format!("failed to run '{wasm_bindgen_bin}': {e}"))?;
    if !status.success() {
        return Err(format!("'{wasm_bindgen_bin}' failed with {status}"));
    }
    Ok(())
}

/// Formats the deterministic `--dry-run` plan for `--target web-pkg`.
pub(crate) fn format_web_pkg_plan(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    ctx: &ExportContext,
    plan: &ResolvedBuildPlan,
) -> String {
    let profile = if plan.release { "release" } else { "debug" };
    let wasm_cmd = app_wasm_spec(app, plan.release).cargo_args().join(" ");
    let out_name = format!("{}_web", ctx.crate_lib_stem);
    let mut out = format!(
        "Native View Engine — Export Package Plan (web-pkg)\n  app:      {} (lib={})\n  spec:     {}\n  views:    {}\n  package:  {}@{}\n  sdk_root: {}\n  profile:  {profile}\n  out_dir:  {}\n\n",
        app.package_name,
        app.lib_name,
        ctx.spec_path.display(),
        ctx.view_names().join(", "),
        ctx.npm_package_name,
        ctx.version,
        sdk_root.path().display(),
        plan.out_dir.display(),
    );
    out.push_str(&format!("[1/4] WASM cdylib ({WASM_TARGET})\n  cmd  cargo {wasm_cmd}\n\n"));
    out.push_str(&format!(
        "[2/4] wasm-bindgen (--target web)\n  cmd  wasm-bindgen --target web --out-name {out_name} --out-dir {}/pkg <wasm>\n\n",
        plan.out_dir.display()
    ));
    out.push_str(&format!(
        "[3/4] Web Component + React TSX codegen\n  out  {}/src/ (<nve-*>.generated.js, .generated.d.ts, <Name>.generated.tsx, index.ts)\n\n",
        plan.out_dir.display()
    ));
    out.push_str(&format!(
        "[4/4] Stage @nativeview/host & package manifests\n  host {}/vendor/nve-host\n  pkg  {}/package.json\n  tsc  {}/tsconfig.json\n",
        plan.out_dir.display(),
        plan.out_dir.display(),
        plan.out_dir.display(),
    ));
    out
}

/// Executes a live `--target web-pkg` build into `out_dir`.
pub(crate) fn build_web_pkg(
    app: &AppContext,
    sdk_root: &NveSdkRoot,
    ctx: &ExportContext,
    out_dir: &Path,
    release: bool,
) -> Result<BuiltExportPackage, String> {
    if !app.has_web_feature {
        return Err(format!(
            "package '{}' does not declare a `[features] web` feature in {}",
            app.package_name,
            app.manifest_path.display()
        ));
    }
    let wasm_bindgen = web_shell::verify_wasm_bindgen_for(&app.workspace_root, sdk_root.path())?;
    web_shell::ensure_wasm32_target(&app.manifest_dir)?;

    println!("==> Ensuring generated @nativeview/host ABI TypeScript files...");
    crate::codegen::run_codegen_abi(sdk_root.path(), false)?;

    println!("==> Building '{}' for {WASM_TARGET} (--features web)...", app.package_name);
    let wasm_path = build_artifact(&app_wasm_spec(app, release))?;

    prepare_clean_out_dir(out_dir, app, sdk_root)?;
    let pkg_dir = out_dir.join("pkg");
    let src_dir = out_dir.join("src");
    fs::create_dir_all(&pkg_dir)
        .map_err(|e| format!("failed to create '{}': {e}", pkg_dir.display()))?;
    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("failed to create '{}': {e}", src_dir.display()))?;

    let wasm_out_name = format!("{}_web", ctx.crate_lib_stem);
    println!("==> Generating JS/WASM bindings ({wasm_out_name}.js)...");
    run_wasm_bindgen_web_pkg(&wasm_bindgen, &wasm_path, &pkg_dir, &wasm_out_name)?;

    println!("==> Generating Web Component + React TSX wrappers...");
    for view in &ctx.spec.views {
        let generated = nve_codegen::generate_export_web_component(&ctx.spec, view)
            .map_err(|e| format!("export_web_component failed for '{}': {e}", view.name))?;
        let element_js = generated.element_js.content.replace("from '@nativeview/host';", "from '#nve-host';");
        write_text_file(&src_dir.join(&generated.element_js.relative_path), &element_js)?;
        write_text_file(
            &src_dir.join(&generated.types_dts.relative_path),
            &generated.types_dts.content,
        )?;
        write_text_file(
            &src_dir.join(&generated.react_tsx.relative_path),
            &generated.react_tsx.content,
        )?;
    }
    write_text_file(&src_dir.join("index.ts"), &emit_web_pkg_index_ts(&ctx.spec)?)?;

    println!("==> Staging @nativeview/host erasable TypeScript runtime...");
    let host_ts_root = sdk_root.path().join("packages").join("core").join("host-ts");
    let vendor_host = out_dir.join("vendor").join("nve-host");
    stage_nve_host_ts(&host_ts_root, &vendor_host)?;

    write_text_file(&out_dir.join("package.json"), &emit_web_pkg_package_json(ctx)?)?;
    write_text_file(&out_dir.join("tsconfig.json"), &emit_web_pkg_tsconfig_json()?)?;

    Ok(BuiltExportPackage {
        target: BuildTarget::WebPkg,
        out_dir: out_dir.to_path_buf(),
        package_name: ctx.npm_package_name.clone(),
        version: ctx.version.clone(),
        views: ctx.spec.views.iter().map(|v| v.name.clone()).collect(),
        notes: vec![format!("wasm: {}/{wasm_out_name}.js", pkg_dir.display())],
    })
}

fn stage_nve_host_ts(host_ts_root: &Path, dst: &Path) -> Result<(), String> {
    let pkg_json = host_ts_root.join("package.json");
    if !pkg_json.is_file() {
        return Err(format!("@nativeview/host package.json not found at '{}'", pkg_json.display()));
    }
    fs::create_dir_all(dst).map_err(|e| format!("failed to create '{}': {e}", dst.display()))?;
    fs::copy(&pkg_json, dst.join("package.json")).map_err(|e| {
        format!("failed to copy '{}' -> '{}': {e}", pkg_json.display(), dst.display())
    })?;
    let src_dir: PathBuf = host_ts_root.join("src");
    copy_tree_filtered(&src_dir, &dst.join("src"), &|p| {
        if p.is_dir() {
            return true;
        }
        p.extension().and_then(|e| e.to_str()) == Some("ts")
    })
}
