//! Pure, deterministic package manifest, entrypoint, Apple export anchor, and dynamic iOS
//! `.framework` `Info.plist` emitters for `web-pkg`, `rn-pkg`, and `nitro-ui-pkg`.
//!
//! Backed by compile-time checked Askama templates under `packages/core/codegen/templates/export_pkg/`.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt::Write as _;

use askama::Template;

use crate::error::CodegenError;
use crate::naming::{escape_c_like_string, to_pascal_case, web_component_tag};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::export_common::{
    event_stem_pascal, ios_core_framework_name, nitro_ios_anchor_fn, rn_codegen_spec_name,
};

fn render_template(template: &impl Template, label: &str) -> Result<String, CodegenError> {
    let mut out = template
        .render()
        .map_err(|e| CodegenError::validation(format!("failed to render {label} template: {e}")))?;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if out.contains('\r') {
        return Err(CodegenError::validation(format!(
            "rendered {label} template contains a carriage return"
        )));
    }
    Ok(out)
}

/// Encodes `value` as a valid RFC 8259 JSON string literal without depending on `serde_json`.
fn json_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Escapes XML special characters for plist/manifest attribute and element text.
pub fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Sanitizes an Apple `CFBundleIdentifier` by replacing `_` (and any non-RFC-1034 character) with `-`.
fn sanitize_ios_bundle_id(bundle_id: &str) -> String {
    bundle_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

/// Strips semver pre-release (`-...`) and build metadata (`+...`) for Apple `CFBundleShortVersionString`.
fn sanitize_ios_short_version(version: &str) -> &str {
    version
        .split(['-', '+'])
        .next()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.split('.')
                    .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
        })
        .unwrap_or("0.1.0")
}

/// Common metadata for rendering an embeddable package manifest.
#[derive(Debug, Clone, Copy)]
pub struct ExportPackageMeta<'a> {
    /// Scoped or unscoped npm package name (e.g. `"@acme/nv-badge"`).
    pub npm_package_name: &'a str,
    /// SemVer package version string (e.g. `"0.1.0"`).
    pub version: &'a str,
    /// PascalCase name of the primary exported view component.
    pub primary_view_name: &'a str,
    /// iOS Swift / CocoaPods module name for the native framework.
    pub ios_module_name: &'a str,
    /// Android Kotlin/Java package identifier (e.g. `"io.github.nativeview.components"`).
    pub android_package: &'a str,
}

/// Metadata for rendering an iOS dynamic `.framework` `Info.plist`.
#[derive(Debug, Clone, Copy)]
pub struct IosFrameworkPlistMeta<'a> {
    /// Framework executable and bundle name (without `.framework`).
    pub framework_name: &'a str,
    /// Reverse-DNS `CFBundleIdentifier` (e.g. `"org.nativeview.BadgeCore"`).
    pub bundle_id: &'a str,
    /// Marketing and bundle version string (e.g. `"0.1.0"`).
    pub version: &'a str,
    /// Minimum supported iOS deployment target (e.g. `"16.0"`).
    pub min_ios: &'a str,
    /// Apple `CFBundleSupportedPlatforms` entry: `"iPhoneSimulator"` or `"iPhoneOS"`.
    pub platform_name: &'a str,
}

// ===========================================================================
// `web-pkg` manifests (thin package; depends on peer `@nativeview/web`)
// ===========================================================================

struct WebSingleViewEntry<'a> {
    name: &'a str,
    tag: String,
}

struct WebMultiViewEntry<'a> {
    name: &'a str,
    tag: String,
    value_exports: String,
    type_exports: String,
}

#[derive(Template)]
#[template(path = "export_pkg/web/index.ts", escape = "none")]
struct WebIndexTsTemplate<'a> {
    single_view: Option<WebSingleViewEntry<'a>>,
    views: Vec<WebMultiViewEntry<'a>>,
}

#[derive(Template)]
#[template(path = "export_pkg/web/package.json", escape = "none")]
struct WebPackageJsonTemplate {
    name: String,
    version: String,
    description: String,
}

#[derive(Template)]
#[template(path = "export_pkg/web/tsconfig.json", escape = "none")]
struct WebTsconfigJsonTemplate;

/// Emits `<pkg>/src/index.ts` re-exporting every custom element, React wrapper, and type.
/// Multi-view specs emit explicit non-colliding named exports so shared enums/structs avoid `TS2308`.
pub fn emit_web_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, CodegenError> {
    if spec.views.len() == 1 {
        let v = &spec.views[0];
        return render_template(
            &WebIndexTsTemplate {
                single_view: Some(WebSingleViewEntry {
                    name: &v.name,
                    tag: web_component_tag(&v.name),
                }),
                views: Vec::new(),
            },
            "export_pkg/web/index.ts",
        );
    }
    let mut exported_shared = BTreeSet::new();
    let mut views = Vec::with_capacity(spec.views.len());
    for view in &spec.views {
        let (enums, structs) = view.referenced_types(spec);
        let mut value_exports = vec![
            format!("{}Element", view.name),
            format!("define{}", view.name),
        ];
        for e in &enums {
            if exported_shared.insert(e.name.clone()) {
                value_exports.push(e.name.clone());
            }
        }
        let mut type_exports = vec![
            format!("{}Props", view.name),
            format!("{}EventMap", view.name),
        ];
        for ev in &view.events {
            if !ev.params.is_empty() {
                type_exports.push(format!("{}{}Detail", view.name, event_stem_pascal(&ev.name)));
            }
        }
        for s in &structs {
            if exported_shared.insert(s.name.clone()) {
                type_exports.push(s.name.clone());
            }
        }
        views.push(WebMultiViewEntry {
            name: &view.name,
            tag: web_component_tag(&view.name),
            value_exports: value_exports.join(", "),
            type_exports: type_exports.join(", "),
        });
    }
    render_template(
        &WebIndexTsTemplate {
            single_view: None,
            views,
        },
        "export_pkg/web/index.ts",
    )
}

/// Emits `<pkg>/package.json` for `--target web-pkg` declaring `@nativeview/web` as a peerDependency.
pub fn emit_web_pkg_package_json(meta: &ExportPackageMeta<'_>) -> Result<String, CodegenError> {
    let description = format!(
        "Embeddable NV Web Component & React package for {}",
        meta.primary_view_name
    );
    render_template(
        &WebPackageJsonTemplate {
            name: json_str(meta.npm_package_name),
            version: json_str(meta.version),
            description: json_str(&description),
        },
        "export_pkg/web/package.json",
    )
}

/// Emits `<pkg>/tsconfig.json` for strict typechecking of the generated `web-pkg`.
pub fn emit_web_pkg_tsconfig_json() -> Result<String, CodegenError> {
    render_template(&WebTsconfigJsonTemplate, "export_pkg/web/tsconfig.json")
}

// ===========================================================================
// `rn-pkg` manifests (thin Fabric package; depends on `@nativeview/rn`)
// ===========================================================================

struct RnIndexViewEntry<'a> {
    name: &'a str,
    has_methods: bool,
    event_types: Vec<String>,
    shared_types: String,
}

#[derive(Template)]
#[template(path = "export_pkg/rn/index.ts", escape = "none")]
struct RnIndexTsTemplate<'a> {
    single_view: Option<&'a str>,
    views: Vec<RnIndexViewEntry<'a>>,
}

struct RnComponentProviderEntry {
    view_name: String,
    component_view: String,
}

#[derive(Template)]
#[template(path = "export_pkg/rn/package.json", escape = "none")]
struct RnPackageJsonTemplate {
    name: String,
    version: String,
    description: String,
    podspec_file: String,
    codegen_name: String,
    ios_component_providers: Vec<RnComponentProviderEntry>,
    android_package: String,
}

#[derive(Template)]
#[template(path = "export_pkg/rn/podspec.rb", escape = "none")]
struct RnPodspecTemplate<'a> {
    mod_name: &'a str,
    min_ios: &'a str,
}

#[derive(Template)]
#[template(path = "export_pkg/rn/build.gradle", escape = "none")]
struct RnAndroidBuildGradleTemplate<'a> {
    ns: &'a str,
    min_sdk: u32,
    target_sdk: u32,
}

#[derive(Template)]
#[template(path = "export_pkg/rn/AndroidManifest.xml", escape = "none")]
struct AndroidLibraryManifestXmlTemplate;

/// Emits `<pkg>/src/index.ts` re-exporting every Fabric NativeComponent & Commands handle
/// (aliased exports for multi-view specs avoid `TS2308` collisions on `NativeProps`/`Commands`).
pub fn emit_rn_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, CodegenError> {
    if spec.views.len() == 1 {
        return render_template(
            &RnIndexTsTemplate {
                single_view: Some(&spec.views[0].name),
                views: Vec::new(),
            },
            "export_pkg/rn/index.ts",
        );
    }
    let mut exported_types = BTreeSet::new();
    let mut views = Vec::with_capacity(spec.views.len());
    for view in &spec.views {
        let event_types: Vec<String> = view
            .events
            .iter()
            .filter(|ev| !ev.params.is_empty())
            .map(|ev| {
                format!(
                    "{}Event",
                    to_pascal_case(ev.name.strip_prefix("on_").unwrap_or(&ev.name))
                )
            })
            .collect();
        let (enums, structs) = view.referenced_types(spec);
        let shared: Vec<&str> = enums
            .iter()
            .map(|e| e.name.as_str())
            .chain(structs.iter().map(|s| s.name.as_str()))
            .filter(|t| exported_types.insert((*t).to_owned()))
            .collect();
        views.push(RnIndexViewEntry {
            name: &view.name,
            has_methods: !view.methods.is_empty(),
            event_types,
            shared_types: shared.join(", "),
        });
    }
    render_template(
        &RnIndexTsTemplate {
            single_view: None,
            views,
        },
        "export_pkg/rn/index.ts",
    )
}

/// Emits `<pkg>/package.json` with React Native Fabric `codegenConfig` and `@nativeview/rn` peer.
pub fn emit_rn_pkg_package_json(
    spec: &HybridFileSpec,
    meta: &ExportPackageMeta<'_>,
) -> Result<String, CodegenError> {
    let codegen_name = rn_codegen_spec_name(spec);
    let ios_component_providers = spec
        .views
        .iter()
        .map(|view| RnComponentProviderEntry {
            view_name: json_str(&view.name),
            component_view: json_str(&format!("{}ComponentView", view.name)),
        })
        .collect();
    let description = format!(
        "Embeddable NV React Native Fabric package for {}",
        meta.primary_view_name
    );
    let podspec_file = format!("{}.podspec", meta.ios_module_name);
    render_template(
        &RnPackageJsonTemplate {
            name: json_str(meta.npm_package_name),
            version: json_str(meta.version),
            description: json_str(&description),
            podspec_file: json_str(&podspec_file),
            codegen_name: json_str(&codegen_name),
            ios_component_providers,
            android_package: json_str(meta.android_package),
        },
        "export_pkg/rn/package.json",
    )
}

/// Emits thin `<pkg>/<IosModuleName>.podspec` depending on `NativeViewReactNative`.
pub fn emit_rn_podspec(ios_module_name: &str, min_ios: &str) -> Result<String, CodegenError> {
    render_template(
        &RnPodspecTemplate {
            mod_name: ios_module_name,
            min_ios,
        },
        "export_pkg/rn/podspec.rb",
    )
}

/// Emits thin `<pkg>/android/build.gradle` depending on `:nativeview_rn` (zero Compose).
pub fn emit_rn_android_build_gradle(
    android_package: &str,
    min_sdk: u32,
    target_sdk: u32,
) -> Result<String, CodegenError> {
    render_template(
        &RnAndroidBuildGradleTemplate {
            ns: android_package,
            min_sdk,
            target_sdk,
        },
        "export_pkg/rn/build.gradle",
    )
}

/// Emits AGP 8+ clean library `<pkg>/android/src/main/AndroidManifest.xml`.
pub fn emit_android_library_manifest_xml() -> Result<String, CodegenError> {
    render_template(
        &AndroidLibraryManifestXmlTemplate,
        "export_pkg/rn/AndroidManifest.xml",
    )
}

// ===========================================================================
// `nitro-ui-pkg` manifests (thin bare package; depends on `@nativeview/nitro-ui`)
// ===========================================================================

struct NitroMultiViewEntry<'a> {
    name: &'a str,
    value_exports: String,
    type_exports: String,
}

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/index.ts", escape = "none")]
struct NitroIndexTsTemplate<'a> {
    single_view: Option<&'a str>,
    views: Vec<NitroMultiViewEntry<'a>>,
}

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/package.json", escape = "none")]
struct NitroPackageJsonTemplate {
    name: String,
    version: String,
    description: String,
}

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/Package.swift", escape = "none")]
struct NitroPackageSwiftTemplate<'a> {
    mod_name: &'a str,
    ios_plat: String,
    views: Vec<&'a str>,
}

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/build.gradle", escape = "none")]
struct NitroAndroidBuildGradleTemplate;

/// Emits `<pkg>/src/index.ts` re-exporting every Nitro UI view registration and typed spec.
/// Multi-view specs emit explicit non-colliding named exports so shared enums/structs avoid `TS2308`.
pub fn emit_nitro_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, CodegenError> {
    if spec.views.len() == 1 {
        return render_template(
            &NitroIndexTsTemplate {
                single_view: Some(&spec.views[0].name),
                views: Vec::new(),
            },
            "export_pkg/nitro_ui/index.ts",
        );
    }
    let mut exported_shared = BTreeSet::new();
    let mut views = Vec::with_capacity(spec.views.len());
    for view in &spec.views {
        let (enums, structs) = view.referenced_types(spec);
        let mut value_exports = vec![format!("Native{}", view.name)];
        for e in &enums {
            if exported_shared.insert(e.name.clone()) {
                value_exports.push(e.name.clone());
            }
        }
        let mut type_exports = Vec::new();
        for ev in &view.events {
            if !ev.params.is_empty() {
                type_exports.push(format!("{}{}Event", view.name, event_stem_pascal(&ev.name)));
            }
        }
        for s in &structs {
            if exported_shared.insert(s.name.clone()) {
                type_exports.push(s.name.clone());
            }
        }
        views.push(NitroMultiViewEntry {
            name: &view.name,
            value_exports: value_exports.join(", "),
            type_exports: type_exports.join(", "),
        });
    }
    render_template(
        &NitroIndexTsTemplate {
            single_view: None,
            views,
        },
        "export_pkg/nitro_ui/index.ts",
    )
}

/// Emits `<pkg>/package.json` matching `margelo/nitro-ui` 0.3.0 bare packages with `@nativeview/nitro-ui` peer.
pub fn emit_nitro_pkg_package_json(meta: &ExportPackageMeta<'_>) -> Result<String, CodegenError> {
    let description = format!(
        "Embeddable NV Nitro UI bare package for {}",
        meta.primary_view_name
    );
    render_template(
        &NitroPackageJsonTemplate {
            name: json_str(meta.npm_package_name),
            version: json_str(meta.version),
            description: json_str(&description),
        },
        "export_pkg/nitro_ui/package.json",
    )
}

fn swift_ios_platform_spec(min_ios: &str) -> String {
    // NitroUI 0.3.0 hardcodes `platforms: [.iOS(.v16)]` in `.nitro/app/Package.swift`;
    // SwiftPM rejects any dependency whose minimum iOS platform exceeds the host app's (or is < 12).
    let major = min_ios
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(16)
        .clamp(12, 16);
    format!(".iOS(.v{major})")
}

/// Emits thin `<pkg>/Package.swift` depending on sibling `../app-nativeviewhost` (`NativeViewHost`, `NativeViewAppleHost`)
/// plus this component's dynamic `<Mod>Core.xcframework` and `<Mod>Anchor` C target.
pub fn emit_nitro_package_swift(
    spec: &HybridFileSpec,
    ios_module_name: &str,
    min_ios: &str,
) -> Result<String, CodegenError> {
    let views = spec.views.iter().map(|v| v.name.as_str()).collect();
    render_template(
        &NitroPackageSwiftTemplate {
            mod_name: ios_module_name,
            ios_plat: swift_ios_platform_spec(min_ios),
            views,
        },
        "export_pkg/nitro_ui/Package.swift",
    )
}

/// Emits thin `<pkg>/android/build.gradle` registering ONLY this component's `src/main/jniLibs`.
pub fn emit_nitro_android_build_gradle() -> Result<String, CodegenError> {
    render_template(
        &NitroAndroidBuildGradleTemplate,
        "export_pkg/nitro_ui/build.gradle",
    )
}

// ===========================================================================
// Shared Apple export anchor & dynamic `.framework` `Info.plist`
// ===========================================================================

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
    let anchors = spec.views.iter().map(|v| nitro_ios_anchor_fn(&v.name)).collect();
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
