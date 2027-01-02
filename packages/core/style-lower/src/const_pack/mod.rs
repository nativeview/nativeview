//! Compile-time AOT `const PackedStyle` eligibility analysis and emitter for `tw!`, `class: "..."`,
//! and `recipe!`.
//!
//! Any unconditional pure-scalar + pure-semantic-color utility sequence compiles directly into a
//! `const __NV_PACKED: ConstPackedStyle` in `.rodata` returning `StyleSpec::ConstPacked(&__NV_PACKED)`
//! — zero `OnceLock`, zero `Arc`, zero runtime `TypedStyle::new()`, and zero heap allocations on
//! mount or reactive switch.

mod lower;
mod values;

use nativeview_style_syntax::{
    ColorSpec, ColorValue, CssLength, FontSizeValue, InsetEdge, LengthUnit, LineHeightValue,
    ParsedClass, RadiusValue, ShadowKind, SizeValue, SpacingValue, StrokeWidth,
    TextOverflowValue, TrackingValue, UtilityDecl,
};
use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};

use super::analyze::ClassifiedVariants;
use super::borders::is_divide_utility;
use super::decoration::{decoration_color_is_static, decoration_length_is_static};
use super::Layer;

use lower::lower_const_utility;

/// Returns `true` when every class in `classes` can be packed at compile time into a
/// `const` [`nativeview_style::ConstPackedStyle`] (pure scalars + live `SemanticColor` ops,
/// zero heap resources, zero conditional rules, zero runtime theme/env reads).
pub(crate) fn can_const_pack_classes(
    classes: &[ParsedClass],
    classified: &[ClassifiedVariants],
) -> bool {
    classes.iter().zip(classified.iter()).all(|(cls, cv)| {
        if cv.impossible {
            return true;
        }
        !cv.needs_theme_or_env()
            && !cv.has_rule_predicate()
            && !cv.is_starting
            && !cv.is_marker
            && !is_divide_utility(&cls.utility)
            && utility_is_const_packable(&cls.utility)
    })
}

/// Emits a zero-`OnceLock`, zero-`Arc` `StyleSpec::ConstPacked(&__NV_PACKED)` block from one or
/// more ordered class layers (e.g. a single `tw!` string or a `recipe!` variant arm).
pub(super) fn emit_const_packed_spec(layers: &[&Layer], records: bool) -> syn::Result<TokenStream> {
    let Some(mut packed) = const_packed_style(layers)? else {
        return Ok(quote! { ::nativeview_style::StyleSpec::Empty });
    };
    let style = quote! { ::nativeview_style::__macro_support::ConstPackedStyle };
    if records && layers.len() > 1 {
        let mut parts = Vec::with_capacity(layers.len());
        for layer in layers {
            parts.extend(const_packed_style(core::slice::from_ref(layer))?);
        }
        let count = parts.len();
        packed = quote! {
            #packed.made_of({
                static __NV_LAYERS: [#style; #count] = [#(#parts),*];
                &__NV_LAYERS
            })
        };
    }
    Ok(quote! {
        {
            static __NV_PACKED: #style = #packed;
            ::nativeview_style::StyleSpec::ConstPacked(&__NV_PACKED)
        }
    })
}

/// The `ConstPackedStyle` that `layers` make together, or `None` when no class of them can apply.
fn const_packed_style(layers: &[&Layer]) -> syn::Result<Option<TokenStream>> {
    let ms = quote! { ::nativeview_style::__macro_support };
    let mut builder = quote! { #ms::ConstStyleBuilder::new() };
    let mut emitted_any = false;
    for layer in layers {
        for (cls, cv) in layer.classes.iter().zip(&layer.classified) {
            if cv.impossible {
                continue;
            }
            emitted_any = true;
            builder = lower_const_utility(builder, &cls.utility, layer.span)?;
        }
    }
    if !emitted_any {
        return Ok(None);
    }
    // The constant records the location of this call, so the call stands where the literal does.
    let args = quote! {
        &__NV_WORDS,
        __NV_BUILDER.layout_mask(),
        __NV_BUILDER.style_mask(),
        __NV_BUILDER.layout_ext_mask(),
        __NV_BUILDER.extra_mask(),
    };
    let packed = quote_spanned! { layers[0].span =>
        ::nativeview_style::__macro_support::ConstPackedStyle::from_validated(#args)
    };
    Ok(Some(quote! {
        {
            #[allow(clippy::approx_constant)]
            const __NV_BUILDER: #ms::ConstStyleBuilder = #builder;
            const __NV_LEN: ::core::primitive::usize = __NV_BUILDER.word_len();
            static __NV_WORDS: [::core::primitive::u32; __NV_LEN] =
                __NV_BUILDER.write_into::<__NV_LEN>();
            #packed
        }
    }))
}

fn utility_is_const_packable(u: &UtilityDecl) -> bool {
    match u {
        UtilityDecl::Group(None)
        | UtilityDecl::Peer(None)
        | UtilityDecl::Container { name: None, .. }
        | UtilityDecl::Display(_)
        | UtilityDecl::Position(_)
        | UtilityDecl::ZIndex(_)
        | UtilityDecl::Order(_)
        | UtilityDecl::FlexDirection(_)
        | UtilityDecl::FlexWrap(_)
        | UtilityDecl::FlexShorthand(_)
        | UtilityDecl::FlexGrow(_)
        | UtilityDecl::FlexShrink(_)
        | UtilityDecl::AlignItems(_)
        | UtilityDecl::AlignSelf(_)
        | UtilityDecl::JustifyContent(_)
        | UtilityDecl::GridAutoFlow(_)
        | UtilityDecl::ColSpan(_)
        | UtilityDecl::RowSpan(_)
        | UtilityDecl::ColStart(_)
        | UtilityDecl::ColEnd(_)
        | UtilityDecl::RowStart(_)
        | UtilityDecl::RowEnd(_)
        | UtilityDecl::AspectRatio(_)
        | UtilityDecl::CornerCurve(_)
        | UtilityDecl::FontWeight(_)
        | UtilityDecl::Italic(_)
        | UtilityDecl::TextAlign(_)
        | UtilityDecl::TextDecoration(_)
        | UtilityDecl::TextDecorationStyle(_)
        | UtilityDecl::TextTransform(_)
        | UtilityDecl::ListStyleType(_)
        | UtilityDecl::ListStylePosition(_)
        | UtilityDecl::WhiteSpace(_)
        | UtilityDecl::TextWrap(_)
        | UtilityDecl::WordBreak(_)
        | UtilityDecl::Truncate
        | UtilityDecl::LineClamp(_)
        | UtilityDecl::TextOverflow(TextOverflowValue::Ellipsis | TextOverflowValue::Clip)
        | UtilityDecl::VerticalAlign(_)
        | UtilityDecl::UserSelect(_)
        | UtilityDecl::Opacity(_)
        | UtilityDecl::Overflow { .. }
        | UtilityDecl::ScrollSnapAlign(_)
        | UtilityDecl::ScrollSnapStop(_)
        | UtilityDecl::Cursor(_)
        | UtilityDecl::PointerEvents(_)
        | UtilityDecl::TouchAction(_)
        | UtilityDecl::HitOutset { .. }
        | UtilityDecl::Scale { .. }
        | UtilityDecl::Rotate(_)
        | UtilityDecl::RotateX(_)
        | UtilityDecl::RotateY(_)
        | UtilityDecl::SkewX(_)
        | UtilityDecl::SkewY(_)
        | UtilityDecl::Perspective(_)
        | UtilityDecl::PerspectiveOrigin(_)
        | UtilityDecl::TransformStyle3d(_)
        | UtilityDecl::BackfaceHidden(_)
        | UtilityDecl::TransformOrigin(_)
        | UtilityDecl::Isolate(_)
        | UtilityDecl::MixBlendMode(_)
        | UtilityDecl::Visibility(_)
        | UtilityDecl::BorderStyle(_)
        | UtilityDecl::BorderCornerJoin(_)
        | UtilityDecl::OutlineStyle(_)
        | UtilityDecl::Shadow(ShadowKind::None) => true,

        UtilityDecl::Inset { edge, value, .. } => {
            !matches!(edge, InsetEdge::Start | InsetEdge::End) && size_is_const(value)
        }
        UtilityDecl::Padding { edge, value } | UtilityDecl::Margin { edge, value } => {
            let _ = edge;
            spacing_is_const(value)
        }
        UtilityDecl::Gap { value, .. } => spacing_is_const(value),
        UtilityDecl::Size { value, .. }
        | UtilityDecl::Translate { value, .. }
        | UtilityDecl::TranslateZ { value, .. } => size_is_const(value),
        UtilityDecl::BgColor(c)
        | UtilityDecl::TextColor(c)
        | UtilityDecl::BorderColor(c)
        | UtilityDecl::OutlineColor(c) => color_is_const_or_semantic(c),
        UtilityDecl::BorderWidth(w) | UtilityDecl::OutlineWidth(w) => stroke_is_const(*w),
        UtilityDecl::OutlineOffset(len) => css_length_is_const_px(*len),
        UtilityDecl::TextDecorationColor(c) => decoration_color_is_static(c),
        UtilityDecl::TextDecorationThickness(len) | UtilityDecl::TextUnderlineOffset(len) => {
            decoration_length_is_static(len)
        }
        UtilityDecl::BorderRadius(r) => radius_is_const(*r),
        UtilityDecl::CornerRadiusConcentric(min) => {
            min.as_ref().is_none_or(|l| css_length_is_const_px(*l))
        }
        UtilityDecl::FontSize { size, line_height } => {
            font_size_is_const(*size)
                && line_height.as_ref().is_none_or(|lh| line_height_is_const(*lh))
        }
        UtilityDecl::LineHeight(lh) => line_height_is_const(*lh),
        UtilityDecl::LetterSpacing(tr) => tracking_is_const(*tr),

        // Heap resources, Scroll sync, named selectors, BoxBorders/BoxShape, GridTracks, CalcTable,
        // Filters, Gradients, Motion, and theme-scaled tokens stay on Packed/Semantic/Themed paths.
        UtilityDecl::Group(Some(_))
        | UtilityDecl::Peer(Some(_))
        | UtilityDecl::Container { name: Some(_), .. }
        | UtilityDecl::GridCols(_)
        | UtilityDecl::GridRows(_)
        | UtilityDecl::GridAutoCols(_)
        | UtilityDecl::GridAutoRows(_)
        | UtilityDecl::BgConic(_)
        | UtilityDecl::GradientStop { .. }
        | UtilityDecl::SideBorderWidth { .. }
        | UtilityDecl::SideBorderColor { .. }
        | UtilityDecl::SideBorderStyle { .. }
        | UtilityDecl::StripeWidth { .. }
        | UtilityDecl::StripeColor(_)
        | UtilityDecl::StripeNone
        | UtilityDecl::RingColor(_)
        | UtilityDecl::RingOffsetColor(_)
        | UtilityDecl::RingWidth(_)
        | UtilityDecl::RingOffsetWidth(_)
        | UtilityDecl::RingInset
        | UtilityDecl::DivideWidth { .. }
        | UtilityDecl::DivideReverse(_)
        | UtilityDecl::DivideColor(_)
        | UtilityDecl::DivideStyle(_)
        | UtilityDecl::SideBorderRadius { .. }
        | UtilityDecl::CornerBorderRadius { .. }
        | UtilityDecl::CornerShape { .. }
        | UtilityDecl::FontFamily(_)
        | UtilityDecl::TextOverflow(TextOverflowValue::Token(_))
        | UtilityDecl::FontNumeric(_)
        | UtilityDecl::FontFeatures(_)
        | UtilityDecl::Filter { .. }
        | UtilityDecl::Shadow(_)
        | UtilityDecl::Overscroll { .. }
        | UtilityDecl::Scrollbars(_)
        | UtilityDecl::ScrollSnapAxis(_)
        | UtilityDecl::ScrollSnapStrictness(_)
        | UtilityDecl::ScrollPadding { .. }
        | UtilityDecl::FadingEdge(_)
        | UtilityDecl::Transition(_)
        | UtilityDecl::DurationMs(_)
        | UtilityDecl::DelayMs(_)
        | UtilityDecl::Ease(_)
        | UtilityDecl::Animate(_)
        | UtilityDecl::MaskNone
        | UtilityDecl::MaskMode(_)
        | UtilityDecl::ClipPathSvg(_)
        | UtilityDecl::ClipPathNone
        | UtilityDecl::MaskLinearAngle(_)
        | UtilityDecl::MaskRadial { .. }
        | UtilityDecl::MaskRadialAt { .. }
        | UtilityDecl::MaskConicAngle(_)
        | UtilityDecl::MaskEdgeStop { .. }
        | UtilityDecl::MaskUrl(_) => false,
    }
}

fn color_is_const_or_semantic(spec: &ColorSpec) -> bool {
    matches!(spec.color, ColorValue::Semantic(_)) || super::static_check::color_is_static(spec)
}

fn spacing_is_const(v: &SpacingValue) -> bool {
    match v {
        SpacingValue::Scale(step) => *step == 0.0,
        SpacingValue::OnePx { .. } | SpacingValue::Auto => true,
        SpacingValue::Length(len) => css_length_is_const_px(*len),
        SpacingValue::Calc(_)
        | SpacingValue::SafeArea
        | SpacingValue::Keyboard
        | SpacingValue::CustomVar { .. } => false,
    }
}

fn size_is_const(v: &SizeValue) -> bool {
    match v {
        SizeValue::Scale(step) => *step == 0.0,
        SizeValue::OnePx
        | SizeValue::Full
        | SizeValue::Auto
        | SizeValue::Screen
        | SizeValue::Dvh
        | SizeValue::Svh
        | SizeValue::Lvh
        | SizeValue::Dvw
        | SizeValue::Svw
        | SizeValue::Lvw
        | SizeValue::Fit
        | SizeValue::Min
        | SizeValue::Max
        | SizeValue::None
        | SizeValue::Named(_)
        | SizeValue::Fraction(_, _) => true,
        SizeValue::FitContent(len) => css_length_is_const_px(*len),
        SizeValue::Length(len) => css_length_is_const_dim(*len),
        SizeValue::Calc(_) | SizeValue::Safe | SizeValue::CustomVar(_) => false,
    }
}

fn stroke_is_const(w: StrokeWidth) -> bool {
    match w {
        StrokeWidth::Px(_) | StrokeWidth::None => true,
        StrokeWidth::Hairline => false,
        StrokeWidth::Length(len) => css_length_is_const_px(len),
    }
}

fn radius_is_const(r: RadiusValue) -> bool {
    match r {
        RadiusValue::Length(len) => css_length_is_const_px(len),
        other => super::static_check::radius_is_static(&other),
    }
}

fn font_size_is_const(fs: FontSizeValue) -> bool {
    match fs {
        FontSizeValue::Length(len) => css_length_is_const_px(len),
        _ => false,
    }
}

fn line_height_is_const(lh: LineHeightValue) -> bool {
    match lh {
        LineHeightValue::None
        | LineHeightValue::Tight
        | LineHeightValue::Snug
        | LineHeightValue::Normal
        | LineHeightValue::Relaxed
        | LineHeightValue::Loose
        | LineHeightValue::Ratio(_) => true,
        LineHeightValue::Scale(step) => step == 0.0,
        LineHeightValue::Length(len) => css_length_is_const_px(len),
    }
}

fn tracking_is_const(tr: TrackingValue) -> bool {
    match tr {
        TrackingValue::Normal => true,
        TrackingValue::Length(len) => css_length_is_const_px(len),
        _ => false,
    }
}

fn css_length_is_const_px(len: CssLength) -> bool {
    matches!(len.unit, LengthUnit::Px | LengthUnit::Unitless)
}

fn css_length_is_const_dim(len: CssLength) -> bool {
    !matches!(len.unit, LengthUnit::Rem | LengthUnit::Em | LengthUnit::Ch)
}
