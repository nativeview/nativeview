//! Open typed design-token contract: deterministic [`TokenId`]s, built-in semantic enums,
//! zero-alloc [`ColorRef`] / [`ColorExpr`] / [`LengthExpr`], [`ThemeValues`] / [`ThemeOverride`],
//! and runtime [`PlatformKind`] / [`StyleEnv`].

mod env;
mod expr;
mod hash;
mod pack;
mod semantic;
mod theme;

use std::borrow::Cow;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_store::Length;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{BoxShadow, TextTransform};

pub use env::{
    clear_runtime_platform_kind, scoped_runtime_platform_kind, set_runtime_platform_kind,
    PlatformKind, RuntimePlatformKindGuard, StyleEnv,
};
pub use expr::{ChannelOp, ColorExpr, ColorRef, IntoColorExpr, LengthExpr};
pub use nativeview_abi::{Polarity, SemanticColor, TokenId};
pub use pack::{CssPropertyDef, CssPropertySyntax, CssThemePack, CustomVariantDef, IntoTokenValue};
pub use semantic::{SafeAreaEdge, SemanticRadius, SemanticShadow, SemanticTextSize};
pub use theme::{radii_from_base, ThemeOverride, ThemeValues, DEFAULT_TEXT_SIZES};

/// Border stroke style token value (`none`, `solid`, `dashed`, `dotted`, `double`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum BorderStyle {
    /// No border stroke (`none`).
    None = 0,
    /// Continuous solid stroke (`solid`, default).
    #[default]
    Solid = 1,
    /// Dashed stroke (`dashed`).
    Dashed = 2,
    /// Dotted stroke (`dotted`).
    Dotted = 3,
    /// Double-line stroke (`double`).
    Double = 4,
}

/// Line-height design token value (`auto`, unitless ratio multiplier, or fixed logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LineHeight {
    /// Platform/font default line height (`normal`).
    #[default]
    Auto,
    /// Unitless multiplier of the element's font size (e.g. `1.5`).
    Ratio(f32),
    /// Fixed logical pixel line height (e.g. `24.0`).
    Px(f32),
}

impl LineHeight {
    /// Converts this line-height token into a [`Length`] suitable for [`crate::TypedStyle::line_height`].
    #[inline]
    pub fn to_length(self) -> Length {
        match self {
            Self::Auto => Length::AUTO,
            Self::Ratio(ratio) => {
                let pct = crate::TypedStyle::sanitize(ratio * 100.0).max(0.0);
                Length::percent(pct)
            }
            Self::Px(px) => Length::points(crate::TypedStyle::sanitize(px).max(0.0)),
        }
    }
}

impl From<LineHeight> for Length {
    #[inline]
    fn from(lh: LineHeight) -> Self {
        lh.to_length()
    }
}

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
    /// Solid, wide-gamut, or gradient background fill token value.
    BackgroundFill(Arc<BackgroundFill>),
    /// Border stroke style token value (`solid`, `dashed`, `dotted`, `double`, `none`).
    BorderStyle(BorderStyle),
    /// Text case transformation token value (`none`, `uppercase`, `lowercase`, `capitalize`).
    TextTransform(TextTransform),
    /// CSS numeric font weight token value (`1..=1000`).
    FontWeight(u16),
    /// Line-height token value (`auto`, unitless ratio, or logical pixels).
    LineHeight(LineHeight),
    /// Complete 9-step [`SemanticRadius`] corner-radius scale token value.
    RadiusScale([f32; SemanticRadius::COUNT]),
}
