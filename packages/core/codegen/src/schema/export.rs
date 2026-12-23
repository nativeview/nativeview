//! Shared Intermediate Representation (IR) for bi-directional React Native <-> NV codegen.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CodegenError;

/// Typed value representation shared by RN Fabric props, event payloads, commands, and TurboModules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PropType {
    /// Boolean value (`boolean`).
    Bool,
    /// Signed 32-bit integer (`Int32`).
    Int32,
    /// 32-bit float (`Float`).
    Float,
    /// 64-bit float (`Double`).
    Double,
    /// UTF-8 string (`string`).
    String,
    /// Platform color value (`ColorValue`).
    Color,
    /// Platform image source descriptor (`ImageSource`).
    ImageSource,
    /// 2D point (`PointValue`).
    Point,
    /// 4-edge inset rectangle (`EdgeInsetsValue`).
    EdgeInsets,
    /// Layout dimension (`DimensionValue`).
    Dimension,
    /// String literal union enum (`'a' | 'b'`).
    StringEnum {
        /// Allowed string literal variants.
        variants: Vec<String>,
    },
    /// Integer literal union enum (`0 | 1`).
    IntEnum {
        /// Allowed integer literal variants.
        variants: Vec<i32>,
    },
    /// Homogeneous array (`ReadonlyArray<T>` / `T[]`).
    Array {
        /// Element type.
        item: Box<PropType>,
    },
    /// Structured object with named fields.
    Object {
        /// Declared object fields in source order.
        fields: Vec<ObjectField>,
    },
    /// Untyped dynamic JS value (`Mixed` / `Object`).
    Mixed,
    /// Unit / void return (`void`).
    Void,
    /// Asynchronous `Promise<T>` return.
    Promise {
        /// Resolved value type.
        inner: Box<PropType>,
    },
    /// Callback function parameter.
    Callback {
        /// Ordered callback parameter specs.
        params: Vec<ParamSpec>,
    },
}

/// Named field inside a structured object prop or event payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ObjectField {
    /// Field name.
    pub name: String,
    /// Field value type.
    pub field_type: PropType,
    /// True if marked optional (`field?: T`).
    #[serde(default)]
    pub optional: bool,
    /// True if nullable (`T | null`).
    #[serde(default)]
    pub nullable: bool,
}

/// Typed literal default value extracted from `WithDefault<T, default>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum DefaultValue {
    /// `null` default.
    Null,
    /// Boolean literal default.
    Bool(bool),
    /// Signed integer literal default.
    Int(i64),
    /// Floating-point literal default.
    Float(f64),
    /// String literal default.
    String(String),
}

/// Component prop specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PropSpec {
    /// Prop identifier.
    pub name: String,
    /// Prop value type.
    pub prop_type: PropType,
    /// True if optional (`prop?: T`).
    #[serde(default)]
    pub optional: bool,
    /// True if nullable (`T | null`).
    #[serde(default)]
    pub nullable: bool,
    /// Optional literal default from `WithDefault<T, default>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<DefaultValue>,
    /// Optional JSDoc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// React Native Fabric event dispatch semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EventBubbling {
    /// Direct event delivered only to the emitting view.
    #[default]
    Direct,
    /// Bubbling event propagated up the React shadow tree.
    Bubbling,
}

/// Component event handler specification (`DirectEventHandler` / `BubblingEventHandler`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventSpec {
    /// Event prop name (e.g. `"onChange"`).
    pub name: String,
    /// Direct vs. bubbling dispatch mode.
    #[serde(default)]
    pub bubbling: EventBubbling,
    /// True if the event handler prop is optional.
    #[serde(default = "default_true")]
    pub optional: bool,
    /// Optional legacy Paper top-level event name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_top_level_name: Option<String>,
    /// Structured event payload fields.
    #[serde(default)]
    pub payload: Vec<ObjectField>,
    /// Optional named payload type alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_type_name: Option<String>,
    /// Optional JSDoc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Parameter for a native command or TurboModule method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamSpec {
    /// Parameter name.
    pub name: String,
    /// Parameter type.
    pub param_type: PropType,
    /// True if the parameter is optional.
    #[serde(default)]
    pub optional: bool,
}

/// Imperative native command declared via `codegenNativeCommands`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandSpec {
    /// Command method name.
    pub name: String,
    /// Ordered command parameters.
    #[serde(default)]
    pub params: Vec<ParamSpec>,
}

/// Optional second-argument metadata passed to `codegenNativeComponent(name, options)`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ComponentOptions {
    /// Optional Paper compatibility component name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_component_name: Option<String>,
    /// Platforms excluded from codegen (e.g. `["android"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_platforms: Vec<String>,
    /// True if codegen should emit only the interface without a native view manager.
    #[serde(default)]
    pub interface_only: bool,
}

/// Parsed React Native Fabric `*NativeComponent.{ts,js}` specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RnComponentSpec {
    /// Registered React Native component name.
    pub component_name: String,
    /// TypeScript/Flow props interface identifier.
    pub props_type_name: String,
    /// True when the props interface extends `ViewProps`.
    pub extends_view_props: bool,
    /// Declared component props.
    pub props: Vec<PropSpec>,
    /// Declared component event handlers.
    pub events: Vec<EventSpec>,
    /// Declared imperative native commands.
    pub commands: Vec<CommandSpec>,
    /// Optional `codegenNativeComponent` options.
    pub options: ComponentOptions,
}

/// Parsed method on a React Native `TurboModule` `Spec` interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurboModuleMethod {
    /// Method identifier.
    pub name: String,
    /// Ordered method parameters.
    pub params: Vec<ParamSpec>,
    /// Method return type.
    pub return_type: PropType,
    /// Optional JSDoc comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// Parsed React Native `Native*.{ts,js}` TurboModule specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurboModuleSpec {
    /// TurboModule registry name.
    pub module_name: String,
    /// True when loaded via `TurboModuleRegistry.getEnforcing`.
    pub enforcing: bool,
    /// Declared TurboModule methods.
    pub methods: Vec<TurboModuleMethod>,
}

/// Result of parsing any React Native Codegen spec file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "spec_kind", rename_all = "snake_case")]
pub enum ParsedRnSpec {
    /// Fabric native component specification.
    Component(RnComponentSpec),
    /// TurboModule native service specification.
    TurboModule(TurboModuleSpec),
}

impl ParsedRnSpec {
    /// Returns the component name or TurboModule name.
    pub fn name(&self) -> &str {
        match self {
            Self::Component(c) => &c.component_name,
            Self::TurboModule(m) => &m.module_name,
        }
    }
}

/// A single generated artifact with its relative output path and full UTF-8 source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratedFile {
    /// Output path relative to the target output directory or workspace root.
    pub relative_path: String,
    /// Full UTF-8 generated file content.
    pub content: String,
}

/// Output bundle for Direction 1 (`import_rn`: RN -> NV).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportRnOutput {
    /// Parsed React Native specification.
    pub spec: ParsedRnSpec,
    /// Generated Rust `nativeview-abi` binding module.
    pub rust_module: GeneratedFile,
    /// C++20 host interface a native host implements (TurboModules only; components are Rust-only).
    pub cpp_turbomodule_host: Option<GeneratedFile>,
}

impl ImportRnOutput {
    /// Returns all generated files in this bundle.
    pub fn files(&self) -> Vec<&GeneratedFile> {
        std::iter::once(&self.rust_module)
            .chain(self.cpp_turbomodule_host.as_ref())
            .collect()
    }

    /// Writes every generated file in this bundle under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Target framework for multi-target export from `#[nativeview_hybrid_spec]` / `#[nv_hybrid_view]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportTarget {
    /// React Native Fabric `NativeComponent` package (TS, iOS `.mm`, Android `.kt`, Windows `.hpp`).
    ReactNative,
    /// `margelo/nitro-ui` bare Nitro view package (TS, Swift, Kotlin, `nitro.json`).
    NitroUi,
    /// Flutter `StatefulWidget` wrapping `nativeview_flutter`.
    Flutter,
    /// SwiftUI `View` wrapping `NvSurfaceRepresentable` (`NativeViewApple` / `NativeViewWatchOS`).
    SwiftUi,
    /// Jetpack Compose `@Composable` wrapping `io.github.nativeview.compose.NvSurface`.
    Compose,
    /// Light-DOM Web Custom Element + `.d.ts` + React `.tsx`.
    WebComponent,
}

impl ExportTarget {
    /// All six supported export targets in canonical order.
    pub const ALL: &'static [ExportTarget] = &[
        ExportTarget::ReactNative,
        ExportTarget::NitroUi,
        ExportTarget::Flutter,
        ExportTarget::SwiftUi,
        ExportTarget::Compose,
        ExportTarget::WebComponent,
    ];

    /// Canonical kebab-case output subdirectory name for this target.
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::ReactNative => "react-native",
            Self::NitroUi => "nitro-ui",
            Self::Flutter => "flutter",
            Self::SwiftUi => "swiftui",
            Self::Compose => "compose",
            Self::WebComponent => "web-component",
        }
    }

    /// Parses a target name or common alias (e.g. `"rn"`, `"nitro"`, `"swift"`, `"compose"`, `"web"`).
    pub fn from_name(raw: &str) -> Result<Self, CodegenError> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("rn")
            || s.eq_ignore_ascii_case("react-native")
            || s.eq_ignore_ascii_case("react_native")
            || s.eq_ignore_ascii_case("fabric")
        {
            Ok(Self::ReactNative)
        } else if s.eq_ignore_ascii_case("nitro-ui")
            || s.eq_ignore_ascii_case("nitro_ui")
            || s.eq_ignore_ascii_case("nitroui")
            || s.eq_ignore_ascii_case("nitro")
        {
            Ok(Self::NitroUi)
        } else if s.eq_ignore_ascii_case("flutter") || s.eq_ignore_ascii_case("dart") {
            Ok(Self::Flutter)
        } else if s.eq_ignore_ascii_case("swiftui")
            || s.eq_ignore_ascii_case("swift-ui")
            || s.eq_ignore_ascii_case("swift")
            || s.eq_ignore_ascii_case("ios")
        {
            Ok(Self::SwiftUi)
        } else if s.eq_ignore_ascii_case("compose")
            || s.eq_ignore_ascii_case("jetpack-compose")
            || s.eq_ignore_ascii_case("kotlin")
            || s.eq_ignore_ascii_case("android")
        {
            Ok(Self::Compose)
        } else if s.eq_ignore_ascii_case("web")
            || s.eq_ignore_ascii_case("web-component")
            || s.eq_ignore_ascii_case("web_component")
            || s.eq_ignore_ascii_case("wasm")
            || s.eq_ignore_ascii_case("custom-element")
        {
            Ok(Self::WebComponent)
        } else {
            Err(CodegenError::validation(format!(
                "unknown export target '{s}'; expected one of: rn, nitro-ui, web, swiftui, compose, flutter"
            )))
        }
    }
}

/// Output bundle for `export_rn` (NV -> React Native Fabric NativeComponent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportRnOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Generated React Native TypeScript `NativeComponent` spec file.
    pub native_component_ts: GeneratedFile,
    /// Generated iOS Objective-C++ Fabric `ComponentView` (`.mm`).
    pub ios_component_view_mm: GeneratedFile,
    /// Generated Android Kotlin Fabric `ViewManager`.
    pub android_view_manager_kt: GeneratedFile,
    /// Generated Android Kotlin `ReactPackage`.
    pub android_react_package_kt: GeneratedFile,
    /// Generated Windows RNW C++20 `ComponentView` header (`.hpp`).
    pub windows_component_view_hpp: GeneratedFile,
}

impl ExportRnOutput {
    /// Returns all five generated React Native Fabric files.
    pub fn files(&self) -> [&GeneratedFile; 5] {
        [
            &self.native_component_ts,
            &self.ios_component_view_mm,
            &self.android_view_manager_kt,
            &self.android_react_package_kt,
            &self.windows_component_view_hpp,
        ]
    }

    /// Writes all generated files in this bundle under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Output bundle for `export_nitro_ui` (`margelo/nitro-ui` bare Nitro view module).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportNitroUiOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Generated `Native<Name>.nitro.ts` specification file.
    pub nitro_spec_ts: GeneratedFile,
    /// Generated `<Name>.ts` React/Nitro wrapper file.
    pub view_ts: GeneratedFile,
    /// Generated iOS Swift `HybridView` implementation.
    pub ios_hybrid_swift: GeneratedFile,
    /// Generated Android Kotlin `HybridView` implementation.
    pub android_hybrid_kt: GeneratedFile,
    /// Generated `nitro.json` autolinking manifest.
    pub nitro_json: GeneratedFile,
}

impl ExportNitroUiOutput {
    /// Returns all five generated Nitro UI files.
    pub fn files(&self) -> [&GeneratedFile; 5] {
        [
            &self.nitro_spec_ts,
            &self.view_ts,
            &self.ios_hybrid_swift,
            &self.android_hybrid_kt,
            &self.nitro_json,
        ]
    }

    /// Writes all generated files in this bundle under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Output bundle for `export_flutter`: typed Dart `StatefulWidget` using `dart:ffi`
/// + `package:nativeview_flutter/nativeview_flutter.dart`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportFlutterOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Generated Dart `StatefulWidget` file.
    pub dart_widget: GeneratedFile,
}

impl ExportFlutterOutput {
    /// Returns the generated Flutter widget file.
    pub fn files(&self) -> [&GeneratedFile; 1] {
        [&self.dart_widget]
    }

    /// Writes the generated Flutter widget under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Output bundle for `export_swiftui`: typed SwiftUI `View` wrapping `NvSurfaceRepresentable`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportSwiftUiOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Generated SwiftUI `View` source file.
    pub swift_view: GeneratedFile,
}

impl ExportSwiftUiOutput {
    /// Returns the generated SwiftUI view file.
    pub fn files(&self) -> [&GeneratedFile; 1] {
        [&self.swift_view]
    }

    /// Writes the generated SwiftUI view under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Output bundle for `export_compose`: typed Kotlin `@Composable` wrapping `io.github.nativeview.compose.NvSurface`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportComposeOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Generated Kotlin Jetpack Compose source file.
    pub compose_kt: GeneratedFile,
}

impl ExportComposeOutput {
    /// Returns the generated Jetpack Compose file.
    pub fn files(&self) -> [&GeneratedFile; 1] {
        [&self.compose_kt]
    }

    /// Writes the generated Jetpack Compose file under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Output bundle for `export_web_component`: Light-DOM Custom Element `<nv-...>` + `.d.ts` + typed React `.tsx`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportWebComponentOutput {
    /// Exported view component name.
    pub view_name: String,
    /// Kebab-case custom element tag name (e.g. `"nv-status-badge"`).
    pub tag_name: String,
    /// Generated Custom Element JavaScript module.
    pub element_js: GeneratedFile,
    /// Generated TypeScript declaration file (`.d.ts`).
    pub types_dts: GeneratedFile,
    /// Generated typed React wrapper component (`.tsx`).
    pub react_tsx: GeneratedFile,
}

impl ExportWebComponentOutput {
    /// Returns all three generated Web Component files.
    pub fn files(&self) -> [&GeneratedFile; 3] {
        [&self.element_js, &self.types_dts, &self.react_tsx]
    }

    /// Writes all generated files in this bundle under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, self.files())
    }
}

/// Unified multi-target export bundle returned by [`crate::export_target`] / [`crate::export_all_targets`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MultiTargetExportOutput {
    /// Target framework emitted by this bundle.
    pub target: ExportTarget,
    /// All generated files for this target.
    pub files: Vec<GeneratedFile>,
}

impl MultiTargetExportOutput {
    /// Writes every generated file in this bundle under `out_dir`.
    pub fn write_to_dir(&self, out_dir: &Path) -> Result<Vec<PathBuf>, CodegenError> {
        write_generated_files(out_dir, &self.files)
    }
}

pub(crate) fn write_generated_files<'a>(
    out_dir: &Path,
    files: impl IntoIterator<Item = &'a GeneratedFile>,
) -> Result<Vec<PathBuf>, CodegenError> {
    let iter = files.into_iter();
    let mut written = Vec::with_capacity(iter.size_hint().0);
    for file in iter {
        let dest = out_dir.join(&file.relative_path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CodegenError::io(parent.display().to_string(), e))?;
        }
        std::fs::write(&dest, &file.content)
            .map_err(|e| CodegenError::io(dest.display().to_string(), e))?;
        written.push(dest);
    }
    Ok(written)
}
