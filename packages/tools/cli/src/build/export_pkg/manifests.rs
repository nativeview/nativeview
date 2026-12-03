//! Thin CLI adapter over `nve_codegen::targets::export_pkg` manifest/anchor emitters plus
//! `nitro.json` module-name normalization.

use serde_json::Value;

use nve_cli::manifest::NveManifest;
use nve_codegen::{
    ExportPackageMeta, HybridFileSpec, emit_android_library_manifest_xml as cg_android_manifest,
    emit_apple_export_anchor_h as cg_anchor_h, emit_apple_export_anchor_m as cg_anchor_m,
    emit_nitro_android_build_gradle as cg_nitro_gradle,
    emit_nitro_package_swift as cg_nitro_package_swift, emit_nitro_pkg_index_ts as cg_nitro_index,
    emit_nitro_pkg_package_json as cg_nitro_pkg_json,
    emit_rn_android_build_gradle as cg_rn_gradle, emit_rn_pkg_index_ts as cg_rn_index,
    emit_rn_pkg_package_json as cg_rn_pkg_json, emit_rn_podspec as cg_rn_podspec,
    emit_web_pkg_index_ts as cg_web_index, emit_web_pkg_package_json as cg_web_pkg_json,
    emit_web_pkg_tsconfig_json as cg_web_tsconfig,
};

use super::ExportContext;

fn export_meta(ctx: &ExportContext) -> ExportPackageMeta<'_> {
    ExportPackageMeta {
        npm_package_name: &ctx.npm_package_name,
        version: &ctx.version,
        primary_view_name: &ctx.primary_view_name,
        ios_module_name: &ctx.ios_module_name,
        android_package: &ctx.android_package,
    }
}

pub(crate) fn emit_web_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    cg_web_index(spec).map_err(|e| e.to_string())
}

pub(crate) fn emit_web_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    cg_web_pkg_json(&export_meta(ctx)).map_err(|e| e.to_string())
}

pub(crate) fn emit_web_pkg_tsconfig_json() -> Result<String, String> {
    cg_web_tsconfig().map_err(|e| e.to_string())
}

pub(crate) fn emit_rn_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    cg_rn_index(spec).map_err(|e| e.to_string())
}

pub(crate) fn emit_rn_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    cg_rn_pkg_json(&ctx.spec, &export_meta(ctx)).map_err(|e| e.to_string())
}

pub(crate) fn emit_rn_podspec(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    cg_rn_podspec(&ctx.ios_module_name, manifest.apple.resolved_rn_min_ios())
        .map_err(|e| e.to_string())
}

pub(crate) fn emit_rn_android_build_gradle(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    cg_rn_gradle(
        &ctx.android_package,
        manifest.android.min_sdk,
        manifest.android.target_sdk,
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn emit_android_library_manifest_xml() -> Result<String, String> {
    cg_android_manifest().map_err(|e| e.to_string())
}

pub(crate) fn emit_nitro_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    cg_nitro_index(spec).map_err(|e| e.to_string())
}

pub(crate) fn emit_nitro_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    cg_nitro_pkg_json(&export_meta(ctx)).map_err(|e| e.to_string())
}

pub(crate) fn emit_nitro_package_swift(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    cg_nitro_package_swift(
        &ctx.spec,
        &ctx.ios_module_name,
        manifest.apple.resolved_nitro_min_ios(),
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn emit_nitro_android_build_gradle() -> Result<String, String> {
    cg_nitro_gradle().map_err(|e| e.to_string())
}

pub(crate) fn emit_apple_export_anchor_h(ctx: &ExportContext) -> Result<String, String> {
    cg_anchor_h(&ctx.spec).map_err(|e| e.to_string())
}

pub(crate) fn emit_apple_export_anchor_m(ctx: &ExportContext) -> Result<String, String> {
    cg_anchor_m(&ctx.spec).map_err(|e| e.to_string())
}

/// Normalizes `nitro.json` emitted by `nve-codegen` so both `apple.moduleName` and
/// `android.cxxLibName` match `[export].ios_module_name`.
pub(crate) fn patch_nitro_json_module_name(
    raw_json: &str,
    ios_module_name: &str,
) -> Result<String, String> {
    let mut parsed: Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("generated nitro.json is invalid JSON: {e}"))?;
    if let Some(apple) = parsed.get_mut("apple").and_then(Value::as_object_mut) {
        apple.insert("moduleName".to_owned(), Value::String(ios_module_name.to_owned()));
    }
    if let Some(android) = parsed.get_mut("android").and_then(Value::as_object_mut) {
        android.insert("cxxLibName".to_owned(), Value::String(ios_module_name.to_owned()));
    }
    serde_json::to_string_pretty(&parsed)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize JSON manifest: {e}"))
}
