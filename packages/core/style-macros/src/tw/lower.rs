//! Lowers parsed [`UtilityDecl`] nodes onto a `TypedStyle` or `PendingStylePatch` builder chain.

use nativeview_style_syntax::{
    AspectValue, Axis2D, ContainerKind, Corner, CornerCurveKind, FlexDir, FlexShorthand,
    FontFamilyKind, InsetEdge, ShadowKind, SizeProperty, SpacingEdge, SpacingValue, TextOverflowValue,
    UtilityDecl,
    ZIndexValue,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::color_lower::{lower_color, semantic_color_tokens};
use super::transition_lower::{
    lower_animation_preset, lower_duration_or_delay_ms, lower_easing, lower_transition_preset,
    motion_variant_error,
};
use super::values::{
    align_items_tokens, align_self_tokens, cursor_tokens, display_tokens, flex_wrap_tokens,
    grid_line_tokens, justify_tokens, lower_css_length_px, lower_font_size, lower_grid_span,
    lower_grid_template, lower_line_height, lower_radius_px, lower_size_dim, lower_size_px,
    lower_spacing_px, lower_stroke_px, lower_tracking_px, overflow_tokens, overscroll_tokens,
    position_tokens, semantic_shadow_tokens, text_align_tokens, text_decoration_tokens,
    text_transform_tokens, touch_action_tokens, transform_origin_coords, user_select_tokens,
    visibility_tokens,
    white_space_tokens, word_break_tokens,
};

/// Target builder kind for [`lower_utility`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LowerTarget {
    /// Base `TypedStyle` builder chain.
    Style,
    /// State, media, or container `PendingStylePatch` builder chain.
    Patch,
}

/// Lowers one class: `marker:` classes style list markers (only text colors apply), every other
/// class lowers through [`lower_utility`].
pub(crate) fn lower_class(
    target: TokenStream,
    decl: &UtilityDecl,
    kind: LowerTarget,
    themed: bool,
    span: Span,
    marker: bool,
) -> syn::Result<TokenStream> {
    if !marker {
        return lower_utility(target, decl, kind, themed, span);
    }
    match decl {
        UtilityDecl::TextColor(c) => {
            let col = lower_color(c, themed, span)?;
            Ok(quote! { #target.marker_color(#col) })
        }
        _ => Err(syn::Error::new(
            span,
            "`marker:` only supports text colors (e.g. `marker:text-sky-500`)",
        )),
    }
}

/// Appends builder calls lowering `decl` onto `target` (`TypedStyle` or `PendingStylePatch`).
pub(crate) fn lower_utility(
    target: TokenStream,
    decl: &UtilityDecl,
    kind: LowerTarget,
    themed: bool,
    span: Span,
) -> syn::Result<TokenStream> {
    let is_patch = kind == LowerTarget::Patch;
    let ms = quote! { ::nativeview_style::__macro_support };
    let out = match decl {
        UtilityDecl::Group(_) => quote! { #target.group() },
        UtilityDecl::Container { kind, name } => {
            let t = match kind {
                ContainerKind::InlineSize => quote! { #target.container_inline_size() },
                ContainerKind::Size => quote! { #target.container_size() },
            };
            if is_patch {
                t
            } else {
                match name {
                    Some(n) => quote! { #t.container_name(#n) },
                    None => t,
                }
            }
        }
        UtilityDecl::Display(k) => {
            let d = display_tokens(*k);
            quote! { #target.display(#d) }
        }
        UtilityDecl::Position(k) => {
            let p = position_tokens(*k);
            quote! { #target.position(#p) }
        }
        UtilityDecl::Inset { edge, value, negative } => {
            let dim = lower_size_dim(value, *negative, themed);
            match edge {
                InsetEdge::All => quote! {
                    {
                        let __nv_dim = #dim;
                        #target.inset_top(__nv_dim).inset_right(__nv_dim).inset_bottom(__nv_dim).inset_left(__nv_dim)
                    }
                },
                InsetEdge::X => quote! {
                    {
                        let __nv_dim = #dim;
                        #target.inset_left(__nv_dim).inset_right(__nv_dim)
                    }
                },
                InsetEdge::Y => quote! {
                    {
                        let __nv_dim = #dim;
                        #target.inset_top(__nv_dim).inset_bottom(__nv_dim)
                    }
                },
                InsetEdge::Top => quote! { #target.inset_top(#dim) },
                InsetEdge::Right => quote! { #target.inset_right(#dim) },
                InsetEdge::Bottom => quote! { #target.inset_bottom(#dim) },
                InsetEdge::Left => quote! { #target.inset_left(#dim) },
                InsetEdge::Start => quote! {
                    {
                        let __s = #target;
                        if __nv_env.is_rtl { __s.inset_right(#dim) } else { __s.inset_left(#dim) }
                    }
                },
                InsetEdge::End => quote! {
                    {
                        let __s = #target;
                        if __nv_env.is_rtl { __s.inset_left(#dim) } else { __s.inset_right(#dim) }
                    }
                },
            }
        }
        UtilityDecl::ZIndex(z) => match z {
            ZIndexValue::Auto => quote! { #target.z_index_auto() },
            ZIndexValue::Int(v) => quote! { #target.z_index(#v) },
        },
        UtilityDecl::FlexDirection(d) => match d {
            FlexDir::Row => quote! { #target.flex_row() },
            FlexDir::Col => quote! { #target.flex_col() },
            FlexDir::RowReverse if is_patch => {
                quote! { #target.flex_direction(#ms::FlexDirection::RowReverse) }
            }
            FlexDir::ColReverse if is_patch => {
                quote! { #target.flex_direction(#ms::FlexDirection::ColumnReverse) }
            }
            FlexDir::RowReverse => quote! { #target.flex_row_reverse() },
            FlexDir::ColReverse => quote! { #target.flex_col_reverse() },
        },
        UtilityDecl::FlexWrap(w) => {
            let fw = flex_wrap_tokens(*w);
            quote! { #target.flex_wrap(#fw) }
        }
        UtilityDecl::FlexShorthand(s) => match s {
            FlexShorthand::One if is_patch => {
                quote! { #target.flex_grow(1.0).flex_shrink(1.0).flex_basis_pct(0.0) }
            }
            FlexShorthand::One => quote! { #target.flex_1() },
            FlexShorthand::Auto => {
                quote! { #target.flex_grow(1.0).flex_shrink(1.0).flex_basis(#ms::Dimension::Auto) }
            }
            FlexShorthand::Initial => {
                quote! { #target.flex_grow(0.0).flex_shrink(1.0).flex_basis(#ms::Dimension::Auto) }
            }
            FlexShorthand::None => {
                quote! { #target.flex_grow(0.0).flex_shrink(0.0).flex_basis(#ms::Dimension::Auto) }
            }
        },
        UtilityDecl::FlexGrow(v) => quote! { #target.flex_grow(#v) },
        UtilityDecl::FlexShrink(v) => quote! { #target.flex_shrink(#v) },
        UtilityDecl::AlignItems(a) => {
            let ai = align_items_tokens(*a);
            quote! { #target.align_items(#ai) }
        }
        UtilityDecl::AlignSelf(a) => {
            let al = align_self_tokens(*a);
            quote! { #target.align_self(#al) }
        }
        UtilityDecl::JustifyContent(j) => {
            let jc = justify_tokens(*j);
            quote! { #target.justify_content(#jc) }
        }
        UtilityDecl::Gap { axis, value } => {
            let px = lower_spacing_px(value, themed);
            match axis {
                Axis2D::Both => quote! { #target.gap(#px) },
                Axis2D::X => quote! { #target.column_gap(#px) },
                Axis2D::Y => quote! { #target.row_gap(#px) },
            }
        }
        UtilityDecl::GridCols(t) => {
            let tracks = lower_grid_template(t);
            quote! { #target.grid_cols(#tracks) }
        }
        UtilityDecl::GridRows(t) => {
            let tracks = lower_grid_template(t);
            quote! { #target.grid_rows(#tracks) }
        }
        UtilityDecl::ColSpan(s) => lower_grid_span(target, *s, true),
        UtilityDecl::RowSpan(s) => lower_grid_span(target, *s, false),
        UtilityDecl::ColStart(l) => {
            let gl = grid_line_tokens(*l);
            quote! { #target.grid_column_start(#gl) }
        }
        UtilityDecl::ColEnd(l) => {
            let gl = grid_line_tokens(*l);
            quote! { #target.grid_column_end(#gl) }
        }
        UtilityDecl::RowStart(l) => {
            let gl = grid_line_tokens(*l);
            quote! { #target.grid_row_start(#gl) }
        }
        UtilityDecl::RowEnd(l) => {
            let gl = grid_line_tokens(*l);
            quote! { #target.grid_row_end(#gl) }
        }
        UtilityDecl::Size { property, value } => {
            let dim = lower_size_dim(value, false, themed);
            match property {
                SizeProperty::Width => quote! { #target.width(#dim) },
                SizeProperty::Height => quote! { #target.height(#dim) },
                SizeProperty::Size => quote! {
                    {
                        let __nv_dim = #dim;
                        #target.width(__nv_dim).height(__nv_dim)
                    }
                },
                SizeProperty::MinWidth => quote! { #target.min_width(#dim) },
                SizeProperty::MaxWidth => quote! { #target.max_width(#dim) },
                SizeProperty::MinHeight => quote! { #target.min_height(#dim) },
                SizeProperty::MaxHeight => quote! { #target.max_height(#dim) },
                SizeProperty::FlexBasis => quote! { #target.flex_basis(#dim) },
            }
        }
        UtilityDecl::AspectRatio(ar) => match ar {
            AspectValue::Square => quote! { #target.aspect_ratio(1.0) },
            AspectValue::Video => quote! { #target.aspect_ratio(16.0 / 9.0) },
            AspectValue::Auto => target,
            AspectValue::Ratio(w, h) => {
                let r = if *h != 0.0 { w / h } else { 1.0 };
                quote! { #target.aspect_ratio(#r) }
            }
        },
        UtilityDecl::Padding { edge, value } => lower_padding(target, *edge, value, themed),
        UtilityDecl::Margin { edge, value } => lower_margin(target, *edge, value, themed),
        UtilityDecl::BgColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { bg }, quote! { bind_bg_semantic },
        )?,
        UtilityDecl::TextColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { color }, quote! { bind_color_semantic },
        )?,
        UtilityDecl::BorderColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { border_color }, quote! { bind_border_color_semantic },
        )?,
        UtilityDecl::OutlineColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { outline_color }, quote! { bind_outline_color_semantic },
        )?,
        UtilityDecl::RingColor(c) => {
            let col = lower_color(c, themed, span)?;
            if is_patch {
                quote! { #target.outline_color(#col) }
            } else if let nativeview_style_syntax::ColorValue::Semantic(sem) = c.color {
                let role = semantic_color_tokens(sem);
                let alpha = match c.alpha.map(|a| a.as_fraction()) {
                    Some(f) => quote! { ::core::option::Option::Some(#f) },
                    None => quote! { ::core::option::Option::None },
                };
                quote! { #target.ring_color(#col).bind_outline_color_semantic(#role, #alpha) }
            } else {
                quote! { #target.ring_color(#col) }
            }
        }
        UtilityDecl::RingOffsetColor(_) => target,
        UtilityDecl::BorderWidth(w) => {
            let px = lower_stroke_px(*w, themed);
            quote! { #target.border_width(#px) }
        }
        UtilityDecl::BorderRadius(r) => {
            let px = lower_radius_px(*r, themed);
            quote! { #target.radius(#px) }
        }
        UtilityDecl::CornerBorderRadius { corner, value } => {
            let c = corner_tokens(*corner);
            let px = lower_radius_px(*value, themed);
            quote! { #target.corner_radius(#c, #px) }
        }
        UtilityDecl::CornerCurve(c) => match c {
            CornerCurveKind::Squircle => quote! { #target.squircle() },
            CornerCurveKind::Round => {
                quote! { #target.corner_curve(#ms::CornerCurve::Circular) }
            }
            CornerCurveKind::Bevel => quote! { #target.corner_shape(#ms::CornerKind::Bevel) },
            CornerCurveKind::Scoop => quote! { #target.corner_shape(#ms::CornerKind::Scoop) },
            CornerCurveKind::Notch => quote! { #target.corner_shape(#ms::CornerKind::Notch) },
        },
        UtilityDecl::CornerShape { corner, kind } => {
            let c = corner_tokens(*corner);
            let k = corner_kind_tokens(*kind);
            quote! { #target.corner_kind(#c, #k) }
        }
        UtilityDecl::OutlineWidth(w) => {
            let px = lower_stroke_px(*w, themed);
            quote! { #target.outline_width(#px) }
        }
        UtilityDecl::OutlineOffset(len) => {
            let px = lower_css_length_px(*len, themed);
            quote! { #target.outline_offset(#px) }
        }
        UtilityDecl::RingWidth(w) => {
            let px = lower_stroke_px(*w, themed);
            if is_patch {
                quote! { #target.outline_width(#px) }
            } else {
                quote! { #target.ring_width(#px) }
            }
        }
        UtilityDecl::RingOffsetWidth(len) => {
            let px = lower_css_length_px(*len, themed);
            if is_patch {
                quote! { #target.outline_offset(#px) }
            } else {
                quote! { #target.ring_offset(#px) }
            }
        }
        UtilityDecl::FontSize { size, line_height } => {
            let next = lower_font_size(target, *size, themed);
            if let Some(lh) = line_height {
                lower_line_height(next, *lh, themed)
            } else {
                next
            }
        }
        UtilityDecl::FontWeight(w) => quote! { #target.font_weight(#w) },
        UtilityDecl::FontFamily(_) if is_patch => target,
        UtilityDecl::FontFamily(f) => match f {
            FontFamilyKind::Sans => {
                quote! { #target.font_family(::core::clone::Clone::clone(&__nv_theme.font_sans)) }
            }
            FontFamilyKind::Serif => {
                quote! { #target.font_family(::core::clone::Clone::clone(&__nv_theme.font_serif)) }
            }
            FontFamilyKind::Mono => {
                quote! { #target.font_family(::core::clone::Clone::clone(&__nv_theme.font_mono)) }
            }
        },
        UtilityDecl::Italic(b) => {
            let fs = if *b {
                quote! { #ms::FontStyle::Italic }
            } else {
                quote! { #ms::FontStyle::Normal }
            };
            quote! { #target.font_style(#fs) }
        }
        UtilityDecl::LineHeight(lh) => lower_line_height(target, *lh, themed),
        UtilityDecl::LetterSpacing(tr) => {
            let px = lower_tracking_px(*tr, themed);
            quote! { #target.letter_spacing(#px) }
        }
        UtilityDecl::TextAlign(ta) => {
            let t = text_align_tokens(*ta);
            quote! { #target.text_align(#t) }
        }
        UtilityDecl::TextDecoration(td) => {
            let d = text_decoration_tokens(*td);
            quote! { #target.text_decoration(#d) }
        }
        UtilityDecl::ListStyleType(kind) => {
            let ms = quote! { ::nativeview_style::__macro_support::ListStyleType };
            let ident = syn::Ident::new(&format!("{kind:?}"), span);
            quote! { #target.list_style_type(#ms::#ident) }
        }
        UtilityDecl::ListStylePosition(position) => {
            let ms = quote! { ::nativeview_style::__macro_support::ListStylePosition };
            let ident = syn::Ident::new(&format!("{position:?}"), span);
            quote! { #target.list_style_position(#ms::#ident) }
        }
        UtilityDecl::TextTransform(tt) => {
            let t = text_transform_tokens(*tt);
            quote! { #target.text_transform(#t) }
        }
        UtilityDecl::WhiteSpace(ws) => {
            let w = white_space_tokens(*ws);
            quote! { #target.white_space(#w) }
        }
        UtilityDecl::WordBreak(wb) => {
            let w = word_break_tokens(*wb);
            quote! { #target.overflow_wrap(#w) }
        }
        UtilityDecl::Truncate => quote! {
            #target
                .white_space(#ms::WhiteSpace::NoWrap)
                .overflow(#ms::Overflow::Hidden)
                .max_lines(1)
                .text_overflow(#ms::TextOverflow::Ellipsis)
        },
        UtilityDecl::LineClamp(lines) => quote! { #target.max_lines(#lines) },
        UtilityDecl::TextOverflow(TextOverflowValue::Ellipsis) => {
            quote! { #target.text_overflow(#ms::TextOverflow::Ellipsis) }
        }
        UtilityDecl::TextOverflow(TextOverflowValue::Clip) => {
            quote! { #target.text_overflow(#ms::TextOverflow::Clip) }
        }
        // Strings never travel in state / responsive patches.
        UtilityDecl::TextOverflow(TextOverflowValue::Token(_)) if is_patch => target,
        UtilityDecl::TextOverflow(TextOverflowValue::Token(token)) => {
            quote! { #target.text_overflow_token(#token) }
        }
        UtilityDecl::UserSelect(us) => {
            let u = user_select_tokens(*us);
            quote! { #target.user_select(#u) }
        }
        UtilityDecl::Opacity(o) => quote! { #target.opacity(#o) },
        UtilityDecl::Filter { backdrop, func } => lower_filter(target, *backdrop, func.as_ref()),
        UtilityDecl::Shadow(_) if is_patch => target,
        UtilityDecl::Shadow(sk) => match sk {
            ShadowKind::None => quote! { #target.box_shadows([]) },
            other => {
                let s = semantic_shadow_tokens(*other);
                quote! { #target.box_shadows_arc(#ms::Arc::clone(__nv_theme.shadow(#s))) }
            }
        },
        UtilityDecl::Overflow { axis, kind } => {
            let ov = overflow_tokens(*kind);
            match axis {
                Axis2D::Both => quote! { #target.overflow(#ov) },
                Axis2D::X => quote! { #target.overflow_x(#ov) },
                Axis2D::Y => quote! { #target.overflow_y(#ov) },
            }
        }
        UtilityDecl::Overscroll { axis, kind } => {
            let ob = overscroll_tokens(*kind);
            match axis {
                Axis2D::Both => quote! { #target.overscroll_behavior(#ob) },
                Axis2D::X => quote! { #target.overscroll_behavior_x(#ob) },
                Axis2D::Y => quote! { #target.overscroll_behavior_y(#ob) },
            }
        }
        UtilityDecl::Cursor(c) => {
            let ck = cursor_tokens(*c);
            quote! { #target.cursor(#ck) }
        }
        UtilityDecl::PointerEvents(enabled) => {
            let pe = if *enabled {
                quote! { #ms::PointerEvents::Auto }
            } else {
                quote! { #ms::PointerEvents::None }
            };
            quote! { #target.pointer_events(#pe) }
        }
        UtilityDecl::TouchAction(ta) => {
            let t = touch_action_tokens(*ta);
            quote! { #target.touch_action(#t) }
        }
        UtilityDecl::Scale { axis, factor } => match axis {
            Axis2D::Both => quote! { #target.scale(#factor) },
            Axis2D::X => quote! { #target.scale_x(#factor) },
            Axis2D::Y => quote! { #target.scale_y(#factor) },
        },
        UtilityDecl::Rotate(deg) => quote! { #target.rotate(#deg) },
        UtilityDecl::Translate { axis, value, negative } => {
            let px = lower_size_px(value, *negative, themed);
            match axis {
                Axis2D::X => quote! { #target.translate_x(#px) },
                Axis2D::Y => quote! { #target.translate_y(#px) },
                Axis2D::Both => quote! { #target.translate(#px, #px) },
            }
        }
        UtilityDecl::TransformOrigin(o) => {
            let (ox, oy) = transform_origin_coords(*o);
            quote! { #target.transform_origin(#ox, #oy) }
        }
        UtilityDecl::Isolate(b) => {
            let iso = if *b {
                quote! { #ms::Isolation::Isolate }
            } else {
                quote! { #ms::Isolation::Auto }
            };
            quote! { #target.isolation(#iso) }
        }
        UtilityDecl::Visibility(v) => {
            let vis = visibility_tokens(*v);
            quote! { #target.visibility(#vis) }
        }
        UtilityDecl::Transition(_)
        | UtilityDecl::DurationMs(_)
        | UtilityDecl::DelayMs(_)
        | UtilityDecl::Ease(_)
        | UtilityDecl::Animate(_)
            if is_patch =>
        {
            return Err(motion_variant_error(span));
        }
        UtilityDecl::Transition(preset) => lower_transition_preset(target, *preset),
        UtilityDecl::DurationMs(ms) => {
            let ms_u32 = lower_duration_or_delay_ms(*ms);
            quote! { #target.duration_ms(#ms_u32) }
        }
        UtilityDecl::DelayMs(ms) => {
            let ms_u32 = lower_duration_or_delay_ms(*ms);
            quote! { #target.delay_ms(#ms_u32) }
        }
        UtilityDecl::Ease(kind) => lower_easing(target, kind, span)?,
        UtilityDecl::Animate(preset) => lower_animation_preset(target, *preset),
    };
    Ok(out)
}

fn lower_padding(
    target: TokenStream,
    edge: SpacingEdge,
    value: &SpacingValue,
    themed: bool,
) -> TokenStream {
    if matches!(value, SpacingValue::SafeArea) {
        let sa = quote! { ::nativeview_style::SafeAreaEdge };
        let ms = quote! { ::nativeview_style::__macro_support };
        return match edge {
            SpacingEdge::All => quote! {
                #target.padding_insets(#ms::EdgeInsets {
                    top: __nv_env.safe_inset(#sa::Top),
                    right: __nv_env.safe_inset(#sa::Right),
                    bottom: __nv_env.safe_inset(#sa::Bottom),
                    left: __nv_env.safe_inset(#sa::Left),
                })
            },
            SpacingEdge::X => quote! {
                #target
                    .padding_left(__nv_env.safe_inset(#sa::Left))
                    .padding_right(__nv_env.safe_inset(#sa::Right))
            },
            SpacingEdge::Y => quote! {
                #target
                    .padding_top(__nv_env.safe_inset(#sa::Top))
                    .padding_bottom(__nv_env.safe_inset(#sa::Bottom))
            },
            SpacingEdge::Top => quote! { #target.padding_top(__nv_env.safe_inset(#sa::Top)) },
            SpacingEdge::Right => quote! { #target.padding_right(__nv_env.safe_inset(#sa::Right)) },
            SpacingEdge::Bottom => {
                quote! { #target.padding_bottom(__nv_env.safe_inset(#sa::Bottom)) }
            }
            SpacingEdge::Left => quote! { #target.padding_left(__nv_env.safe_inset(#sa::Left)) },
            SpacingEdge::Start => quote! {
                #target.padding_inline_start(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Right)
                } else {
                    __nv_env.safe_inset(#sa::Left)
                })
            },
            SpacingEdge::End => quote! {
                #target.padding_inline_end(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Left)
                } else {
                    __nv_env.safe_inset(#sa::Right)
                })
            },
        };
    }

    let px = lower_spacing_px(value, themed);
    match edge {
        SpacingEdge::All => quote! { #target.padding(#px) },
        SpacingEdge::X => quote! { #target.padding_x(#px) },
        SpacingEdge::Y => quote! { #target.padding_y(#px) },
        SpacingEdge::Top => quote! { #target.padding_top(#px) },
        SpacingEdge::Right => quote! { #target.padding_right(#px) },
        SpacingEdge::Bottom => quote! { #target.padding_bottom(#px) },
        SpacingEdge::Left => quote! { #target.padding_left(#px) },
        SpacingEdge::Start => quote! { #target.padding_inline_start(#px) },
        SpacingEdge::End => quote! { #target.padding_inline_end(#px) },
    }
}

fn lower_margin(
    target: TokenStream,
    edge: SpacingEdge,
    value: &SpacingValue,
    themed: bool,
) -> TokenStream {
    if matches!(value, SpacingValue::SafeArea) {
        let sa = quote! { ::nativeview_style::SafeAreaEdge };
        let ms = quote! { ::nativeview_style::__macro_support };
        return match edge {
            SpacingEdge::All => quote! {
                #target.margin_insets(#ms::EdgeInsets {
                    top: __nv_env.safe_inset(#sa::Top),
                    right: __nv_env.safe_inset(#sa::Right),
                    bottom: __nv_env.safe_inset(#sa::Bottom),
                    left: __nv_env.safe_inset(#sa::Left),
                })
            },
            SpacingEdge::X => quote! {
                #target
                    .margin_left(__nv_env.safe_inset(#sa::Left))
                    .margin_right(__nv_env.safe_inset(#sa::Right))
            },
            SpacingEdge::Y => quote! {
                #target
                    .margin_top(__nv_env.safe_inset(#sa::Top))
                    .margin_bottom(__nv_env.safe_inset(#sa::Bottom))
            },
            SpacingEdge::Top => quote! { #target.margin_top(__nv_env.safe_inset(#sa::Top)) },
            SpacingEdge::Right => quote! { #target.margin_right(__nv_env.safe_inset(#sa::Right)) },
            SpacingEdge::Bottom => {
                quote! { #target.margin_bottom(__nv_env.safe_inset(#sa::Bottom)) }
            }
            SpacingEdge::Left => quote! { #target.margin_left(__nv_env.safe_inset(#sa::Left)) },
            SpacingEdge::Start => quote! {
                #target.margin_inline_start(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Right)
                } else {
                    __nv_env.safe_inset(#sa::Left)
                })
            },
            SpacingEdge::End => quote! {
                #target.margin_inline_end(if __nv_env.is_rtl {
                    __nv_env.safe_inset(#sa::Left)
                } else {
                    __nv_env.safe_inset(#sa::Right)
                })
            },
        };
    }

    let px = lower_spacing_px(value, themed);
    match edge {
        SpacingEdge::All => quote! { #target.margin(#px) },
        SpacingEdge::X => quote! { #target.margin_x(#px) },
        SpacingEdge::Y => quote! { #target.margin_y(#px) },
        SpacingEdge::Top => quote! { #target.margin_top(#px) },
        SpacingEdge::Right => quote! { #target.margin_right(#px) },
        SpacingEdge::Bottom => quote! { #target.margin_bottom(#px) },
        SpacingEdge::Left => quote! { #target.margin_left(#px) },
        SpacingEdge::Start => quote! { #target.margin_inline_start(#px) },
        SpacingEdge::End => quote! { #target.margin_inline_end(#px) },
    }
}

fn lower_semantic_color_setter(
    target: TokenStream,
    c: &nativeview_style_syntax::ColorSpec,
    themed: bool,
    span: Span,
    is_patch: bool,
    setter: TokenStream,
    binder: TokenStream,
) -> Result<TokenStream, syn::Error> {
    let col = lower_color(c, themed, span)?;
    if !is_patch
        && let nativeview_style_syntax::ColorValue::Semantic(sem) = c.color
    {
        let role = semantic_color_tokens(sem);
        let alpha = match c.alpha.map(|a| a.as_fraction()) {
            Some(f) => quote! { ::core::option::Option::Some(#f) },
            None => quote! { ::core::option::Option::None },
        };
        Ok(quote! { #target.#setter(#col).#binder(#role, #alpha) })
    } else {
        Ok(quote! { #target.#setter(#col) })
    }
}

fn corner_tokens(corner: Corner) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::Corner };
    match corner {
        Corner::TopLeft => quote! { #ms::TopLeft },
        Corner::TopRight => quote! { #ms::TopRight },
        Corner::BottomRight => quote! { #ms::BottomRight },
        Corner::BottomLeft => quote! { #ms::BottomLeft },
    }
}

fn corner_kind_tokens(kind: CornerCurveKind) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support::CornerKind };
    match kind {
        CornerCurveKind::Round => quote! { #ms::Round },
        CornerCurveKind::Squircle => quote! { #ms::Squircle },
        CornerCurveKind::Bevel => quote! { #ms::Bevel },
        CornerCurveKind::Scoop => quote! { #ms::Scoop },
        CornerCurveKind::Notch => quote! { #ms::Notch },
    }
}

/// `filter-none` -> `.filter(FilterList::NONE)`; a function -> its builder (`.blur(8.0)`,
/// `.backdrop_saturate(1.5)`, …), which upserts into the list in slot order on both `TypedStyle`
/// and rule patches (where it edits the base list, like Tailwind's `--tw-*` composition).
fn lower_filter(
    target: TokenStream,
    backdrop: bool,
    func: Option<&nativeview_style_syntax::Filter>,
) -> TokenStream {
    use nativeview_style_syntax::Filter;
    let ms = quote! { ::nativeview_style::__macro_support };
    let Some(func) = func else {
        return if backdrop {
            quote! { #target.backdrop_filter(#ms::FilterList::NONE) }
        } else {
            quote! { #target.filter(#ms::FilterList::NONE) }
        };
    };
    let (name, v) = match *func {
        Filter::Blur(v) => ("blur", v),
        Filter::Brightness(v) => ("brightness", v),
        Filter::Contrast(v) => ("contrast", v),
        Filter::Grayscale(v) => ("grayscale", v),
        Filter::HueRotate(v) => ("hue_rotate", v),
        Filter::Invert(v) => ("invert", v),
        Filter::Opacity(v) => (if backdrop { "opacity" } else { "filter_opacity" }, v),
        Filter::Saturate(v) => ("saturate", v),
        Filter::Sepia(v) => ("sepia", v),
        Filter::DropShadow { x, y, blur, color, .. } => {
            let (r, g, b, a) = (color.r(), color.g(), color.b(), color.a());
            return quote! { #target.drop_shadow(#x, #y, #blur, #ms::ColorRgba::rgba(#r, #g, #b, #a)) };
        }
        Filter::Matrix(_) | Filter::Dilate { .. } | Filter::Erode { .. } | Filter::DirectionalBlur { .. } => {
            unreachable!("no utility for non-CSS functions")
        }
    };
    let method = if backdrop { format!("backdrop_{name}") } else { name.to_owned() };
    let method = proc_macro2::Ident::new(&method, proc_macro2::Span::call_site());
    quote! { #target.#method(#v) }
}
