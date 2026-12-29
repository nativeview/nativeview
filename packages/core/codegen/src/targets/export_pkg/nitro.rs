//! `nitro-ui-pkg` manifest and package emitters (thin bare package; depends on
//! `@nativeview/nitro-ui`).

use std::collections::BTreeSet;

use askama::Template;

use crate::error::CodegenError;
use crate::schema::hybrid::HybridFileSpec;
use crate::targets::export_common::event_stem_pascal;

use super::{ExportPackageMeta, json_str, render_template};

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

/// Emits `<pkg>/package.json` matching `margelo/nitro-ui` 0.6.1 bare packages with `@nativeview/nitro-ui` peer.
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

pub(super) fn swift_ios_platform_spec(min_ios: &str) -> String {
    // NitroUI 0.6.1 hardcodes `platforms: [.iOS(.v16)]` in `.nitro/app/Package.swift`;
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
