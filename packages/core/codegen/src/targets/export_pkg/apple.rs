//! Shared Apple export anchor (`NvExportAnchor.{h,m}`) and dynamic `.framework` `Info.plist`
//! emitters.

use askama::Template;

use crate::error::CodegenError;
use crate::naming::escape_c_like_string;
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::export_common::{ios_core_framework_name, nitro_ios_anchor_fn};

use super::{
    IosFrameworkPlistMeta, render_template, sanitize_ios_bundle_id, sanitize_ios_short_version,
    xml_escape,
};

#[derive(Template)]
#[template(path = "export_pkg/apple/Anchor.h", escape = "none")]
struct AppleExportAnchorHTemplate {
    anchors: Vec<String>,
}

struct ExportAnchorEntry {
    anchor: String,
    symbol: String,
}

#[derive(Template)]
#[template(path = "export_pkg/apple/Anchor.m.tmpl", escape = "none")]
struct AppleExportAnchorMTemplate {
    framework_name: String,
    entries: Vec<ExportAnchorEntry>,
}

#[derive(Template)]
#[template(path = "export_pkg/apple/Info.plist", escape = "none")]
struct IosFrameworkInfoPlistTemplate {
    framework_name: String,
    bundle_id: String,
    version: String,
    min_ios: String,
    platform_name: String,
}

/// Emits `NvExportAnchor.h` declaring C anchor functions returning each view's `nv_get_interface*`
/// function pointer (never anchors `nv_runtime_get_interface`).
pub fn emit_apple_export_anchor_h(spec: &HybridFileSpec) -> Result<String, CodegenError> {
    let anchors = spec
        .views
        .iter()
        .map(|v| nitro_ios_anchor_fn(&v.name))
        .collect();
    render_template(
        &AppleExportAnchorHTemplate { anchors },
        "export_pkg/apple/Anchor.h",
    )
}

/// Emits `NvExportAnchor.m` resolving each view's `<vtable_sym>` from its own isolated dynamic
/// `<Mod>Core.framework` via `dlopen(RTLD_NOW | RTLD_LOCAL)` + `dlsym` (cached with `dispatch_once`).
pub fn emit_apple_export_anchor_m(
    spec: &HybridFileSpec,
    ios_module_name: &str,
) -> Result<String, CodegenError> {
    let framework_name = escape_c_like_string(&ios_core_framework_name(ios_module_name));
    let entries = spec
        .views
        .iter()
        .map(|view| ExportAnchorEntry {
            anchor: nitro_ios_anchor_fn(&view.name),
            symbol: escape_c_like_string(&view.vtable_symbol(spec)),
        })
        .collect();
    render_template(
        &AppleExportAnchorMTemplate {
            framework_name,
            entries,
        },
        "export_pkg/apple/Anchor.m.tmpl",
    )
}

/// Emits a minimal valid `Info.plist` for a dynamic iOS `.framework` slice inside an `.xcframework`.
pub fn emit_ios_framework_info_plist(
    meta: &IosFrameworkPlistMeta<'_>,
) -> Result<String, CodegenError> {
    let clean_bundle_id = sanitize_ios_bundle_id(meta.bundle_id);
    let clean_version = sanitize_ios_short_version(meta.version);
    render_template(
        &IosFrameworkInfoPlistTemplate {
            framework_name: xml_escape(meta.framework_name),
            bundle_id: xml_escape(&clean_bundle_id),
            version: xml_escape(clean_version),
            min_ios: xml_escape(meta.min_ios),
            platform_name: xml_escape(meta.platform_name),
        },
        "export_pkg/apple/Info.plist",
    )
}
