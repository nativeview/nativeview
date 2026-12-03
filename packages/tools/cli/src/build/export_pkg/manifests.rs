//! Pure, deterministic manifest & entrypoint emitters for `web-pkg`, `rn-pkg`, and `nitro-ui-pkg`,
//! backed by compile-time checked Askama templates under `packages/tools/cli/templates/export_pkg/`.

use std::collections::BTreeSet;

use askama::Template;
use serde_json::Value;

use nve_cli::manifest::NveManifest;
use nve_codegen::naming::{to_pascal_case, web_component_tag};
use nve_codegen::{nitro_ios_anchor_fn, rn_codegen_spec_name, HybridFileSpec};

use super::ExportContext;

pub(super) fn render_template(template: &impl Template, label: &str) -> Result<String, String> {
    let mut out = template
        .render()
        .map_err(|e| format!("failed to render {label} template: {e}"))?;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    if out.contains('\r') {
        return Err(format!("rendered {label} template contains a carriage return"));
    }
    Ok(out)
}

fn json_str(value: &str) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("failed to encode JSON string: {e}"))
}

fn pretty_json(val: Value) -> Result<String, String> {
    serde_json::to_string_pretty(&val)
        .map(|s| s + "\n")
        .map_err(|e| format!("failed to serialize JSON manifest: {e}"))
}

// ===========================================================================
// `web-pkg` manifests
// ===========================================================================

struct WebViewEntry<'a> {
    name: &'a str,
    tag: String,
}

#[derive(Template)]
#[template(path = "export_pkg/web/index.ts", escape = "none")]
struct WebIndexTsTemplate<'a> {
    views: Vec<WebViewEntry<'a>>,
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

/// Emits `<pkg>/src/index.ts` re-exporting every custom element, React wrapper, and type
/// (extensionless `.tsx` imports so standard consumer `tsconfig.json` files work out of the box).
pub(crate) fn emit_web_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    let views = spec
        .views
        .iter()
        .map(|v| WebViewEntry {
            name: &v.name,
            tag: web_component_tag(&v.name),
        })
        .collect();
    render_template(&WebIndexTsTemplate { views }, "web/index.ts")
}

/// Emits `<pkg>/package.json` for `--target web-pkg` using package-local `#nve-host` subpath
/// imports (zero `file:` dependency install required, `npm pack` and Vite ready).
pub(crate) fn emit_web_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    let description =
        format!("Embeddable NVE Web Component & React package for {}", ctx.primary_view_name);
    render_template(
        &WebPackageJsonTemplate {
            name: json_str(&ctx.npm_package_name)?,
            version: json_str(&ctx.version)?,
            description: json_str(&description)?,
        },
        "web/package.json",
    )
}

/// Emits `<pkg>/tsconfig.json` for strict typechecking of the generated `web-pkg`.
pub(crate) fn emit_web_pkg_tsconfig_json() -> Result<String, String> {
    render_template(&WebTsconfigJsonTemplate, "web/tsconfig.json")
}

// ===========================================================================
// `rn-pkg` manifests (React Native 0.78+ Fabric autolinkable, zero Jetpack Compose)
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
/// (uses explicit aliased exports for multi-view specs to avoid `TS2308` on `NativeProps`/`Commands`).
pub(crate) fn emit_rn_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    if spec.views.len() == 1 {
        return render_template(
            &RnIndexTsTemplate {
                single_view: Some(&spec.views[0].name),
                views: Vec::new(),
            },
            "rn/index.ts",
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
        "rn/index.ts",
    )
}

/// Emits `<pkg>/package.json` with React Native Fabric `codegenConfig` aligned 1-to-1 with
/// `#import <react/renderer/components/<SpecName>/*.h>` and `RCTThirdPartyComponentsProvider`.
pub(crate) fn emit_rn_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    let codegen_name = rn_codegen_spec_name(&ctx.spec);
    let mut ios_component_providers = Vec::with_capacity(ctx.spec.views.len());
    for view in &ctx.spec.views {
        ios_component_providers.push(RnComponentProviderEntry {
            view_name: json_str(&view.name)?,
            component_view: json_str(&format!("{}ComponentView", view.name))?,
        });
    }
    let description =
        format!("Embeddable NVE React Native Fabric package for {}", ctx.primary_view_name);
    let podspec_file = format!("{}.podspec", ctx.ios_module_name);
    render_template(
        &RnPackageJsonTemplate {
            name: json_str(&ctx.npm_package_name)?,
            version: json_str(&ctx.version)?,
            description: json_str(&description)?,
            podspec_file: json_str(&podspec_file)?,
            codegen_name: json_str(&codegen_name)?,
            ios_component_providers,
            android_package: json_str(&ctx.android_package)?,
        },
        "rn/package.json",
    )
}

/// Emits `<pkg>/<IosModuleName>.podspec` for React Native Fabric iOS autolinking.
pub(crate) fn emit_rn_podspec(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    render_template(
        &RnPodspecTemplate {
            mod_name: &ctx.ios_module_name,
            min_ios: manifest.apple.resolved_rn_min_ios(),
        },
        "rn/podspec.rb",
    )
}

/// Emits `<pkg>/android/build.gradle` for React Native Fabric Android autolinking (zero Jetpack Compose).
pub(crate) fn emit_rn_android_build_gradle(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    render_template(
        &RnAndroidBuildGradleTemplate {
            ns: &ctx.android_package,
            min_sdk: manifest.android.min_sdk,
            target_sdk: manifest.android.target_sdk,
        },
        "rn/build.gradle",
    )
}

/// Emits AGP 8+ clean library `<pkg>/android/src/main/AndroidManifest.xml` (no `package=` attr
/// because `namespace` is declared in `android/build.gradle`).
pub(crate) fn emit_android_library_manifest_xml() -> Result<String, String> {
    render_template(&AndroidLibraryManifestXmlTemplate, "rn/AndroidManifest.xml")
}

// ===========================================================================
// `nitro-ui-pkg` manifests (`margelo/nitro-ui` 0.3.0 `"environment": "bare"`)
// ===========================================================================

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/index.ts", escape = "none")]
struct NitroIndexTsTemplate<'a> {
    views: Vec<&'a str>,
}

#[derive(Template)]
#[template(path = "export_pkg/nitro_ui/package.json", escape = "none")]
struct NitroPackageJsonTemplate {
    name: String,
    version: String,
    description: String,
}

#[derive(Template)]
#[template(path = "export_pkg/apple/NveAppleHost.h", escape = "none")]
struct NitroAppleUmbrellaHTemplate;

#[derive(Template)]
#[template(path = "export_pkg/apple/NveExportAnchor.h", escape = "none")]
struct NitroExportAnchorHTemplate {
    anchors: Vec<String>,
}

struct ExportAnchorEntry {
    anchor: String,
    symbol: String,
}

#[derive(Template)]
#[template(path = "export_pkg/apple/NveExportAnchor.m", escape = "none")]
struct NitroExportAnchorMTemplate {
    extern_symbols: Vec<String>,
    entries: Vec<ExportAnchorEntry>,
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
pub(crate) fn emit_nitro_pkg_index_ts(spec: &HybridFileSpec) -> Result<String, String> {
    let views = spec.views.iter().map(|v| v.name.as_str()).collect();
    render_template(&NitroIndexTsTemplate { views }, "nitro_ui/index.ts")
}

/// Emits `<pkg>/package.json` matching `margelo/nitro-ui` 0.3.0 bare packages.
pub(crate) fn emit_nitro_pkg_package_json(ctx: &ExportContext) -> Result<String, String> {
    let description =
        format!("Embeddable NVE Nitro UI bare package for {}", ctx.primary_view_name);
    render_template(
        &NitroPackageJsonTemplate {
            name: json_str(&ctx.npm_package_name)?,
            version: json_str(&ctx.version)?,
            description: json_str(&description)?,
        },
        "nitro_ui/package.json",
    )
}

/// Normalizes `nitro.json` emitted by `nve-codegen` so both `apple.moduleName` and
/// `android.cxxLibName` match `[export].ios_module_name` (required by `nitro-ui prepare`'s
/// `#include <${cxxLibName}/private/${cxxLibName}OnLoad.hpp>`).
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
    pretty_json(parsed)
}

/// Emits `ios/nve-host/public-headers/NveAppleHost.h` umbrella header unifying public ObjC headers.
pub(crate) fn emit_nitro_apple_umbrella_h() -> Result<String, String> {
    render_template(&NitroAppleUmbrellaHTemplate, "apple/NveAppleHost.h")
}

/// Emits `ios/nve-host/public-headers/NveExportAnchor.h` declaring strong C anchor functions
/// returning each view's `NveGetInterfaceFn` directly (prevents iOS static linker dead-stripping).
pub(crate) fn emit_nitro_export_anchor_h(ctx: &ExportContext) -> Result<String, String> {
    let anchors = ctx.spec.views.iter().map(|v| nitro_ios_anchor_fn(&v.name)).collect();
    render_template(&NitroExportAnchorHTemplate { anchors }, "apple/NveExportAnchor.h")
}

/// Emits `ios/nve-host/ios-shell/NveExportAnchor.m` directly referencing `&<vtable_sym>` for each
/// exported view so `ld` retains every `nve_get_interface*` symbol from `<Mod>.xcframework`.
pub(crate) fn emit_nitro_export_anchor_m(ctx: &ExportContext) -> Result<String, String> {
    let mut extern_symbols = Vec::new();
    let mut entries = Vec::with_capacity(ctx.spec.views.len());
    for view in &ctx.spec.views {
        let symbol = view.vtable_symbol(&ctx.spec);
        if !extern_symbols.contains(&symbol) {
            extern_symbols.push(symbol.clone());
        }
        entries.push(ExportAnchorEntry {
            anchor: nitro_ios_anchor_fn(&view.name),
            symbol,
        });
    }
    render_template(
        &NitroExportAnchorMTemplate {
            extern_symbols,
            entries,
        },
        "apple/NveExportAnchor.m",
    )
}

fn swift_ios_platform_spec(min_ios: &str) -> String {
    // NitroUI 0.3.0 hardcodes `platforms: [.iOS(.v16)]` in `.nitro/app/Package.swift`;
    // SwiftPM rejects any dependency whose minimum iOS platform exceeds the host app's.
    let major = min_ios
        .split('.')
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(16)
        .min(16);
    format!(".iOS(.v{major})")
}

/// Emits `<pkg>/Package.swift` matching `margelo/nitro-ui` 0.3.0 bare host integration
/// (`.nitro/native/` sibling packages `../nitro-core`, `../nitro-ui-renderer`, `../nitro-ui-layout`,
/// 4-target `<Mod>Cxx` / `<Mod>AppleCxx` / `<Mod>` / `<Mod>SwiftBridge` topology over
/// `nitrogen/generated/apple`, `NveHost`, plain-`UIView` `NveAppleHost`, and `<Mod>.xcframework`).
pub(crate) fn emit_nitro_package_swift(
    ctx: &ExportContext,
    manifest: &NveManifest,
) -> Result<String, String> {
    let views = ctx.spec.views.iter().map(|v| v.name.as_str()).collect();
    render_template(
        &NitroPackageSwiftTemplate {
            mod_name: &ctx.ios_module_name,
            ios_plat: swift_ios_platform_spec(manifest.apple.resolved_nitro_min_ios()),
            views,
        },
        "nitro_ui/Package.swift",
    )
}

/// Emits `<pkg>/android/build.gradle` for bare `margelo/nitro-ui` 0.3.0.
///
/// `nitro-ui-runtime/android/build.gradle.kts` evaluates each module's `android/build.gradle`
/// directly via `apply(from = script)` on the `:runtime` library project (which already wires
/// `android/src/main/java`, `nitrogen/generated/android/kotlin`, and `modules.cmake`). This script
/// registers our prebuilt NDK `jniLibs` directory onto `:runtime` (zero React Native, zero Compose).
pub(crate) fn emit_nitro_android_build_gradle() -> Result<String, String> {
    render_template(&NitroAndroidBuildGradleTemplate, "nitro_ui/build.gradle")
}
