//! Zero-proc-macro Tailwind CSS v4 and Uniwind utility class parser and compile-time
//! `@theme` / `@variant` CSS stylesheet parser with exact byte spans and bounded edit-distance
//! error suggestions.
//!
//! `nativeview-style-syntax` depends only on `nativeview-hash` (no `syn` or `proc-macro2`),
//! making it reusable across compile-time proc-macros, CLI/hot-reload tooling, and build scripts.
//!
//! ## Quick Start
//!
//! Parse composable Tailwind CSS v4 + Uniwind utility classes:
//!
//! ```rust
//! use nativeview_style_syntax::{
//!     parse_classes, ColorAlpha, ColorValue, GroupState, SemanticColor, UtilityDecl, Variant,
//! };
//!
//! let list = parse_classes("dark:md:group-hover:bg-primary/80 ios:pt-safe")
//!     .expect("valid utility classes");
//! assert_eq!(list.len(), 2);
//!
//! let first = &list.classes[0];
//! assert_eq!(first.variants.len(), 3);
//! assert!(matches!(first.variants[2].kind, Variant::Group(ref g) if g.state == GroupState::Hover));
//! assert!(matches!(
//!     first.utility,
//!     UtilityDecl::BgColor(ref spec)
//!         if spec.color == ColorValue::Semantic(SemanticColor::Primary)
//!         && spec.alpha == Some(ColorAlpha::Percent(80.0))
//! ));
//! ```
//!
//! Parse a Tailwind CSS v4 / shadcn `@theme` stylesheet:
//!
//! ```rust
//! use nativeview_style_syntax::{parse_css_theme, CssColorExpr, CssValue, ThemeScope};
//!
//! let css = r#"
//!     @theme inline {
//!         --color-primary: oklch(0.65 0.22 260);
//!         --radius-md: 0.5rem;
//!     }
//!     .dark {
//!         --color-primary: oklch(0.75 0.2 260);
//!     }
//! "#;
//! let sheet = parse_css_theme(css).expect("valid CSS theme");
//! assert_eq!(sheet.rules.len(), 2);
//! assert_eq!(sheet.rules[0].scope, ThemeScope::Theme { inline: true });
//! assert!(matches!(
//!     sheet.rules[0].declarations[0].value,
//!     CssValue::Color(CssColorExpr::Oklch { .. })
//! ));
//! ```
//!
//! ## Key Types & Functions
//!
//! - [`parse_classes`] & [`parse_class_token`] — parse whitespace-separated utility classes with
//!   variant stacks and exact [`ByteSpan`]s.
//! - [`parse_css_theme`] & [`parse_color_expr`] — parse `@theme`, `@theme inline`, `:root`,
//!   `.dark`, `[data-theme="..."]`, `@layer theme`, and nested `@variant` blocks.
//! - [`StyleSyntaxError`] & [`CssParseError`] — structured diagnostics with byte spans, `line:col`
//!   locations, and bounded Damerau-Levenshtein `"Did you mean '...'?"` suggestions.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod classes;
pub mod css;
pub mod error;
pub mod eval;
pub mod span;

/// Filter function values carried by [`UtilityDecl::Filter`].
pub use nativeview_tables::filter::Filter;
/// RPN `calc()` instruction carried by [`SizeValue::Calc`] / [`SpacingValue::Calc`].
pub use nativeview_tables::tables::CalcOp;
pub use classes::color::{
    classify_static_color, ColorAlpha, ColorSpec, ColorValue, PaletteFamily, PaletteShade,
    SemanticColor,
};
pub use classes::suggest::{KNOWN_UTILITIES, KNOWN_VARIANTS};
pub use classes::calc_rpn::{is_css_math_call, parse_css_math_rpn};
pub use classes::utility::{
    AlignItemsKind, AlignSelfKind, AnimationPreset, AspectValue, Axis2D, BgConicSpec,
    BlendModeKind, BorderCornerJoinKind, BorderSide, BorderStyleKind, ConicGradientStopSpec,
    ContainerKind, Corner, CornerCurveKind, CursorValue, DisplayKind, EasingKind, FlexDir,
    FlexShorthand, FlexWrapKind, FontFamilyKind, FontSizeValue, GradientStopDecl,
    GradientStopSlot, GridAutoFlowKind, GridAutoTrack, GridLineValue, GridSpan, GridTemplate,
    InsetEdge, JustifyContentKind, LineHeightValue, MaskEdge, MaskModeKind, MaskStopBound,
    MaskStopValue, NamedSizeToken, OverflowKind, OverscrollKind, PositionKind, RadiusValue,
    RoundedSideTarget, ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness,
    ScrollbarsKind, ShadowKind, SizeProperty, SizeValue, SpacingEdge, SpacingValue, StripeSide,
    StrokeWidth, TextAlignKind, TextDecorationKind, TextDecorationStyleKind, TextOverflowValue,
    TextTransformKind, TextWrapKind, TouchActionKind, TrackingValue, TransformOrigin,
    TransitionPreset, UserSelectKind, UtilityDecl, VisibilityKind, WhiteSpaceKind, WordBreakKind,
    ZIndexValue,
};
pub use classes::variant::{
    classify_static_variant, parse_custom_variant_condition, AnchoredFallback, BreakpointVariant,
    ColorSchemeVariant, ContainerSizeQuery, ContainerVariant, DataAttrVariant, EnvironmentVariant,
    GroupState, GroupVariant, HasStateKind, HasVariant, InteractiveVariant, ParsedVariant,
    PeerState, PeerVariant, PlatformVariant, SemanticStateVariant, Variant,
};
pub use classes::{
    iter_whitespace_tokens, parse_class_token, parse_class_token_with_custom_variants,
    parse_classes, parse_classes_with_custom_variants, ParsedClass, ParsedClassList,
};
pub use css::{
    parse_color_expr, parse_css_theme, parse_css_value, ColorMixStop, CssColorExpr,
    CssColorMixSpace, CssLength, CssPropertyRule, CssPropertySyntax, CssThemeSheet, CssValue,
    CustomVariantDecl, HueInterpolation, LengthUnit, OklchChannel, Polarity, RelativeChannelExpr,
    Rgba8, ThemeDecl, ThemePropKind, ThemeRule, ThemeScope,
};
pub use error::{bounded_edit_distance, closest_match, CssParseError, StyleSyntaxError};
pub use span::{
    hash_style_key, line_col_at, recipe_variant_enum_name, snake_to_pascal_case, ByteSpan, LineCol,
};
