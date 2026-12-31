//! Lowers per-side borders, `border-*`/`outline-*` stroke styles, decoupled focus rings,
//! per-corner/logical `rounded-*`, and parent-authored `divide-*` utilities.

use nativeview_style_syntax::{
    Axis2D, BorderCornerJoinKind, BorderSide, BorderStyleKind, ColorSpec, ColorValue, Corner,
    CornerCurveKind, ParsedClass, RadiusValue, RoundedSideTarget, StripeSide, StrokeWidth,
    UtilityDecl,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::color_lower::{lower_color, semantic_color_tokens};
use super::values::{lower_radius_px, lower_stroke_px};

pub(crate) fn border_style_tokens(style: BorderStyleKind) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::BorderStyle };
    match style {
        BorderStyleKind::Solid => quote! { #ms::Solid },
        BorderStyleKind::Dashed => quote! { #ms::Dashed },
        BorderStyleKind::Dotted => quote! { #ms::Dotted },
        BorderStyleKind::Double => quote! { #ms::Double },
        BorderStyleKind::None => quote! { #ms::None },
    }
}

pub(crate) fn corner_tokens(corner: Corner) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::Corner };
    match corner {
        Corner::TopLeft => quote! { #ms::TopLeft },
        Corner::TopRight => quote! { #ms::TopRight },
        Corner::BottomRight => quote! { #ms::BottomRight },
        Corner::BottomLeft => quote! { #ms::BottomLeft },
    }
}

pub(crate) fn corner_kind_tokens(kind: CornerCurveKind) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::CornerKind };
    match kind {
        CornerCurveKind::Round | CornerCurveKind::Square => quote! { #ms::Round },
        CornerCurveKind::Squircle => quote! { #ms::Squircle },
        CornerCurveKind::Bevel => quote! { #ms::Bevel },
        CornerCurveKind::Scoop => quote! { #ms::Scoop },
        CornerCurveKind::Notch => quote! { #ms::Notch },
    }
}

pub(crate) fn lower_border_corner_join(
    target: TokenStream,
    join: BorderCornerJoinKind,
) -> TokenStream {
    match join {
        BorderCornerJoinKind::FlatClip => quote! { #target.border_flat_clip() },
        BorderCornerJoinKind::FollowCurve => quote! { #target.border_follow_curve() },
    }
}

pub(crate) fn stripe_side_tokens(side: StripeSide) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::EdgeStripeSide };
    match side {
        StripeSide::Top => quote! { #ms::Top },
        StripeSide::Right => quote! { #ms::Right },
        StripeSide::Bottom => quote! { #ms::Bottom },
        StripeSide::Left => quote! { #ms::Left },
        StripeSide::Start => quote! { #ms::Start },
        StripeSide::End => quote! { #ms::End },
    }
}

pub(crate) fn lower_stripe_width(
    target: TokenStream,
    side: StripeSide,
    width: StrokeWidth,
    themed: bool,
) -> TokenStream {
    let s = stripe_side_tokens(side);
    let px = lower_stroke_px(width, themed);
    quote! { #target.stripe_side_width(#s, #px) }
}

pub(crate) fn lower_stripe_color(
    target: TokenStream,
    color: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let col = lower_color(color, themed, span)?;
    if let ColorValue::Semantic(sem) = color.color
        && color.alpha.is_none()
    {
        let role = semantic_color_tokens(sem);
        Ok(quote! { #target.bind_stripe_color_semantic(#col, #role) })
    } else {
        Ok(quote! { #target.stripe_color(#col) })
    }
}

/// Maps [`BorderSide`] to `(side_indices, logical_inline)`.
fn border_side_indices(side: BorderSide) -> (&'static [usize], bool) {
    match side {
        BorderSide::Top => (&[0], false),
        BorderSide::Right => (&[1], false),
        BorderSide::Bottom => (&[2], false),
        BorderSide::Left => (&[3], false),
        BorderSide::X => (&[3, 1], false),
        BorderSide::Y => (&[0, 2], false),
        BorderSide::Start => (&[3], true),
        BorderSide::End => (&[1], true),
    }
}

pub(crate) fn lower_side_border_width(
    mut target: TokenStream,
    side: BorderSide,
    width: StrokeWidth,
    themed: bool,
) -> TokenStream {
    let px = lower_stroke_px(width, themed);
    let (indices, logical) = border_side_indices(side);
    for &idx in indices {
        target = quote! { #target.border_side_width(#idx, #px, #logical) };
    }
    target
}

pub(crate) fn lower_side_border_color(
    mut target: TokenStream,
    side: BorderSide,
    color: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let (indices, logical) = border_side_indices(side);
    let col = lower_color(color, themed, span)?;
    if let ColorValue::Semantic(sem) = color.color {
        let role = semantic_color_tokens(sem);
        let alpha = match color.alpha.map(|a| a.as_fraction()) {
            Some(f) => quote! { ::core::option::Option::Some(#f) },
            None => quote! { ::core::option::Option::None },
        };
        for &idx in indices {
            target =
                quote! { #target.border_side_color_semantic(#idx, #col, #role, #alpha, #logical) };
        }
    } else {
        for &idx in indices {
            target = quote! { #target.border_side_color(#idx, #col, #logical) };
        }
    }
    Ok(target)
}

pub(crate) fn lower_side_border_style(
    mut target: TokenStream,
    side: BorderSide,
    style: BorderStyleKind,
) -> TokenStream {
    let st = border_style_tokens(style);
    let (indices, logical) = border_side_indices(side);
    for &idx in indices {
        target = quote! { #target.border_side_style(#idx, #st, #logical) };
    }
    target
}

pub(crate) fn lower_concentric_radius(
    target: TokenStream,
    min: Option<nativeview_style_syntax::CssLength>,
    themed: bool,
) -> TokenStream {
    match min {
        None => quote! { #target.rounded_concentric() },
        Some(len) => {
            let px = super::values::lower_css_length_px(len, themed);
            quote! { #target.rounded_concentric_min(#px) }
        }
    }
}

pub(crate) fn lower_side_border_radius(
    target: TokenStream,
    side: RoundedSideTarget,
    value: RadiusValue,
    themed: bool,
) -> TokenStream {
    let px = lower_radius_px(value, themed);
    match side {
        RoundedSideTarget::Top => quote! { #target.rounded_top(#px) },
        RoundedSideTarget::Right => quote! { #target.rounded_right(#px) },
        RoundedSideTarget::Bottom => quote! { #target.rounded_bottom(#px) },
        RoundedSideTarget::Left => quote! { #target.rounded_left(#px) },
        RoundedSideTarget::Start => quote! { #target.rounded_start(#px) },
        RoundedSideTarget::End => quote! { #target.rounded_end(#px) },
        RoundedSideTarget::StartStart => quote! { #target.rounded_ss(#px) },
        RoundedSideTarget::StartEnd => quote! { #target.rounded_se(#px) },
        RoundedSideTarget::EndEnd => quote! { #target.rounded_ee(#px) },
        RoundedSideTarget::EndStart => quote! { #target.rounded_es(#px) },
    }
}

pub(crate) fn lower_ring_color(
    target: TokenStream,
    color: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let col = lower_color(color, themed, span)?;
    if let ColorValue::Semantic(sem) = color.color {
        let role = semantic_color_tokens(sem);
        let alpha = match color.alpha.map(|a| a.as_fraction()) {
            Some(f) => quote! { ::core::option::Option::Some(#f) },
            None => quote! { ::core::option::Option::None },
        };
        Ok(quote! { #target.ring_color(#col).bind_ring_color_semantic(#role, #alpha) })
    } else {
        Ok(quote! { #target.ring_color(#col) })
    }
}

pub(crate) fn lower_ring_offset_color(
    target: TokenStream,
    color: &ColorSpec,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let col = lower_color(color, themed, span)?;
    if let ColorValue::Semantic(sem) = color.color {
        let role = semantic_color_tokens(sem);
        let alpha = match color.alpha.map(|a| a.as_fraction()) {
            Some(f) => quote! { ::core::option::Option::Some(#f) },
            None => quote! { ::core::option::Option::None },
        };
        Ok(quote! { #target.ring_offset_color(#col).bind_ring_offset_color_semantic(#role, #alpha) })
    } else {
        Ok(quote! { #target.ring_offset_color(#col) })
    }
}

/// Returns `true` when `u` is a `divide-*` utility handled at group level by [`lower_group_divide`].
#[inline]
pub(crate) fn is_divide_utility(u: &UtilityDecl) -> bool {
    matches!(
        u,
        UtilityDecl::DivideWidth { .. }
            | UtilityDecl::DivideReverse(_)
            | UtilityDecl::DivideColor(_)
            | UtilityDecl::DivideStyle(_)
    )
}

/// Lowers any `divide-*` utilities in `items` into a child-targeting rule using
/// `StructuralFlags::CHILDREN_NOT_FIRST` (`> :not([hidden]) ~ :not([hidden])`).
///
/// Returns `Ok(Some(patch_expr))` when at least one `divide-*` utility is present.
pub(crate) fn lower_group_divide(
    items: &[&ParsedClass],
    base_x_width: Option<StrokeWidth>,
    base_y_width: Option<StrokeWidth>,
    themed: bool,
    span: Span,
) -> syn::Result<Option<TokenStream>> {
    let mut x_width: Option<StrokeWidth> = None;
    let mut y_width: Option<StrokeWidth> = None;
    let mut x_reverse = false;
    let mut y_reverse = false;
    let mut color: Option<&ColorSpec> = None;
    let mut style: Option<BorderStyleKind> = None;
    let mut any = false;

    for cls in items {
        match &cls.utility {
            UtilityDecl::DivideWidth { axis: Axis2D::X, width } => {
                x_width = Some(*width);
                any = true;
            }
            UtilityDecl::DivideWidth { axis: Axis2D::Y, width } => {
                y_width = Some(*width);
                any = true;
            }
            UtilityDecl::DivideReverse(Axis2D::X) => {
                x_reverse = true;
                any = true;
            }
            UtilityDecl::DivideReverse(Axis2D::Y) => {
                y_reverse = true;
                any = true;
            }
            UtilityDecl::DivideColor(c) => {
                color = Some(c);
                any = true;
            }
            UtilityDecl::DivideStyle(s) => {
                style = Some(*s);
                any = true;
            }
            _ => {}
        }
    }

    if !any {
        return Ok(None);
    }

    let mut patch = quote! { __nv_divide_patch };
    let mut target_sides: Vec<(usize, bool)> = Vec::new();

    if let Some(w) = y_width {
        let px = lower_stroke_px(w, themed);
        if y_reverse {
            patch = quote! { #patch.border_side_width(0usize, 0.0f32, false).border_side_width(2usize, #px, false) };
            target_sides.push((2, false));
        } else {
            patch = quote! { #patch.border_side_width(0usize, #px, false) };
            target_sides.push((0, false));
        }
    } else if y_reverse {
        let px = lower_stroke_px(base_y_width.unwrap_or(StrokeWidth::Px(1.0)), themed);
        patch = quote! { #patch.border_side_width(0usize, 0.0f32, false).border_side_width(2usize, #px, false) };
        target_sides.push((2, false));
    }
    if let Some(w) = x_width {
        let px = lower_stroke_px(w, themed);
        if x_reverse {
            patch = quote! { #patch.border_side_width(3usize, 0.0f32, true).border_side_width(1usize, #px, true) };
            target_sides.push((1, true));
        } else {
            patch = quote! { #patch.border_side_width(3usize, #px, true) };
            target_sides.push((3, true));
        }
    } else if x_reverse {
        let px = lower_stroke_px(base_x_width.unwrap_or(StrokeWidth::Px(1.0)), themed);
        patch = quote! { #patch.border_side_width(3usize, 0.0f32, true).border_side_width(1usize, #px, true) };
        target_sides.push((1, true));
    }

    // If only `divide-<color>` or `divide-<style>` appeared in a conditional group (e.g.
    // `divide-y dark:divide-slate-700`), apply color/style to all 4 sides so whichever axis
    // was enabled by the base rule inherits it cleanly.
    if target_sides.is_empty() && (color.is_some() || style.is_some()) {
        for idx in 0..4usize {
            target_sides.push((idx, false));
        }
    }

    if let Some(c) = color {
        let col = lower_color(c, themed, span)?;
        if let ColorValue::Semantic(sem) = c.color {
            let role = semantic_color_tokens(sem);
            let alpha = match c.alpha.map(|a| a.as_fraction()) {
                Some(f) => quote! { ::core::option::Option::Some(#f) },
                None => quote! { ::core::option::Option::None },
            };
            for &(idx, logical) in &target_sides {
                patch = quote! { #patch.border_side_color_semantic(#idx, #col, #role, #alpha, #logical) };
            }
        } else {
            for &(idx, logical) in &target_sides {
                patch = quote! { #patch.border_side_color(#idx, #col, #logical) };
            }
        }
    }

    if let Some(s) = style {
        let st = border_style_tokens(s);
        for &(idx, logical) in &target_sides {
            patch = quote! { #patch.border_side_style(#idx, #st, #logical) };
        }
    }

    Ok(Some(patch))
}
