//! Component Page overlay protocol types and static component inspection metadata (`devtools` feature).

use nativeview_codec::NvCodec;
use serde::{Deserialize, Serialize};

use super::origin::SourcePlace;

/// Surroundings environment applied to the in-app Component Page overlay without remounting it.
///
/// Every override field defaults to `None` so the Component Page inherits the app's active
/// theme, brand tokens, contrast, text scale, and layout width until the user explicitly changes
/// a control in DevTools. Preview cells are inert by default (`interactive: false`) so clicking
/// a preview never mutates app state unless opted in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, NvCodec)]
pub struct ComponentPageSurroundings {
    /// `None` inherits app polarity; `Some(true)` forces dark, `Some(false)` forces light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<bool>,
    /// `None` inherits app contrast; `Some(true)` forces WCAG high contrast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_contrast: Option<bool>,
    /// `None` inherits app Dynamic Type text scale; `Some(v)` clamps to `[0.75, 2.5]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_scale: Option<f32>,
    /// `None` inherits/auto-fits sheet width; `Some(v)` clamps to `[240.0, 3840.0]` dp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_width: Option<f32>,
    /// `false` (default) makes preview cells pointer-inert; `true` allows interacting with them.
    #[serde(default)]
    pub interactive: bool,
}

impl ComponentPageSurroundings {
    /// Maximum sheet width cap in logical dp.
    pub const MAX_SHEET_WIDTH: f32 = 1280.0;

    /// Returns a sanitized copy with finite clamped `text_scale` and `preview_width`.
    #[inline]
    pub fn sanitized(mut self) -> Self {
        self.text_scale = self
            .text_scale
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.75, 2.5));
        self.preview_width = self
            .preview_width
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(240.0, 3840.0));
        self
    }

    /// Returns the effective visible preview width clamped to `sheet_cap`, if overridden.
    #[inline]
    pub fn effective_preview_width(self, sheet_cap: f32) -> Option<f32> {
        let cap = if sheet_cap.is_finite() && sheet_cap > 0.0 {
            sheet_cap.clamp(240.0, Self::MAX_SHEET_WIDTH)
        } else {
            Self::MAX_SHEET_WIDTH
        };
        self.sanitized().preview_width.map(|w| w.min(cap))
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
        /// Optional outermost-first index into the selected node's component stack (disambiguates
        /// stacked same-component frames such as `Pressable > Pressable`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stack_index: Option<u16>,
        /// Initial surroundings environment.
        surroundings: ComponentPageSurroundings,
        /// Optional static component metadata (props, recipe, uses, shared) for header/data-only display.
        meta: Option<Box<ComponentInfo>>,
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
    /// Active case index on the selected use (`None` for an unset optional prop).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_case: Option<u32>,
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
    /// Raw `NodeId` of the mounted Component Page overlay root (`None` when closed or pending).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_root: Option<u32>,
}
