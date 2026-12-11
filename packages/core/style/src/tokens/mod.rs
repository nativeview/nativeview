//! Open typed design-token contract: deterministic [`TokenId`]s, built-in semantic enums,
//! zero-alloc [`ColorRef`] / [`ColorExpr`] / [`LengthExpr`], [`ThemeValues`] / [`ThemeOverride`],
//! and runtime [`PlatformKind`] / [`StyleEnv`].

mod env;
mod expr;
mod pack;
mod semantic;
mod theme;

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_tables::tables::BoxShadow;

pub use env::{
    clear_runtime_platform_kind, scoped_runtime_platform_kind, set_runtime_platform_kind,
    PlatformKind, RuntimePlatformKindGuard, StyleEnv,
};
pub use expr::{ColorExpr, ColorRef, IntoColorExpr, LengthExpr};
pub use nativeview_tables::style::semantic::{SemanticColor, TokenId};
pub use pack::{CssThemePack, IntoTokenValue};
pub use semantic::{SafeAreaEdge, SemanticRadius, SemanticShadow, SemanticTextSize};
pub use theme::{radii_from_base, ThemeOverride, ThemeValues, DEFAULT_TEXT_SIZES};

/// Heterogeneous value stored for custom tokens in [`ThemeValues::custom`].
#[derive(Debug, Clone, PartialEq)]
pub enum TokenValue {
    /// sRGB color token value.
    Color(ColorRgba),
    /// Logical pixel length token value.
    Length(f32),
    /// Font-family name or stack token value.
    FontFamily(Cow<'static, str>),
    /// Box-shadow list token value.
    Shadow(Arc<[BoxShadow]>),
}
