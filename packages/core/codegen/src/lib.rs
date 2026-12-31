//! Bi-directional & multi-target Native View Engine (NV) code generator.
//!
//! `nativeview-codegen` turns Rust-first ABI descriptors (`nativeview-abi`), word-table schemas
//! (`TableDesc`), policy tables (`nv_policy!`), React Native Fabric/TurboModule specs, and
//! declarative `#[nativeview_hybrid_spec]` / `#[nv_hybrid_view]` specifications into matching
//! C11/C++20, Swift 6, Kotlin/Java, Dart/Flutter, and TypeScript/Web bindings (plus `import-rn`
//! Rust bindings; Rust hybrid specs expand inline via `#[nativeview_hybrid_spec]`).
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::generator`).
//!
//! ![Module Platform Host Pipeline](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Parse a declarative `#[nativeview_hybrid_spec]` source string and export its view contract to
//! SwiftUI, Jetpack Compose, Flutter, React Native Fabric, Nitro UI, or Web Components:
//!
//! ```rust
//! use nativeview_codegen::{
//!     ExportTarget, export_target, generate_hybrid_target, parse_hybrid_rust_spec, HybridTarget,
//! };
//!
//! let spec = parse_hybrid_rust_spec(r#"
//!     #[nativeview_hybrid_spec(namespace = "badge")]
//!     pub mod ffi {
//!         #[nv_hybrid_view(name = "StatusBadge")]
//!         pub trait StatusBadgeSpec {
//!             #[prop]
//!             fn label(&self) -> String;
//!             #[prop(default = false)]
//!             fn pulsing(&self) -> bool;
//!             #[event]
//!             fn on_tap(&self);
//!         }
//!     }
//! "#).expect("valid hybrid spec");
//!
//! // Generate Swift Hybrid FFI bindings:
//! let swift_ffi = generate_hybrid_target(&spec, HybridTarget::Swift).expect("swift ffi");
//! assert!(!swift_ffi.files.is_empty());
//!
//! // Export the view as a SwiftUI View wrapper:
//! let swiftui = export_target(&spec, ExportTarget::SwiftUi).expect("swiftui export");
//! assert_eq!(swiftui.files.len(), 1);
//! assert!(swiftui.files[0].content.contains("StatusBadge"));
//! ```
//!
//! ## Compiler Architecture
//!
//! - [`abi`]: Askama-rendered host ABI data (Core + Runtime C ABI, word-table field specs,
//!   scene facts, shared policies, flat-op codecs, and golden XXH64 vectors) for all host targets.
//! - [`schema`]: Intermediate representations and validation ([`schema::export`], [`schema::hybrid`]).
//! - [`frontend`]: Specification parsers for React Native specs ([`parse_rn_spec`]) and Rust
//!   Hybrid FFI specs ([`parse_hybrid_rust_spec`]).
//! - [`targets`]: Per-language emitters (`c_cpp`, `rust`, `swift`, `kotlin_java`, `dart`,
//!   `typescript`, `nitro_ui`, `export_pkg`) plus unified dispatchers ([`generate_hybrid_all`],
//!   [`export_target`], [`export_all_targets`]).
//! - [`direct_specs`] & [`module_catalog`]: Discovery of `packages/modules/*/src/spec.rs`
//!   Direct-FFI specs, leaf directories, and CMake module catalog generation.
//! - [`embedded_templates`]: Compile-time Askama template drift detection.
//! - [`error`]: Structured [`CodegenError`] diagnostics.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod abi;
pub mod build;
pub mod dev_components;
pub mod direct_specs;
pub mod embedded_templates;
/// Structured parse, validation, template-drift, and I/O errors returned by codegen APIs.
pub mod error;
pub mod frontend;
pub mod module_catalog;
pub use nativeview_hybrid_spec::naming;
pub mod schema;
pub mod targets;
pub(crate) use nativeview_hybrid_spec::writer;

// Compile-time locks keeping `nativeview-hybrid-spec`'s self-contained ABI constants identical to `nativeview-abi`.
const _: () = {
    assert!(
        nativeview_hybrid_spec::NV_HYBRID_ABI_VERSION
            == nativeview_abi::hybrid::NV_HYBRID_ABI_VERSION
    );

    let all = nativeview_abi::NvModStatus::ALL;
    let reserved = nativeview_hybrid_spec::RESERVED_BATCH_PROTOCOL_STATUSES;
    let mut reserved_idx = 0;
    let mut i = 0;
    while i < all.len() {
        let status = all[i];
        let code = status.as_i32();
        if nativeview_abi::is_batch_protocol_status(status) {
            assert!(reserved_idx < reserved.len());
            assert!(reserved[reserved_idx].0 == code);
            assert!(nativeview_hybrid_spec::reserved_batch_protocol_status_name(code).is_some());
            reserved_idx += 1;
        } else {
            assert!(nativeview_hybrid_spec::reserved_batch_protocol_status_name(code).is_none());
        }
        i += 1;
    }
    assert!(reserved_idx == reserved.len());
};

use std::path::Path;

pub use abi::flat_record::vectors::{
    FlatRecordLiteral, FlatRecordSamples, FlatRecordVector, flat_record_vectors,
    generate_flat_record_vector_files,
};
pub use abi::host_conformance::{
    ConformanceCase, ConformanceCheck, HostConformanceVectors, generate_host_conformance_files,
    generate_pack_conformance_files,
};
pub use abi::java_host::generate_java_host_files;
pub use abi::pack_direct::{
    MenuItemId, PackDirectConformanceVectors, PackDirectExpectedMenuItem, PayloadByteLen,
    generate_pack_direct_conformance_files,
};
pub use abi::policy::{
    PolicySymbol, generate_policy_files, policy_container, policy_langs, policy_read_symbols,
};
pub use abi::press_focus_vectors::{
    FocusPressStep, FocusPressVector, FocusTargetNode, FocusTargetPress, FocusTargetVector,
    generate_press_focus_vector_files,
};
pub use abi::scroll_snap_vectors::{
    SnapVector, SnapVectorFling, SnapVectorNode, generate_scroll_snap_vector_files,
};
pub use abi::top_layer_vectors::{PressVector, TopLayerVectors, generate_top_layer_vector_files};
pub use abi::wire_protocol::{
    HotPatchVector, WireProtocolModel, generate_cxx_wire_protocol_file,
    generate_hot_patch_cxx_header, generate_hot_patch_vector_file, hot_patch_vectors,
};
pub use abi::{
    FlatOpModule, generate_abi_files, generate_all_abi_files, generate_c_abi_header,
    generate_dart_module_table_file, generate_flat_op_codec_files, generate_flat_record_files,
    generate_hash_vector_files, generate_java_module_table_file, generate_module_c_abi_header,
    generate_module_java_abi_file, generate_module_table_header, generate_shared_value_sets_c,
    generate_shared_value_sets_dart, generate_shared_value_sets_java,
    generate_shared_value_sets_swift, generate_shared_value_sets_ts,
    generate_swift_module_table_file, generate_table_files, generate_ts_module_table_file,
    validate_merged_shared_value_sets,
};
pub use dev_components::{
    DEV_COMPONENTS_MANIFEST_FILE, discover_dev_components, emit_dev_components_manifest,
};
pub use direct_specs::{
    ANDROID_DIRECT_JNI_CMAKE_PATH, ModuleLayout, ModuleLeaf, SpecCrate,
    generate_android_direct_jni_cmake, load_spec_crate, module_layouts_from_manifests,
    validate_unique_spec_stems,
};
pub use embedded_templates::{TemplateDrift, verify_embedded_templates};
pub use error::CodegenError;
pub use frontend::{
    parse_hybrid_rust_spec, parse_hybrid_rust_spec_file, parse_hybrid_rust_spec_file_with_includes,
    parse_rn_spec, parse_rn_spec_file,
};
pub use module_catalog::{
    CMAKE_CATALOG_PATH, ModuleCatalog, discover_module_catalog_in, generate_cmake_module_catalog,
};
pub use nativeview_codec::{FlatOpStreamDesc, FlatRecordDesc};
pub use schema::api::{GeneratedApi, GeneratedApiItem, GeneratedApiKind, hybrid_target_slug};
pub use schema::export::{
    CommandSpec, ComponentOptions, DefaultValue, EventBubbling, EventSpec, ExportComposeOutput,
    ExportFlutterOutput, ExportNitroUiOutput, ExportRnOutput, ExportSwiftUiOutput, ExportTarget,
    ExportWebComponentOutput, GeneratedFile, ImportRnOutput, MultiTargetExportOutput, ObjectField,
    ParamSpec, ParsedRnSpec, PropSpec, PropType, RnComponentSpec, TurboModuleMethod,
    TurboModuleSpec,
};
pub use schema::hybrid::{
    HybridAliasSpec, HybridBinding, HybridConstSpec, HybridDefaultValue, HybridEnumSpec,
    HybridEnumVariant, HybridEventSpec, HybridFieldSpec, HybridFileSpec, HybridImpl,
    HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridPropSpec, HybridStructSpec,
    HybridTaggedEnumSpec, HybridTaggedVariantFields, HybridTaggedVariantSpec, HybridTarget,
    HybridType, HybridViewSpec, NV_HYBRID_ABI_VERSION, NV_HYBRID_INTERFACE_ID_BASE,
    compute_hybrid_interface_id,
};
pub use targets::export_common::{
    export_lib_stem, ios_core_framework_name, nitro_ios_anchor_fn, rn_codegen_spec_name,
};
pub use targets::export_pkg::{
    ExportPackageMeta, IosFrameworkPlistMeta, emit_android_library_manifest_xml,
    emit_apple_export_anchor_h, emit_apple_export_anchor_m, emit_ios_framework_info_plist,
    emit_nitro_android_build_gradle, emit_nitro_package_swift, emit_nitro_pkg_index_ts,
    emit_nitro_pkg_package_json, emit_rn_android_build_gradle, emit_rn_pkg_index_ts,
    emit_rn_pkg_package_json, emit_rn_podspec, emit_web_pkg_index_ts, emit_web_pkg_package_json,
    emit_web_pkg_tsconfig_json, xml_escape,
};
pub use targets::nitro_ui::emit_nitro_json_with_module_name;
pub use targets::{
    HybridGenerateOutput, generate_export_compose, generate_export_flutter,
    generate_export_nitro_ui, generate_export_rn, generate_export_rn_with_ios_module,
    generate_export_swiftui, generate_export_web_component, generate_hybrid_all,
    generate_hybrid_cpp, generate_hybrid_cpp_with_api, generate_hybrid_dart,
    generate_hybrid_dart_with_api, generate_hybrid_kotlin, generate_hybrid_kotlin_with_api,
    generate_hybrid_swift, generate_hybrid_swift_with_api, generate_hybrid_target,
    generate_hybrid_ts, generate_hybrid_ts_with_api, generate_import_rn,
};

// ===========================================================================
// Direction 1: `import_rn` (RN -> NV)
// ===========================================================================

/// Parse RN spec source text and emit zero-JS Rust + C++20 Fabric adapter files.
///
/// # Examples
///
/// ```rust
/// use nativeview_codegen::import_rn_source;
///
/// let ts = r#"
///     import type { ViewProps } from 'react-native';
///     import codegenNativeComponent from 'react-native/Libraries/Utilities/codegenNativeComponent';
///     export interface NativeProps extends ViewProps {
///         title: string;
///     }
///     export default codegenNativeComponent<NativeProps>('NvBanner');
/// "#;
/// let out = import_rn_source(ts).expect("import RN component");
/// assert_eq!(out.spec.name(), "NvBanner");
/// assert_eq!(out.rust_module.relative_path, "nv_banner.generated.rs");
/// ```
pub fn import_rn_source(source: &str) -> Result<ImportRnOutput, CodegenError> {
    let parsed = parse_rn_spec(source)?;
    generate_import_rn(&parsed)
}

/// CLI entrypoint (`nv codegen import-rn`): parse a `.ts`/`.js` spec file on disk
/// (following RN re-export wrappers automatically) and emit Rust + C++20 files.
pub fn import_rn_file(spec_path: &Path) -> Result<ImportRnOutput, CodegenError> {
    let parsed = parse_rn_spec_file(spec_path)?;
    generate_import_rn(&parsed)
}

// ===========================================================================
// Direction 2: Target-Specific Exporters
// ===========================================================================

/// Export one `#[nv_hybrid_view]` to a drop-in React Native Fabric NativeComponent package (5 files).
pub fn export_rn(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportRnOutput, CodegenError> {
    generate_export_rn(file, view)
}

/// Export one `#[nv_hybrid_view]` to a `margelo/nitro-ui` bare Nitro view package (5 files).
pub fn export_nitro_ui(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportNitroUiOutput, CodegenError> {
    generate_export_nitro_ui(file, view)
}

/// Export one `#[nv_hybrid_view]` to a typed Flutter `StatefulWidget` using `dart:ffi` + `nativeview_flutter`.
pub fn export_flutter(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportFlutterOutput, CodegenError> {
    generate_export_flutter(file, view)
}

/// Export one `#[nv_hybrid_view]` to a typed SwiftUI `View` (`NativeViewApple` / `NativeViewWatchOS`).
pub fn export_swiftui(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportSwiftUiOutput, CodegenError> {
    generate_export_swiftui(file, view)
}

/// Export one `#[nv_hybrid_view]` to a typed Jetpack Compose `@Composable` wrapping `io.github.nativeview.compose.NvSurface`.
pub fn export_compose(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportComposeOutput, CodegenError> {
    generate_export_compose(file, view)
}

/// Export one `#[nv_hybrid_view]` to a Light-DOM Custom Element `<nv-...>` + `.d.ts` + typed React `.tsx`.
pub fn export_web_component(
    file: &HybridFileSpec,
    view: &HybridViewSpec,
) -> Result<ExportWebComponentOutput, CodegenError> {
    generate_export_web_component(file, view)
}

// ===========================================================================
// Unified Multi-Target Export API (`nv codegen export --target ...`)
// ===========================================================================

/// Exports every `#[nv_hybrid_view]` in `file` to one requested [`ExportTarget`].
pub fn export_target(
    file: &HybridFileSpec,
    target: ExportTarget,
) -> Result<MultiTargetExportOutput, CodegenError> {
    file.validate()?;
    if file.views.is_empty() {
        return Err(CodegenError::validation(
            "hybrid spec declares no #[nv_hybrid_view] traits to export",
        ));
    }
    let mut files = Vec::new();
    match target {
        ExportTarget::ReactNative => {
            for view in &file.views {
                let out = generate_export_rn(file, view)?;
                files.push(out.native_component_ts);
                files.push(out.ios_component_view_mm);
                files.push(out.android_view_manager_kt);
                files.push(out.windows_component_view_hpp);
            }
            let (pkg_file, pkg_content) =
                targets::kotlin_java::export_rn_android::emit_android_combined_react_package_kt(
                    file,
                );
            files.push(GeneratedFile {
                relative_path: pkg_file,
                content: pkg_content,
            });
        }
        ExportTarget::NitroUi => {
            for view in &file.views {
                let out = generate_export_nitro_ui(file, view)?;
                files.push(out.nitro_spec_ts);
                files.push(out.view_ts);
                files.push(out.ios_hybrid_swift);
                files.push(out.android_hybrid_kt);
            }
            files.push(targets::nitro_ui::emit_nitro_json(file));
        }
        ExportTarget::Flutter => {
            for view in &file.views {
                files.extend(
                    generate_export_flutter(file, view)?
                        .files()
                        .into_iter()
                        .cloned(),
                );
            }
        }
        ExportTarget::SwiftUi => {
            for view in &file.views {
                files.extend(
                    generate_export_swiftui(file, view)?
                        .files()
                        .into_iter()
                        .cloned(),
                );
            }
        }
        ExportTarget::Compose => {
            for view in &file.views {
                files.extend(
                    generate_export_compose(file, view)?
                        .files()
                        .into_iter()
                        .cloned(),
                );
            }
        }
        ExportTarget::WebComponent => {
            for view in &file.views {
                files.extend(
                    generate_export_web_component(file, view)?
                        .files()
                        .into_iter()
                        .cloned(),
                );
            }
        }
    }
    Ok(MultiTargetExportOutput { target, files })
}

/// Exports every `#[nv_hybrid_view]` in `file` across multiple [`ExportTarget`]s (or [`ExportTarget::ALL`]).
pub fn export_all_targets(
    file: &HybridFileSpec,
    targets: &[ExportTarget],
) -> Result<Vec<MultiTargetExportOutput>, CodegenError> {
    file.validate()?;
    let mut outputs = Vec::with_capacity(targets.len());
    for &target in targets {
        outputs.push(export_target(file, target)?);
    }
    Ok(outputs)
}

#[cfg(test)]
mod hybrid_spec_parity_tests {
    #[test]
    fn reserved_batch_protocol_statuses_match_nv_abi() {
        let mut expected = Vec::new();
        for status in nativeview_abi::NvModStatus::ALL {
            if nativeview_abi::is_batch_protocol_status(status) {
                expected.push((status.as_i32(), format!("{status:?}")));
            }
        }
        let actual: Vec<(i32, String)> = nativeview_hybrid_spec::RESERVED_BATCH_PROTOCOL_STATUSES
            .iter()
            .map(|&(code, name)| (code, name.to_owned()))
            .collect();
        assert_eq!(
            actual, expected,
            "nativeview-hybrid-spec RESERVED_BATCH_PROTOCOL_STATUSES drifted from nativeview_abi::is_batch_protocol_status"
        );
        for &(code, name) in nativeview_hybrid_spec::RESERVED_BATCH_PROTOCOL_STATUSES {
            assert_eq!(
                nativeview_hybrid_spec::reserved_batch_protocol_status_name(code),
                Some(name)
            );
        }
        for status in nativeview_abi::NvModStatus::ALL {
            if !nativeview_abi::is_batch_protocol_status(status) {
                assert_eq!(
                    nativeview_hybrid_spec::reserved_batch_protocol_status_name(status.as_i32()),
                    None
                );
            }
        }
    }
}
