//! Shared Intermediate Representation (IR) for bi-directional React Native <-> NV codegen.

mod outputs;

use serde::{Deserialize, Serialize};

pub use outputs::{
    ExportComposeOutput, ExportFlutterOutput, ExportNitroUiOutput, ExportRnOutput,
    ExportSwiftUiOutput, ExportTarget, ExportWebComponentOutput, GeneratedFile, ImportRnOutput,
    MultiTargetExportOutput,
};
pub(crate) use outputs::write_generated_files;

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
