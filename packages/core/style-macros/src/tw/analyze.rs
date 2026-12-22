//! Static-vs-themed/env analysis and variant stack classification for `tw!` lowering.

use nativeview_style_syntax::{
    AnchoredFallback, BreakpointVariant, ColorSchemeVariant, ColorSpec, ColorValue,
    ContainerSizeQuery, ContainerVariant, CssLength, EnvironmentVariant, FontSizeValue, GroupState,
    InsetEdge, InteractiveVariant, LengthUnit, LineHeightValue, ParsedClass, PlatformVariant,
    RadiusValue, SemanticStateVariant, ShadowKind, SizeValue, SpacingEdge, SpacingValue,
    StrokeWidth, TrackingValue, UtilityDecl, Variant,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::state_flag::StateFlag;
use super::transition_lower::is_motion_utility;
use crate::color_math::color_expr_is_dynamic;

/// Classified variant stack for a single [`ParsedClass`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ClassifiedVariants {
    /// Outer runtime theme/platform/env guards (evaluated via `if <cond> { ... }`).
    pub(crate) platforms: Vec<PlatformVariant>,
    pub(crate) color_schemes: Vec<ColorSchemeVariant>,
    pub(crate) rtl: Option<bool>,
    /// Viewport / preference `@media` bounds.
    pub(crate) media_min_px: Option<u16>,
    pub(crate) media_max_px: Option<u16>,
    pub(crate) media_reduced_motion: Option<bool>,
    pub(crate) media_pointer_coarse: Option<bool>,
    /// Motion/pointer preferences evaluated as runtime `__nv_env` guards instead of `@media`
    /// rules (see [`ClassifiedVariants::promote_env_preferences`]).
    pub(crate) env_reduced_motion: Option<bool>,
    pub(crate) env_pointer_coarse: Option<bool>,
    /// Ancestor `@container` bounds.
    pub(crate) container_name: Option<String>,
    pub(crate) container_min_px: Option<u16>,
    pub(crate) container_max_px: Option<u16>,
    pub(crate) container_anchored: Option<AnchoredFallback>,
    /// Interactive, semantic, and ancestor-group pseudo-state bits.
    pub(crate) states: Vec<StateFlag>,
    /// Entry-transition `@starting-style` prefix (`starting:*`).
    pub(crate) is_starting: bool,
    /// `marker:` (CSS `::marker`): the class styles list item markers.
    pub(crate) is_marker: bool,
    /// Set when contradictory mutually-exclusive variants appear on the same class
    /// (for example `rtl:ltr:` or `motion-reduce:motion-safe:`).
    pub(crate) impossible: bool,
}

impl ClassifiedVariants {
    /// Classifies and validates all variant prefixes attached to `cls`.
    pub(crate) fn from_class(cls: &ParsedClass, span: Span) -> syn::Result<Self> {
        let mut out = Self::default();
        for pv in &cls.variants {
            match &pv.kind {
                Variant::Interactive(iv) => out.push_state(match iv {
                    InteractiveVariant::Hover => StateFlag::Hover,
                    InteractiveVariant::Focus => StateFlag::Focus,
                    InteractiveVariant::FocusVisible => StateFlag::FocusVisible,
                    InteractiveVariant::FocusWithin => StateFlag::FocusWithin,
                    InteractiveVariant::Active => StateFlag::Active,
                    InteractiveVariant::Disabled => StateFlag::Disabled,
                    InteractiveVariant::DragOver => StateFlag::DragOver,
                }),
                Variant::SemanticState(sv) => out.push_state(match sv {
                    SemanticStateVariant::Open => StateFlag::Open,
                    SemanticStateVariant::Checked => StateFlag::Checked,
                    SemanticStateVariant::Indeterminate => StateFlag::Indeterminate,
                    SemanticStateVariant::Selected => StateFlag::Selected,
                    SemanticStateVariant::Invalid => StateFlag::Invalid,
                    SemanticStateVariant::ReadOnly => StateFlag::ReadOnly,
                }),
                Variant::Group(gv) => out.push_state(match gv.state {
                    GroupState::Hover => StateFlag::GroupHover,
                    GroupState::Focus => StateFlag::GroupFocus,
                    GroupState::FocusVisible => StateFlag::GroupFocusVisible,
                    GroupState::FocusWithin => StateFlag::GroupFocusWithin,
                    GroupState::Active => StateFlag::GroupActive,
                    GroupState::Open => StateFlag::GroupOpen,
                    GroupState::Disabled => StateFlag::GroupDisabled,
                }),
                Variant::ColorScheme(cs) => {
                    if !out.color_schemes.contains(cs) {
                        out.color_schemes.push(*cs);
                    }
                }
                Variant::Platform(p) => {
                    if !out.platforms.contains(p) {
                        out.platforms.push(*p);
                    }
                }
                Variant::Breakpoint(bp) => apply_breakpoint(&mut out, *bp),
                Variant::Container(cv) => match cv {
                    ContainerVariant::Size { query, name } => {
                        if let Some(n) = name {
                            if let Some(ref prev) = out.container_name
                                && prev != n
                            {
                                return Err(syn::Error::new(
                                    span,
                                    format!(
                                        "conflicting `@container` names `/{prev}` and `/{n}` on the same utility class"
                                    ),
                                ));
                            }
                            out.container_name = Some(n.clone());
                        }
                        apply_container_size(&mut out, *query);
                    }
                    ContainerVariant::Anchored(fb) => {
                        if let Some(prev) = out.container_anchored
                            && prev != *fb
                        {
                            out.impossible = true;
                        }
                        out.container_anchored = Some(*fb);
                    }
                },
                Variant::Environment(ev) => match ev {
                    EnvironmentVariant::Rtl => set_bool_or_impossible(&mut out.rtl, true, &mut out.impossible),
                    EnvironmentVariant::Ltr => set_bool_or_impossible(&mut out.rtl, false, &mut out.impossible),
                    EnvironmentVariant::MotionReduce => {
                        set_bool_or_impossible(&mut out.media_reduced_motion, true, &mut out.impossible)
                    }
                    EnvironmentVariant::MotionSafe => {
                        set_bool_or_impossible(&mut out.media_reduced_motion, false, &mut out.impossible)
                    }
                    EnvironmentVariant::PointerCoarse => {
                        set_bool_or_impossible(&mut out.media_pointer_coarse, true, &mut out.impossible)
                    }
                    EnvironmentVariant::PointerFine => {
                        set_bool_or_impossible(&mut out.media_pointer_coarse, false, &mut out.impossible)
                    }
                },
                Variant::Starting => out.is_starting = true,
                Variant::Marker => out.is_marker = true,
            }
        }

        // Reject combinations of mutually incompatible StyleCascade rule tiers instead of silently
        // dropping viewport `@media` or ancestor `@container` predicates.
        if !out.is_starting {
            if out.has_viewport_media() && out.has_state() {
                return Err(syn::Error::new(
                    span,
                    "combining viewport breakpoint variants (e.g. `md:`) with interaction/semantic state variants (e.g. `hover:`) on a single class is not supported by `StyleCascade`; separate them or guard conditionally",
                ));
            }
            if out.has_container() && out.has_state() {
                return Err(syn::Error::new(
                    span,
                    "combining `@container` variants (e.g. `@md/sidebar:`) with interaction/semantic state variants (e.g. `hover:`) on a single class is not supported by `StyleCascade`",
                ));
            }
            if out.has_viewport_media() && out.has_container() {
                return Err(syn::Error::new(
                    span,
                    "combining viewport breakpoint variants (e.g. `md:`) with `@container` variants on a single class is not supported by `StyleCascade`",
                ));
            }
        }

        out.promote_env_preferences(&cls.utility);
        Ok(out)
    }

    /// Moves `motion-*` / `pointer-*` predicates from `@media` rules to runtime `__nv_env` guards
    /// when no media rule can carry them: state and container rules have no media slot, and
    /// motion utilities (`transition-*`, `animate-*`, ...) are `StyleExtension`s that a
    /// `PendingStylePatch` cannot hold, so they need the base style unless a viewport breakpoint
    /// forces a media rule.
    fn promote_env_preferences(&mut self, utility: &UtilityDecl) {
        let motion_on_base = is_motion_utility(utility) && !self.has_viewport_media();
        if self.has_state() || self.has_container() || motion_on_base {
            self.env_reduced_motion = self.media_reduced_motion.take();
            self.env_pointer_coarse = self.media_pointer_coarse.take();
        }
    }

    fn push_state(&mut self, flag: StateFlag) {
        if !self.states.contains(&flag) {
            self.states.push(flag);
        }
    }

    /// Returns `true` if any variant requires evaluating `__nv_theme` or `__nv_env`.
    pub(crate) fn needs_theme_or_env(&self) -> bool {
        if self.impossible {
            return false;
        }
        !self.platforms.is_empty()
            || !self.color_schemes.is_empty()
            || self.rtl.is_some()
            || self.env_reduced_motion.is_some()
            || self.env_pointer_coarse.is_some()
    }

    pub(crate) fn has_state(&self) -> bool {
        !self.states.is_empty()
    }

    pub(crate) fn has_container(&self) -> bool {
        self.container_min_px.is_some()
            || self.container_max_px.is_some()
            || self.container_anchored.is_some()
    }

    pub(crate) fn has_viewport_media(&self) -> bool {
        self.media_min_px.is_some() || self.media_max_px.is_some()
    }

    pub(crate) fn has_media(&self) -> bool {
        self.has_viewport_media()
            || self.media_reduced_motion.is_some()
            || self.media_pointer_coarse.is_some()
    }

    /// Builds an optional `if <guard>` boolean expression against `__nv_theme` and `__nv_env`.
    pub(crate) fn guard_expr(&self) -> Option<TokenStream> {
        let mut conds: Vec<TokenStream> = Vec::new();
        for p in &self.platforms {
            let pk = quote! { ::nativeview_style::PlatformKind };
            let c = match p {
                PlatformVariant::Ios => quote! { ::core::matches!(__nv_env.platform, #pk::Ios) },
                PlatformVariant::Android => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Android) }
                }
                PlatformVariant::Macos => quote! { ::core::matches!(__nv_env.platform, #pk::Macos) },
                PlatformVariant::Windows => {
                    quote! { ::core::matches!(__nv_env.platform, #pk::Windows) }
                }
                PlatformVariant::Linux => quote! { ::core::matches!(__nv_env.platform, #pk::Linux) },
                PlatformVariant::Web => quote! { ::core::matches!(__nv_env.platform, #pk::Web) },
                PlatformVariant::Tv => quote! { ::core::matches!(__nv_env.platform, #pk::Tv) },
                PlatformVariant::Desktop => quote! { __nv_env.platform.is_desktop() },
                PlatformVariant::Mobile => quote! { __nv_env.platform.is_mobile() },
            };
            conds.push(c);
        }
        for cs in &self.color_schemes {
            let c = match cs {
                ColorSchemeVariant::Dark => quote! { __nv_theme.is_dark },
                ColorSchemeVariant::Light => quote! { !__nv_theme.is_dark },
                ColorSchemeVariant::HighContrast => quote! { __nv_theme.high_contrast },
            };
            conds.push(c);
        }
        if let Some(is_rtl) = self.rtl {
            conds.push(if is_rtl {
                quote! { __nv_env.is_rtl }
            } else {
                quote! { !__nv_env.is_rtl }
            });
        }
        if let Some(rm) = self.env_reduced_motion {
            conds.push(if rm {
                quote! { __nv_env.reduced_motion }
            } else {
                quote! { !__nv_env.reduced_motion }
            });
        }
        if let Some(cp) = self.env_pointer_coarse {
            conds.push(if cp {
                quote! { __nv_env.coarse_pointer }
            } else {
                quote! { !__nv_env.coarse_pointer }
            });
        }
        if conds.is_empty() {
            None
        } else {
            Some(quote! { #(#conds)&&* })
        }
    }

    /// Builds a `MediaQuery` token expression from viewport, motion, and pointer predicates.
    pub(crate) fn media_query_tokens(&self) -> TokenStream {
        let mq = quote! { ::nativeview_style::__macro_support::MediaQuery };
        let mp = quote! { ::nativeview_style::__macro_support::MediaPointer };
        let mut expr = quote! { #mq::EMPTY };
        if let Some(min) = self.media_min_px {
            expr = quote! { #expr.and_min_width(#min) };
        }
        if let Some(max) = self.media_max_px {
            expr = quote! { #expr.and_max_width(#max) };
        }
        if let Some(rm) = self.media_reduced_motion {
            expr = quote! { #expr.and_reduced_motion(#rm) };
        }
        if let Some(coarse) = self.media_pointer_coarse {
            let ptr = if coarse {
                quote! { #mp::Coarse }
            } else {
                quote! { #mp::Fine }
            };
            expr = quote! { #expr.and_pointer(#ptr) };
        }
        expr
    }

    /// Builds a `ContainerQuery` token expression from container width and anchored-fallback bounds.
    pub(crate) fn container_query_tokens(&self) -> TokenStream {
        let cq = quote! { ::nativeview_style::__macro_support::ContainerQuery };
        let afq = quote! { ::nativeview_style::__macro_support::AnchoredFallbackQuery };
        let mut expr = quote! { #cq::EMPTY };
        if let Some(min) = self.container_min_px {
            expr = quote! { #expr.and_min_width(#min) };
        }
        if let Some(max) = self.container_max_px {
            expr = quote! { #expr.and_max_width(#max) };
        }
        if let Some(fb) = self.container_anchored {
            let v = match fb {
                AnchoredFallback::FlipBlock => quote! { #afq::FlipBlock },
                AnchoredFallback::FlipInline => quote! { #afq::FlipInline },
                AnchoredFallback::FlipBoth => quote! { #afq::FlipBoth },
                AnchoredFallback::Any => quote! { #afq::Any },
                AnchoredFallback::None => quote! { #afq::None },
            };
            expr = quote! { #expr.and_anchored_fallback(#v) };
        }
        expr
    }

    /// Builds a combined `InteractionState` bitmask token expression.
    pub(crate) fn state_mask_tokens(&self) -> TokenStream {
        let parts: Vec<TokenStream> = self.states.iter().map(|s| s.tokens()).collect();
        quote! { #(#parts)|* }
    }
}

fn px_to_u16(px: f32) -> u16 {
    if !px.is_finite() || px <= 0.0 {
        0
    } else if px >= f32::from(u16::MAX) {
        u16::MAX
    } else {
        px.round() as u16
    }
}

fn apply_breakpoint(out: &mut ClassifiedVariants, bp: BreakpointVariant) {
    let px = px_to_u16(bp.width_px());
    if bp.is_max() {
        // Half-open `< width_px` maps to inclusive `max_width_px = width_px - 1`.
        let bound = px.saturating_sub(1);
        out.media_max_px = Some(out.media_max_px.map_or(bound, |prev| prev.min(bound)));
    } else {
        out.media_min_px = Some(out.media_min_px.map_or(px, |prev| prev.max(px)));
    }
}

fn apply_container_size(out: &mut ClassifiedVariants, q: ContainerSizeQuery) {
    let px = px_to_u16(q.width_px());
    if q.is_max() {
        let bound = px.saturating_sub(1);
        out.container_max_px = Some(out.container_max_px.map_or(bound, |prev| prev.min(bound)));
    } else {
        out.container_min_px = Some(out.container_min_px.map_or(px, |prev| prev.max(px)));
    }
}

fn set_bool_or_impossible(slot: &mut Option<bool>, val: bool, impossible: &mut bool) {
    if let Some(prev) = *slot
        && prev != val
    {
        *impossible = true;
    }
    *slot = Some(val);
}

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

fn utility_is_static(u: &UtilityDecl) -> bool {
    match u {
        UtilityDecl::Group(_)
        | UtilityDecl::Container { .. }
        | UtilityDecl::Display(_)
        | UtilityDecl::Position(_)
        | UtilityDecl::ZIndex(_)
        | UtilityDecl::FlexDirection(_)
        | UtilityDecl::FlexWrap(_)
        | UtilityDecl::FlexShorthand(_)
        | UtilityDecl::FlexGrow(_)
        | UtilityDecl::FlexShrink(_)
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
        | UtilityDecl::TextTransform(_)
        | UtilityDecl::ListStyleType(_)
        | UtilityDecl::ListStylePosition(_)
        | UtilityDecl::WhiteSpace(_)
        | UtilityDecl::WordBreak(_)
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
        | UtilityDecl::Perspective(_)
        | UtilityDecl::PerspectiveOrigin(_)
        | UtilityDecl::TransformStyle3d(_)
        | UtilityDecl::BackfaceHidden(_)
        | UtilityDecl::TransformOrigin(_)
        | UtilityDecl::Isolate(_)
        | UtilityDecl::Visibility(_)
        | UtilityDecl::Transition(_)
        | UtilityDecl::DurationMs(_)
        | UtilityDecl::DelayMs(_)
        | UtilityDecl::Ease(_)
        | UtilityDecl::Animate(_)
        | UtilityDecl::RingOffsetColor(_) => true,

        UtilityDecl::Inset { edge, value, .. } => {
            !matches!(edge, InsetEdge::Start | InsetEdge::End) && size_is_static(value)
        }
        UtilityDecl::Padding { edge, value } | UtilityDecl::Margin { edge, value } => {
            !(matches!(edge, SpacingEdge::Start | SpacingEdge::End)
                && matches!(value, SpacingValue::Calc(_)))
                && spacing_is_static(value)
        }
        UtilityDecl::Gap { value, .. } | UtilityDecl::ScrollPadding { value, .. } => {
            spacing_is_static(value)
        }
        UtilityDecl::Size { value, .. }
        | UtilityDecl::Translate { value, .. }
        | UtilityDecl::TranslateZ { value, .. } => {
            size_is_static(value)
        }
        UtilityDecl::BgColor(c)
        | UtilityDecl::TextColor(c)
        | UtilityDecl::BorderColor(c)
        | UtilityDecl::OutlineColor(c)
        | UtilityDecl::RingColor(c) => color_is_static(c),
        UtilityDecl::BorderWidth(w)
        | UtilityDecl::OutlineWidth(w)
        | UtilityDecl::RingWidth(w) => stroke_is_static(w),
        UtilityDecl::BorderRadius(r)
        | UtilityDecl::CornerBorderRadius { value: r, .. } => radius_is_static(r),
        UtilityDecl::OutlineOffset(len) | UtilityDecl::RingOffsetWidth(len) => {
            css_length_is_static(len)
        }
        UtilityDecl::FontSize { size, line_height } => {
            font_size_is_static(size) && line_height.as_ref().is_none_or(line_height_is_static)
        }
        UtilityDecl::FontFamily(_) => false,
        UtilityDecl::LineHeight(lh) => line_height_is_static(lh),
        UtilityDecl::LetterSpacing(tr) => tracking_is_static(tr),
        UtilityDecl::Shadow(sk) => matches!(sk, ShadowKind::None),
    }
}

fn color_is_static(spec: &ColorSpec) -> bool {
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

fn radius_is_static(r: &RadiusValue) -> bool {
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
/// (`bg-*`, `text-*`, `border-*`, `outline-*`, `ring-*`) on the base layer or inside state /
/// `@media` / `@container` patches (`WordOpKind::SemanticColor`), excluding `starting:` /
/// `marker:` rules, so `StyleSpec::Semantic` stays theme-invariant inside any `ScopedTheme`.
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
            | UtilityDecl::OutlineColor(c)
            | UtilityDecl::RingColor(c) => matches!(c.color, ColorValue::Semantic(_)),
            _ => false,
        };
        if !is_sem_color {
            return false;
        }
        saw_semantic = true;
    }
    saw_semantic
}
