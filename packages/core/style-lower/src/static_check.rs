//! Static-vs-themed/semantic analysis helpers for `tw!` and `recipe!` lowering.

use nativeview_style_syntax::{
    ColorSpec, ColorValue, CssLength, FontSizeValue, GradientStopDecl, InsetEdge, LengthUnit,
    LineHeightValue, MaskStopValue, ParsedClass, RadiusValue, ShadowKind, SizeValue, SpacingEdge,
    SpacingValue, StrokeWidth, TrackingValue, UtilityDecl,
};

use super::analyze::ClassifiedVariants;
use super::decoration::{decoration_color_is_static, decoration_length_is_static};
use crate::color_lower::math::color_expr_is_dynamic;

/// Returns `true` when EVERY parsed class in `classes` can be lowered to a pure static `TypedStyle`
/// with zero `ThemeValues` or `StyleEnv` reads.
pub(crate) fn is_static_classes(
    classes: &[ParsedClass],
    classified: &[ClassifiedVariants],
) -> bool {
    classes
        .iter()
        .zip(classified.iter())
        .all(|(cls, cv)| {
            if cv.impossible {
                return true;
            }
            !cv.needs_theme_or_env() && utility_is_static(&cls.utility)
        })
}

pub(crate) fn utility_is_static(u: &UtilityDecl) -> bool {
    match u {
        UtilityDecl::Group(_)
        | UtilityDecl::Peer(_)
        | UtilityDecl::Container { .. }
        | UtilityDecl::Display(_)
        | UtilityDecl::Position(_)
        | UtilityDecl::ZIndex(_)
        | UtilityDecl::FlexDirection(_)
        | UtilityDecl::FlexWrap(_)
        | UtilityDecl::FlexShorthand(_)
        | UtilityDecl::FlexGrow(_)
        | UtilityDecl::FlexShrink(_)
        | UtilityDecl::Order(_)
        | UtilityDecl::AlignItems(_)
        | UtilityDecl::AlignSelf(_)
        | UtilityDecl::JustifyContent(_)
        | UtilityDecl::GridCols(_)
        | UtilityDecl::GridRows(_)
        | UtilityDecl::GridAutoCols(_)
        | UtilityDecl::GridAutoRows(_)
        | UtilityDecl::GridAutoFlow(_)
        | UtilityDecl::ColSpan(_)
        | UtilityDecl::RowSpan(_)
        | UtilityDecl::ColStart(_)
        | UtilityDecl::ColEnd(_)
        | UtilityDecl::RowStart(_)
        | UtilityDecl::RowEnd(_)
        | UtilityDecl::AspectRatio(_)
        | UtilityDecl::CornerCurve(_)
        | UtilityDecl::CornerShape { .. }
        | UtilityDecl::FontWeight(_)
        | UtilityDecl::Italic(_)
        | UtilityDecl::TextAlign(_)
        | UtilityDecl::TextDecoration(_)
        | UtilityDecl::TextDecorationStyle(_)
        | UtilityDecl::TextTransform(_)
        | UtilityDecl::ListStyleType(_)
        | UtilityDecl::ListStylePosition(_)
        | UtilityDecl::WhiteSpace(_)
        | UtilityDecl::WordBreak(_)
        | UtilityDecl::TextWrap(_)
        | UtilityDecl::Truncate
        | UtilityDecl::LineClamp(_)
        | UtilityDecl::TextOverflow(_)
        | UtilityDecl::UserSelect(_)
        | UtilityDecl::FontNumeric(_)
        | UtilityDecl::FontFeatures(_)
        | UtilityDecl::VerticalAlign(_)
        | UtilityDecl::Opacity(_)
        | UtilityDecl::Filter { .. }
        | UtilityDecl::Overflow { .. }
        | UtilityDecl::Overscroll { .. }
        | UtilityDecl::Scrollbars(_)
        | UtilityDecl::ScrollSnapAxis(_)
        | UtilityDecl::ScrollSnapStrictness(_)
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
        | UtilityDecl::MaskNone
        | UtilityDecl::MaskMode(_)
        | UtilityDecl::MaskLinearAngle(_)
        | UtilityDecl::MaskRadial { .. }
        | UtilityDecl::MaskRadialAt { .. }
        | UtilityDecl::MaskConicAngle(_)
        | UtilityDecl::MaskUrl(_)
        | UtilityDecl::ClipPathSvg(_)
        | UtilityDecl::ClipPathNone
        | UtilityDecl::Visibility(_)
        | UtilityDecl::Transition(_)
        | UtilityDecl::DurationMs(_)
        | UtilityDecl::DelayMs(_)
        | UtilityDecl::Ease(_)
        | UtilityDecl::Animate(_)
        | UtilityDecl::BorderStyle(_)
        | UtilityDecl::BorderCornerJoin(_)
        | UtilityDecl::StripeNone
        | UtilityDecl::SideBorderStyle { .. }
        | UtilityDecl::OutlineStyle(_)
        | UtilityDecl::RingInset
        | UtilityDecl::DivideReverse(_)
        | UtilityDecl::DivideStyle(_) => true,

        UtilityDecl::Inset { edge, value, .. } => {
            !matches!(edge, InsetEdge::Start | InsetEdge::End) && size_is_static(value)
        }
        UtilityDecl::Padding { edge, value } | UtilityDecl::Margin { edge, value } => {
            !(matches!(edge, SpacingEdge::Start | SpacingEdge::End)
                && matches!(value, SpacingValue::Calc(_)))
                && spacing_is_static(value)
        }
        UtilityDecl::Gap { value, .. }
        | UtilityDecl::ScrollPadding { value, .. }
        | UtilityDecl::FadingEdge(value) => spacing_is_static(value),
        UtilityDecl::Size { value, .. }
        | UtilityDecl::Translate { value, .. }
        | UtilityDecl::TranslateZ { value, .. } => size_is_static(value),
        UtilityDecl::BgConic(spec) => spec.stops.iter().all(|s| color_is_static(&s.color)),
        UtilityDecl::GradientStop { value, .. } => match value {
            GradientStopDecl::Color(c) => color_is_static(c),
            GradientStopDecl::Position(_) => true,
        },
        UtilityDecl::MaskEdgeStop { value, .. } => match value {
            MaskStopValue::Color(c) => color_is_static(c),
            MaskStopValue::Position(_) => true,
        },
        UtilityDecl::BgColor(c)
        | UtilityDecl::TextColor(c)
        | UtilityDecl::BorderColor(c)
        | UtilityDecl::SideBorderColor { color: c, .. }
        | UtilityDecl::StripeColor(c)
        | UtilityDecl::OutlineColor(c)
        | UtilityDecl::RingColor(c)
        | UtilityDecl::RingOffsetColor(c)
        | UtilityDecl::DivideColor(c) => color_is_static(c),
        UtilityDecl::BorderWidth(w)
        | UtilityDecl::SideBorderWidth { width: w, .. }
        | UtilityDecl::StripeWidth { width: w, .. }
        | UtilityDecl::OutlineWidth(w)
        | UtilityDecl::RingWidth(w)
        | UtilityDecl::DivideWidth { width: w, .. } => stroke_is_static(w),
        UtilityDecl::BorderRadius(r)
        | UtilityDecl::SideBorderRadius { value: r, .. }
        | UtilityDecl::CornerBorderRadius { value: r, .. } => radius_is_static(r),
        UtilityDecl::CornerRadiusConcentric(min) => min.as_ref().is_none_or(css_length_is_static),
        UtilityDecl::OutlineOffset(len) | UtilityDecl::RingOffsetWidth(len) => {
            css_length_is_static(len)
        }
        UtilityDecl::FontSize { size, line_height } => {
            font_size_is_static(size) && line_height.as_ref().is_none_or(line_height_is_static)
        }
        UtilityDecl::TextDecorationColor(c) => decoration_color_is_static(c),
        UtilityDecl::TextDecorationThickness(len) | UtilityDecl::TextUnderlineOffset(len) => {
            decoration_length_is_static(len)
        }
        UtilityDecl::FontFamily(_) => false,
        UtilityDecl::LineHeight(lh) => line_height_is_static(lh),
        UtilityDecl::LetterSpacing(tr) => tracking_is_static(tr),
        UtilityDecl::Shadow(sk) => matches!(sk, ShadowKind::None),
    }
}

pub(super) fn color_is_static(spec: &ColorSpec) -> bool {
    match &spec.color {
        ColorValue::Transparent
        | ColorValue::White
        | ColorValue::Black
        | ColorValue::Palette { .. } => true,
        ColorValue::Arbitrary(expr) => !color_expr_is_dynamic(expr),
        ColorValue::Semantic(_)
        | ColorValue::Current
        | ColorValue::Inherit
        | ColorValue::CustomVar(_) => false,
    }
}

fn spacing_is_static(v: &SpacingValue) -> bool {
    match v {
        SpacingValue::Scale(step) => *step == 0.0,
        SpacingValue::OnePx { .. } | SpacingValue::Auto | SpacingValue::Calc(_) => true,
        SpacingValue::Length(len) => css_length_is_static(len),
        SpacingValue::SafeArea | SpacingValue::Keyboard | SpacingValue::CustomVar { .. } => false,
    }
}

fn size_is_static(v: &SizeValue) -> bool {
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
        | SizeValue::Fraction(_, _)
        | SizeValue::Calc(_) => true,
        SizeValue::FitContent(len) | SizeValue::Length(len) => css_length_is_static(len),
        SizeValue::Safe | SizeValue::CustomVar(_) => false,
    }
}

fn stroke_is_static(w: &StrokeWidth) -> bool {
    match w {
        StrokeWidth::Px(_) | StrokeWidth::None => true,
        StrokeWidth::Hairline => false,
        StrokeWidth::Length(len) => css_length_is_static(len),
    }
}

pub(super) fn radius_is_static(r: &RadiusValue) -> bool {
    match r {
        RadiusValue::None | RadiusValue::Full => true,
        RadiusValue::Length(len) => css_length_is_static(len),
        RadiusValue::Xs
        | RadiusValue::Sm
        | RadiusValue::Md
        | RadiusValue::Lg
        | RadiusValue::Xl
        | RadiusValue::TwoXl
        | RadiusValue::ThreeXl => false,
    }
}

fn font_size_is_static(fs: &FontSizeValue) -> bool {
    match fs {
        FontSizeValue::Length(len) => css_length_is_static(len),
        _ => false,
    }
}

fn line_height_is_static(lh: &LineHeightValue) -> bool {
    match lh {
        LineHeightValue::None
        | LineHeightValue::Tight
        | LineHeightValue::Snug
        | LineHeightValue::Normal
        | LineHeightValue::Relaxed
        | LineHeightValue::Loose
        | LineHeightValue::Ratio(_) => true,
        LineHeightValue::Scale(step) => *step == 0.0,
        LineHeightValue::Length(len) => css_length_is_static(len),
    }
}

fn tracking_is_static(tr: &TrackingValue) -> bool {
    match tr {
        TrackingValue::Normal => true,
        TrackingValue::Length(len) => css_length_is_static(len),
        _ => false,
    }
}

fn css_length_is_static(len: &CssLength) -> bool {
    !matches!(len.unit, LengthUnit::Rem | LengthUnit::Em | LengthUnit::Ch)
}

/// Returns `true` when every non-static class in `classes` is a built-in `SemanticColor` utility
/// (`bg-*`, `text-*`, `border-*`, `outline-*`, `ring-*`) on the base layer or inside conditional
/// `StyleRules` patches (`WordOpKind::SemanticColor`), excluding `starting:` / `marker:` rules,
/// so `StyleSpec::Semantic` stays theme-invariant inside any `ScopedTheme`.
pub(crate) fn is_pure_semantic_classes(
    classes: &[ParsedClass],
    classified: &[ClassifiedVariants],
) -> bool {
    let mut saw_semantic = false;
    for (cls, cv) in classes.iter().zip(classified.iter()) {
        if cv.impossible {
            continue;
        }
        if cv.needs_theme_or_env() {
            return false;
        }
        if cv.is_marker {
            return false;
        }
        if utility_is_static(&cls.utility) {
            continue;
        }
        if cv.is_starting {
            return false;
        }
        let is_sem_color = match &cls.utility {
            UtilityDecl::BgColor(c)
            | UtilityDecl::TextColor(c)
            | UtilityDecl::BorderColor(c)
            | UtilityDecl::SideBorderColor { color: c, .. }
            | UtilityDecl::OutlineColor(c)
            | UtilityDecl::RingColor(c)
            | UtilityDecl::RingOffsetColor(c)
            | UtilityDecl::DivideColor(c) => matches!(c.color, ColorValue::Semantic(_)),
            UtilityDecl::StripeColor(c) => {
                matches!(c.color, ColorValue::Semantic(_)) && c.alpha.is_none()
            }
            _ => false,
        };
        if !is_sem_color {
            return false;
        }
        saw_semantic = true;
    }
    saw_semantic
}
