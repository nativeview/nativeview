//! Pure, deterministic package manifest, entrypoint, Apple export anchor, and dynamic iOS
//! `.framework` `Info.plist` emitters for `web-pkg`, `rn-pkg`, and `nitro-ui-pkg`.
//!
//! Backed by compile-time checked Askama templates under `packages/core/codegen/templates/export_pkg/`.

mod apple;
mod nitro;

#[cfg(test)]
mod tests;

pub use apple::{
    emit_apple_export_anchor_h, emit_apple_export_anchor_m, emit_ios_framework_info_plist,
};
pub use nitro::{
    emit_nitro_android_build_gradle, emit_nitro_package_swift, emit_nitro_pkg_index_ts,
    emit_nitro_pkg_package_json,
};
#[cfg(test)]
use nitro::swift_ios_platform_spec;

use std::collections::BTreeSet;

use askama::Template;

use crate::error::CodegenError;
use crate::naming::{to_pascal_case, web_component_tag};
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::export_common::{event_stem_pascal, rn_codegen_spec_name};

pub(super) fn render_template(template: &impl Template, label: &str) -> Result<String, CodegenError> {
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
pub(super) fn json_str(value: &str) -> String {
    let mut out = String::new();
    nativeview_codec::json::push_string(&mut out, value);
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
pub(super) fn sanitize_ios_bundle_id(bundle_id: &str) -> String {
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
pub(super) fn sanitize_ios_short_version(version: &str) -> &str {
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
                type_exports.push(format!(
                    "{}{}Detail",
                    view.name,
                    event_stem_pascal(&ev.name)
                ));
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
