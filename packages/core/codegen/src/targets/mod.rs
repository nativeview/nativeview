//! Target-language code emitters organized by output language, plus unified multi-target
//! dispatchers for Hybrid FFI and RN import/export. Host ABI data lives in [`crate::abi`].

pub use nativeview_hybrid_spec::model::{batch as batch_model, direct as direct_model};
pub mod c_cpp;
pub mod dart;
pub(crate) mod export_common;
pub mod export_pkg;
pub mod kotlin_java;
pub mod nitro_ui;
pub mod rust;
pub mod swift;
pub mod typescript;

use std::path::{Path, PathBuf};

use crate::error::CodegenError;
use crate::naming::{rust_ident, to_snake_case};
use crate::schema::api::GeneratedApi;
use crate::schema::export::{
    write_generated_files, ExportRnOutput, GeneratedFile, ImportRnOutput, ParsedRnSpec,
    RnComponentSpec, TurboModuleSpec,
};
use crate::schema::hybrid::{HybridFileSpec, HybridStructSpec, HybridTarget, HybridType, HybridViewSpec};

/// Returns true if `ty` has a default initializer in Kotlin and Swift hybrid emitters.
pub(crate) fn hybrid_type_has_default(ty: &HybridType, spec: &HybridFileSpec) -> bool {
    match ty {
        HybridType::TaggedEnum(_) => false,
        HybridType::Handle(name) => !spec.is_serializable_handle(name),
        HybridType::Box(inner) | HybridType::FixedArray { elem: inner, .. } => {
            hybrid_type_has_default(inner, spec)
        }
        HybridType::Struct(name) => spec
            .find_struct(name)
            .is_some_and(|s| s.fields.iter().all(|f| hybrid_type_has_default(&f.ty, spec))),
        _ => true,
    }
}

/// Returns true if `s` and all transitively reachable fields support the legacy `NvBinValue`
/// map codec (`encodeBin` / `decodeBin`). Excludes EXT-4 serializable handles, EXT-5 tagged
/// unions, `Box<T>`, and raw pointers (which use the Direct-FFI binary wire codec exclusively).
pub(crate) fn struct_supports_bin_codec(s: &HybridStructSpec, spec: &HybridFileSpec) -> bool {
    let mut visited = std::collections::BTreeSet::new();
    visited.insert(s.name.as_str());
    s.fields
        .iter()
        .all(|f| type_supports_bin_codec(&f.ty, spec, &mut visited))
}

fn type_supports_bin_codec<'a>(
    ty: &'a HybridType,
    spec: &'a HybridFileSpec,
    visited: &mut std::collections::BTreeSet<&'a str>,
) -> bool {
    match ty {
        HybridType::TaggedEnum(_)
        | HybridType::Box(_)
        | HybridType::ConstPtr(_)
        | HybridType::MutPtr(_) => false,
        HybridType::Handle(name) => !spec.is_serializable_handle(name),
        HybridType::Optional(inner)
        | HybridType::Vec(inner)
        | HybridType::FixedArray { elem: inner, .. } => {
            type_supports_bin_codec(inner, spec, visited)
        }
        HybridType::Struct(name) => {
            if !visited.insert(name.as_str()) {
                return false;
            }
            let ok = spec.find_struct(name).is_some_and(|st| {
                st.fields
                    .iter()
                    .all(|f| type_supports_bin_codec(&f.ty, spec, visited))
            });
            visited.remove(name.as_str());
            ok
        }
        _ => true,
    }
}

pub use c_cpp::{generate_hybrid_cpp, generate_hybrid_cpp_with_api};
pub use dart::{generate_export_flutter, generate_hybrid_dart, generate_hybrid_dart_with_api};
pub use kotlin_java::{
    generate_export_compose, generate_hybrid_kotlin, generate_hybrid_kotlin_with_api,
};
pub use nitro_ui::generate_export_nitro_ui;
pub use swift::{generate_export_swiftui, generate_hybrid_swift, generate_hybrid_swift_with_api};
pub use typescript::{
    generate_export_web_component, generate_hybrid_ts, generate_hybrid_ts_with_api,
};

// ============================================================================
// Hybrid FFI Dispatchers
// ============================================================================

/// Generated files and structured public API surface emitted for one [`HybridTarget`].
#[derive(Debug, Clone, PartialEq)]
pub struct HybridGenerateOutput {
    /// Target language emitted by this bundle.
    pub target: HybridTarget,
    /// All generated source/header files for `target`.
    pub files: Vec<GeneratedFile>,
    /// Structured public API inventory for documentation indexing (same emitters, zero drift).
    pub api: GeneratedApi,
}

impl HybridGenerateOutput {
    /// Writes all generated files for this target into `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, &self.files)
    }
}

/// Generates binary Hybrid FFI bindings for a single requested [`HybridTarget`].
pub fn generate_hybrid_target(
    spec: &HybridFileSpec,
    target: HybridTarget,
) -> Result<HybridGenerateOutput, CodegenError> {
    spec.validate()?;
    let (files, api) = match target {
        HybridTarget::Cpp => generate_hybrid_cpp_with_api(spec)?,
        HybridTarget::Swift => generate_hybrid_swift_with_api(spec)?,
        HybridTarget::Kotlin => generate_hybrid_kotlin_with_api(spec)?,
        HybridTarget::Dart => generate_hybrid_dart_with_api(spec)?,
        HybridTarget::TypeScript => generate_hybrid_ts_with_api(spec)?,
    };
    Ok(HybridGenerateOutput { target, files, api })
}

/// Generates binary Hybrid FFI bindings for all requested [`HybridTarget`]s (or
/// [`HybridTarget::ALL`]).
pub fn generate_hybrid_all(
    spec: &HybridFileSpec,
    targets: &[HybridTarget],
) -> Result<Vec<HybridGenerateOutput>, CodegenError> {
    spec.validate()?;
    let mut outputs = Vec::with_capacity(targets.len());
    for &target in targets {
        outputs.push(generate_hybrid_target(spec, target)?);
    }
    Ok(outputs)
}

// ============================================================================
// React Native Fabric Import / Export Dispatchers
// ============================================================================

/// Generates zero-JS, binary FFI Rust `nativeview-abi` props/event bindings and a thin C++20 Fabric adapter
/// from a parsed RN spec.
pub fn generate_import_rn(spec: &ParsedRnSpec) -> Result<ImportRnOutput, CodegenError> {
    match spec {
        ParsedRnSpec::Component(comp) => generate_component_import(comp),
        ParsedRnSpec::TurboModule(tm) => generate_turbomodule_import(tm),
    }
}

fn generate_component_import(spec: &RnComponentSpec) -> Result<ImportRnOutput, CodegenError> {
    let stem = to_snake_case(&spec.component_name);
    let rust_source = rust::import_rn::emit_component_rust(spec, &rust_ident(&spec.component_name));

    Ok(ImportRnOutput {
        spec: ParsedRnSpec::Component(spec.clone()),
        rust_module: GeneratedFile {
            relative_path: format!("{stem}.generated.rs"),
            content: rust_source,
        },
        cpp_turbomodule_host: None,
    })
}

fn generate_turbomodule_import(spec: &TurboModuleSpec) -> Result<ImportRnOutput, CodegenError> {
    let mod_name = to_snake_case(&spec.module_name);
    let rust_source = rust::import_rn::emit_turbomodule_rust(spec, &rust_ident(&spec.module_name));
    let cpp_source = c_cpp::import_rn::emit_turbomodule_cpp(spec);

    Ok(ImportRnOutput {
        spec: ParsedRnSpec::TurboModule(spec.clone()),
        rust_module: GeneratedFile {
            relative_path: format!("{mod_name}_module.generated.rs"),
            content: rust_source,
        },
        cpp_turbomodule_host: Some(GeneratedFile {
            relative_path: format!("{mod_name}_turbomodule_host.generated.hpp"),
            content: cpp_source,
        }),
    })
}

/// Generates a complete drop-in binary React Native Fabric NativeComponent package for an NV view.
pub fn generate_export_rn(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportRnOutput, CodegenError> {
    generate_export_rn_with_ios_module(file, view, None)
}

/// Like [`generate_export_rn`], parameterizing the iOS `<Mod>Core.framework` name loaded via
/// `dlopen(RTLD_LOCAL)` in `<Name>ComponentView.generated.mm`.
pub fn generate_export_rn_with_ios_module(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
    ios_module_name: Option<&str>,
) -> Result<ExportRnOutput, CodegenError> {
    export_common::validate_export_view(file, view)?;

    let name = &view.name;
    let native_component_ts = GeneratedFile {
        relative_path: format!("{name}NativeComponent.generated.ts"),
        content: typescript::export_rn_ts::emit_native_component_ts(file, view),
    };
    let ios_component_view_mm = GeneratedFile {
        relative_path: format!("{name}ComponentView.generated.mm"),
        content: c_cpp::export_rn_ios::emit_ios_component_view_mm(file, view, ios_module_name),
    };
    let android_view_manager_kt = GeneratedFile {
        relative_path: format!("{name}ViewManager.generated.kt"),
        content: kotlin_java::export_rn_android::emit_android_view_manager_kt(file, view),
    };
    let android_react_package_kt = GeneratedFile {
        relative_path: format!("{name}ReactPackage.generated.kt"),
        content: kotlin_java::export_rn_android::emit_android_react_package_kt(file, view),
    };
    let windows_component_view_hpp = GeneratedFile {
        relative_path: format!("{name}RnwComponentView.generated.hpp"),
        content: c_cpp::export_rn_windows::emit_windows_rnw_component_view_hpp(file, view),
    };

    Ok(ExportRnOutput {
        view_name: name.clone(),
        native_component_ts,
        ios_component_view_mm,
        android_view_manager_kt,
        android_react_package_kt,
        windows_component_view_hpp,
    })
}
