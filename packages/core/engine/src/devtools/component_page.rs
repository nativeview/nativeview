//! Component Page overlay protocol types and static component inspection metadata (`devtools` feature).

use nativeview_codec::NvCodec;
use serde::{Deserialize, Serialize};

use super::origin::SourcePlace;

/// Surroundings environment applied to the in-app Component Page overlay without remounting it.
///
/// Mirrors `ComponentWorkbench` (`WorkbenchPreset`): color scheme polarity, high contrast,
/// Dynamic Type text scale, and preview container width.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, NvCodec)]
pub struct ComponentPageSurroundings {
    /// `true` for dark color scheme, `false` for light.
    pub dark: bool,
    /// Enables WCAG high-contrast theme tokens.
    pub high_contrast: bool,
    /// Dynamic Type text scale multiplier (clamped to `[0.75, 2.5]`).
    pub text_scale: f32,
    /// Preview container width in logical dp (clamped to `[240.0, 3840.0]`).
    pub preview_width: f32,
}

impl Default for ComponentPageSurroundings {
    #[inline]
    fn default() -> Self {
        Self {
            dark: false,
            high_contrast: false,
            text_scale: 1.0,
            preview_width: 960.0,
        }
    }
}

impl ComponentPageSurroundings {
    /// Returns a sanitized copy with finite clamped `text_scale` and `preview_width`.
    #[inline]
    pub fn sanitized(mut self) -> Self {
        self.text_scale = if self.text_scale.is_finite() {
            self.text_scale.clamp(0.75, 2.5)
        } else {
            1.0
        };
        self.preview_width = if self.preview_width.is_finite() {
            self.preview_width.clamp(240.0, 3840.0)
        } else {
            960.0
        };
        self
    }
}

/// Query identifying a `#[component]` by name or source place (`FILE:LINE:COLUMN`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub enum ComponentQuery {
    /// Component name (e.g. `"KpiCard"`).
    Name(String),
    /// Source place of the component definition, a call site, or a node inside its body.
    Place(SourcePlace),
}

/// One parameter declared on a `#[component]` function.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentPropInfo {
    /// Parameter / prop name.
    pub name: String,
    /// Rust type expression as written in the signature.
    pub ty: String,
    /// Explicit `#[prop(default = ...)]` expression, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// `true` when callers must supply this prop.
    pub required: bool,
}

/// One variant axis declared in a component's `recipe!`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentAxisMeta {
    /// Axis name (e.g. `"variant"`, `"size"`, `"disabled"`).
    pub name: String,
    /// Enum type name (e.g. `"KpiCardVariant"` or `"bool"`).
    pub enum_name: String,
    /// Case names in declaration order (e.g. `["Default", "Compact"]` or `["false", "true"]`).
    pub cases: Vec<String>,
    /// Default case name, if declared or inferred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

/// `recipe!` definition associated with a `#[component]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentRecipeInfo {
    /// Recipe struct name (e.g. `"KpiCardRecipe"`).
    pub name: String,
    /// Declared slot names in order (e.g. `["root", "title"]`).
    pub slots: Vec<String>,
    /// Variant axes declared on the recipe.
    pub axes: Vec<ComponentAxisMeta>,
}

/// One call site invoking a component across the tracked project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentUseSite {
    /// Source file path (relative to workspace root when inside the workspace).
    pub file: String,
    /// 1-based line number.
    pub line: u32,
    /// 1-based display-width column.
    pub col: u32,
    /// Passed `(name_or_position, expression)` arguments at this call site.
    pub args: Vec<(String, String)>,
}

/// Structured component inspection result returned by `nv_get_component` and `SourceRequest::Component`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentInfo {
    /// Component identifier name.
    pub name: String,
    /// Definition file path.
    pub file: String,
    /// 1-based definition line.
    pub line: u32,
    /// 1-based definition column.
    pub col: u32,
    /// All declared props in signature order.
    pub props: Vec<ComponentPropInfo>,
    /// Associated `recipe!` metadata, if the component uses one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<ComponentRecipeInfo>,
    /// All call sites invoking this component across the project.
    pub uses: Vec<ComponentUseSite>,
    /// Values (`TypedStyle` chains, `const`s, helpers) that stay shared across variants.
    pub shared: Vec<SourcePlace>,
}

/// Command sent from DevTools to the running app to open, update, query, or close the Component Page overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, NvCodec)]
pub enum ComponentPageRequest {
    /// Opens the Component Page overlay inside the selected component use's reactive scope.
    Open {
        /// Selected `NodeId` raw value inside the target component use (`None` for unmounted data-only view).
        node_id: Option<u32>,
        /// Optional component definition place to pick a specific ancestor component when nested.
        defined: Option<SourcePlace>,
        /// Initial surroundings environment.
        surroundings: ComponentPageSurroundings,
        /// Optional static component metadata (props, recipe, uses, shared) for header/data-only display.
        meta: Option<ComponentInfo>,
    },
    /// Updates surroundings on an already-open Component Page without remounting it.
    UpdateSurroundings(ComponentPageSurroundings),
    /// Closes the Component Page overlay if open.
    Close,
    /// Queries the current Component Page overlay state.
    Status,
}

/// Summary of one live axis rendered on the Component Page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, NvCodec)]
pub struct ComponentPageAxisInfo {
    /// Component prop name for this axis.
    pub name: String,
    /// `true` if this is a boolean flag axis.
    pub is_bool: bool,
    /// Case names in declaration order.
    pub cases: Vec<String>,
    /// Active case index on the selected use.
    pub active_case: u32,
}

/// Live status snapshot of the in-app Component Page overlay.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, NvCodec)]
pub struct ComponentPageStatus {
    /// Whether the Component Page overlay is currently open.
    pub open: bool,
    /// Displayed component name, if open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// Definition place, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defined: Option<SourcePlace>,
    /// Number of currently mounted uses of this component in the app.
    pub active_uses: u32,
    /// `true` when live repeatable instances are mounted; `false` when showing the data-only fallback.
    pub repeatable: bool,
    /// Non-repeatable input parameter names that prevented live repetition (if any).
    pub missing_inputs: Vec<String>,
    /// Live overrideable axes discovered on the mounted use.
    pub axes: Vec<ComponentPageAxisInfo>,
    /// Current surroundings applied to the Component Page.
    pub surroundings: ComponentPageSurroundings,
}
