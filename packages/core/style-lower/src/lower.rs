//! Lowers parsed [`UtilityDecl`] nodes onto a `TypedStyle` or `PendingStylePatch` builder chain.

use nativeview_style_syntax::{
    AspectValue, Axis2D, ContainerKind, CornerCurveKind, FlexDir, FlexShorthand, FontFamilyKind,
    ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, ShadowKind, SpacingEdge,
    SpacingValue, TextOverflowValue, UtilityDecl, ZIndexValue,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::borders::{
    border_style_tokens, corner_kind_tokens, corner_tokens, lower_border_corner_join,
    lower_concentric_radius, lower_ring_color, lower_ring_offset_color, lower_side_border_color,
    lower_side_border_radius, lower_side_border_style, lower_side_border_width,
    lower_stripe_color, lower_stripe_width,
};
use super::color_lower::{lower_color, semantic_color_tokens};
use super::decoration::{decoration_length, lower_decoration_color};
use super::filter::lower_filter;
use super::grid::{
    lower_calc_expr, lower_grid_auto_flow, lower_grid_auto_track, lower_grid_template_call,
};
use super::size::{lower_inset, lower_size};
use super::spacing::{lower_margin, lower_padding};
use super::transition::{
    lower_animation_preset, lower_duration_or_delay_ms, lower_easing, lower_transition_preset,
};
use super::values::{
    align_items_tokens, align_self_tokens, cursor_tokens, display_tokens, flex_wrap_tokens,
    grid_line_tokens, justify_tokens, lower_css_length_px, lower_font_size, lower_grid_span,
    lower_line_height, lower_radius_px, lower_size_px, lower_spacing_px, lower_stroke_px,
    lower_tracking_px, overflow_tokens, overscroll_tokens, position_tokens, scrollbars_tokens,
    semantic_shadow_tokens,
    text_align_tokens, text_decoration_tokens, text_transform_tokens, touch_action_tokens,
    transform_origin_coords, user_select_tokens, visibility_tokens, white_space_tokens,
    word_break_tokens,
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
        UtilityDecl::Group(name) => {
            if is_patch {
                return Err(syn::Error::new(
                    span,
                    "`group` / `group/<name>` marker classes cannot be placed inside conditional variant rules",
                ));
            }
            match name {
                Some(n) => quote! { #target.group_named(#n) },
                None => quote! { #target.group() },
            }
        }
        UtilityDecl::Peer(name) => {
            if is_patch {
                return Err(syn::Error::new(
                    span,
                    "`peer` / `peer/<name>` marker classes cannot be placed inside conditional variant rules",
                ));
            }
            match name {
                Some(n) => quote! { #target.peer_named(#n) },
                None => quote! { #target.peer() },
            }
        }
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
            lower_inset(target, *edge, value, *negative, themed)
        }
        UtilityDecl::ZIndex(z) => match z {
            ZIndexValue::Auto => quote! { #target.z_index_auto() },
            ZIndexValue::Int(v) => quote! { #target.z_index(#v) },
        },
        UtilityDecl::Order(v) => quote! { #target.order(#v) },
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
            if let SpacingValue::Calc(ops) = value {
                let expr = lower_calc_expr(ops);
                match axis {
                    Axis2D::Both => quote! { #target.gap_calc(#expr) },
                    Axis2D::X => quote! { #target.column_gap_calc(#expr) },
                    Axis2D::Y => quote! { #target.row_gap_calc(#expr) },
                }
            } else {
                let px = lower_spacing_px(value, themed);
                match axis {
                    Axis2D::Both => quote! { #target.gap(#px) },
                    Axis2D::X => quote! { #target.column_gap(#px) },
                    Axis2D::Y => quote! { #target.row_gap(#px) },
                }
            }
        }
        UtilityDecl::GridCols(t) => lower_grid_template_call(target, t, true, span)?,
        UtilityDecl::GridRows(t) => lower_grid_template_call(target, t, false, span)?,
        UtilityDecl::GridAutoCols(t) => {
            let tracks = lower_grid_auto_track(t, span)?;
            quote! { #target.grid_auto_cols(#tracks) }
        }
        UtilityDecl::GridAutoRows(t) => {
            let tracks = lower_grid_auto_track(t, span)?;
            quote! { #target.grid_auto_rows(#tracks) }
        }
        UtilityDecl::GridAutoFlow(f) => {
            let flow = lower_grid_auto_flow(*f);
            quote! { #target.grid_auto_flow(#flow) }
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
        UtilityDecl::Size { property, value } => lower_size(target, *property, value, themed),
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
        // Handled per variant group by `gradient_lower::lower_group_conic` so `bg-conic*` and
        // companion `from-*` / `via-*` / `to-*` stops compose regardless of token order.
        UtilityDecl::BgConic(_) | UtilityDecl::GradientStop { .. } => target,
        UtilityDecl::TextColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { color }, quote! { bind_color_semantic },
        )?,
        UtilityDecl::BorderColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { border_color }, quote! { bind_border_color_semantic },
        )?,
        UtilityDecl::OutlineColor(c) => lower_semantic_color_setter(
            target, c, themed, span, is_patch, quote! { outline_color }, quote! { bind_outline_color_semantic },
        )?,
        UtilityDecl::RingColor(c) => lower_ring_color(target, c, themed, span)?,
        UtilityDecl::RingOffsetColor(c) => lower_ring_offset_color(target, c, themed, span)?,
        UtilityDecl::RingInset => quote! { #target.ring_inset(true) },
        UtilityDecl::BorderWidth(w) => {
            let px = lower_stroke_px(*w, themed);
            quote! { #target.border_width(#px) }
        }
        UtilityDecl::BorderStyle(st) => {
            let s = border_style_tokens(*st);
            quote! { #target.border_style(#s) }
        }
        UtilityDecl::BorderCornerJoin(j) => lower_border_corner_join(target, *j),
        UtilityDecl::StripeWidth { side, width } => lower_stripe_width(target, *side, *width, themed),
        UtilityDecl::StripeColor(color) => lower_stripe_color(target, color, themed, span)?,
        UtilityDecl::StripeNone => quote! { #target.stripe_none() },
        UtilityDecl::SideBorderWidth { side, width } => {
            lower_side_border_width(target, *side, *width, themed)
        }
        UtilityDecl::SideBorderColor { side, color } => {
            lower_side_border_color(target, *side, color, themed, span)?
        }
        UtilityDecl::SideBorderStyle { side, style } => {
            lower_side_border_style(target, *side, *style)
        }
        UtilityDecl::OutlineStyle(st) => {
            let s = border_style_tokens(*st);
            quote! { #target.outline_style(#s) }
        }
        // Handled per variant group by `borders_lower::lower_group_divide`.
        UtilityDecl::DivideWidth { .. }
        | UtilityDecl::DivideReverse(_)
        | UtilityDecl::DivideColor(_)
        | UtilityDecl::DivideStyle(_) => target,
        UtilityDecl::BorderRadius(r) => { let px = lower_radius_px(*r, themed); quote! { #target.radius(#px) } }
        UtilityDecl::CornerRadiusConcentric(min) => lower_concentric_radius(target, *min, themed),
        UtilityDecl::SideBorderRadius { target: side, value } => lower_side_border_radius(target, *side, *value, themed),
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
            CornerCurveKind::Square => quote! { #target.corner_square() },
        },
        UtilityDecl::CornerShape { corner, kind } => {
            let c = corner_tokens(*corner);
            let k = corner_kind_tokens(*kind);
            quote! { #target.corner_kind(#c, #k) }
        }
        UtilityDecl::OutlineWidth(w) => {
            if matches!(w, nativeview_style_syntax::StrokeWidth::None) {
                quote! { #target.outline_width(0.0f32).outline_style(#ms::BorderStyle::None) }
            } else {
                let px = lower_stroke_px(*w, themed);
                quote! { #target.outline_width(#px) }
            }
        }
        UtilityDecl::OutlineOffset(len) => {
            let px = lower_css_length_px(*len, themed);
            quote! { #target.outline_offset(#px) }
        }
        UtilityDecl::RingWidth(w) => {
            let px = lower_stroke_px(*w, themed);
            quote! { #target.ring_width(#px) }
        }
        UtilityDecl::RingOffsetWidth(len) => {
            let px = lower_css_length_px(*len, themed);
            quote! { #target.ring_offset(#px) }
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
        UtilityDecl::TextDecorationStyle(style) => {
            let ident = syn::Ident::new(&format!("{style:?}"), span);
            quote! { #target.text_decoration_style(#ms::TextDecorationStyle::#ident) }
        }
        UtilityDecl::TextDecorationColor(c) => lower_decoration_color(target, c, themed, span)?,
        UtilityDecl::TextDecorationThickness(len) => {
            let len = decoration_length(*len, themed);
            quote! { #target.text_decoration_thickness(#len) }
        }
        UtilityDecl::TextUnderlineOffset(len) => {
            let len = decoration_length(*len, themed);
            quote! { #target.text_underline_offset(#len) }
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
        UtilityDecl::TextWrap(tw) => {
            let ident = syn::Ident::new(&format!("{tw:?}"), span);
            quote! { #target.text_wrap(#ms::TextWrap::#ident) }
        }
        UtilityDecl::ClipPathSvg(d) => quote! { #target.clip_path_svg(#d) },
        UtilityDecl::ClipPathNone => quote! { #target.clip_path_none() },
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
        UtilityDecl::TextOverflow(TextOverflowValue::Token(token)) => {
            quote! { #target.text_overflow_token(#token) }
        }
        UtilityDecl::FontNumeric(kw) => {
            let ident = syn::Ident::new(&format!("{kw:?}"), span);
            quote! { #target.numeric(::nativeview_style::__macro_support::FontNumeric::#ident) }
        }
        UtilityDecl::FontFeatures(features) => {
            let fs = quote! { ::nativeview_style::__macro_support };
            let items = features.iter().map(|f| {
                let [a, b, c, d] = f.tag.bytes();
                let value = f.value;
                quote! { .font_feature(#fs::FontTag::new([#a, #b, #c, #d]).unwrap(), #value) }
            });
            quote! { #target #(#items)* }
        }
        UtilityDecl::VerticalAlign(va) => {
            let ident = syn::Ident::new(&format!("{va:?}"), span);
            quote! { #target.vertical_align(::nativeview_style::__macro_support::VerticalAlign::#ident) }
        }
        UtilityDecl::UserSelect(us) => {
            let u = user_select_tokens(*us);
            quote! { #target.user_select(#u) }
        }
        UtilityDecl::Opacity(o) => quote! { #target.opacity(#o) },
        UtilityDecl::Filter { backdrop, func } => lower_filter(target, *backdrop, func.as_ref()),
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
        UtilityDecl::Scrollbars(kind) => {
            let sb = scrollbars_tokens(*kind);
            quote! { #target.scrollbars(#sb) }
        }
        UtilityDecl::ScrollSnapAxis(axis) => match axis {
            ScrollSnapAxis::None => quote! { #target.scroll_snap_none() },
            ScrollSnapAxis::X => quote! { #target.scroll_snap_x() },
            ScrollSnapAxis::Y => quote! { #target.scroll_snap_y() },
            ScrollSnapAxis::Both => quote! { #target.scroll_snap_both() },
        },
        UtilityDecl::ScrollSnapStrictness(s) => match s {
            ScrollSnapStrictness::Proximity => quote! { #target.scroll_snap_proximity() },
            ScrollSnapStrictness::Mandatory => quote! { #target.scroll_snap_mandatory() },
        },
        UtilityDecl::ScrollSnapAlign(a) => match a {
            ScrollSnapAlign::None => quote! { #target.snap_align_none() },
            ScrollSnapAlign::Start => quote! { #target.snap_start() },
            ScrollSnapAlign::Center => quote! { #target.snap_center() },
            ScrollSnapAlign::End => quote! { #target.snap_end() },
        },
        UtilityDecl::ScrollSnapStop(s) => match s {
            ScrollSnapStop::Normal => quote! { #target.snap_normal() },
            ScrollSnapStop::Always => quote! { #target.snap_always() },
        },
        UtilityDecl::ScrollPadding { edge, value } => {
            let px = lower_spacing_px(value, themed);
            match edge {
                SpacingEdge::All => quote! { #target.scroll_padding(#px) },
                SpacingEdge::X => quote! { #target.scroll_padding_x(#px) },
                SpacingEdge::Y => quote! { #target.scroll_padding_y(#px) },
                SpacingEdge::Top => quote! { #target.scroll_padding_top(#px) },
                SpacingEdge::Right => quote! { #target.scroll_padding_right(#px) },
                SpacingEdge::Bottom => quote! { #target.scroll_padding_bottom(#px) },
                SpacingEdge::Left | SpacingEdge::Start => quote! { #target.scroll_padding_left(#px) },
                SpacingEdge::End => quote! { #target.scroll_padding_right(#px) },
            }
        }
        UtilityDecl::FadingEdge(value) => {
            let px = lower_spacing_px(value, themed);
            quote! { #target.fading_edge_length(#px) }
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
        UtilityDecl::HitOutset { axis, px } => match axis {
            Axis2D::Both => quote! { #target.hit_outset(#px) },
            Axis2D::X => quote! { #target.hit_outset_x(#px) },
            Axis2D::Y => quote! { #target.hit_outset_y(#px) },
        },
        UtilityDecl::Scale { axis, factor } => match axis {
            Axis2D::Both => quote! { #target.scale(#factor) },
            Axis2D::X => quote! { #target.scale_x(#factor) },
            Axis2D::Y => quote! { #target.scale_y(#factor) },
        },
        UtilityDecl::Rotate(deg) => quote! { #target.rotate(#deg) },
        UtilityDecl::RotateX(deg) => quote! { #target.rotate_x(#deg) },
        UtilityDecl::RotateY(deg) => quote! { #target.rotate_y(#deg) },
        UtilityDecl::SkewX(deg) => quote! { #target.skew_x(#deg) },
        UtilityDecl::SkewY(deg) => quote! { #target.skew_y(#deg) },
        UtilityDecl::Translate { axis, value, negative } => {
            let px = lower_size_px(value, *negative, themed);
            match axis {
                Axis2D::X => quote! { #target.translate_x(#px) },
                Axis2D::Y => quote! { #target.translate_y(#px) },
                Axis2D::Both => quote! { #target.translate(#px, #px) },
            }
        }
        UtilityDecl::TranslateZ { value, negative } => {
            let px = lower_size_px(value, *negative, themed);
            quote! { #target.translate_z(#px) }
        }
        UtilityDecl::Perspective(px) => quote! { #target.perspective(#px) },
        UtilityDecl::PerspectiveOrigin(o) => {
            let (ox, oy) = transform_origin_coords(*o);
            quote! { #target.perspective_origin(#ox, #oy) }
        }
        UtilityDecl::TransformStyle3d(preserve) => {
            if *preserve {
                quote! { #target.preserve_3d() }
            } else {
                quote! { #target.flat_3d() }
            }
        }
        UtilityDecl::BackfaceHidden(hidden) => {
            if *hidden {
                quote! { #target.backface_hidden() }
            } else {
                quote! { #target.backface_visible() }
            }
        }
        UtilityDecl::TransformOrigin(o) => {
            let (ox, oy) = transform_origin_coords(*o);
            quote! { #target.transform_origin(#ox, #oy) }
        }
        UtilityDecl::Isolate(b) => {
            let iso = if *b { quote! { #ms::Isolation::Isolate } } else { quote! { #ms::Isolation::Auto } };
            quote! { #target.isolation(#iso) }
        }
        UtilityDecl::MixBlendMode(mode) => {
            let m = super::mask::blend_mode_tokens(*mode);
            quote! { #target.mix_blend_mode(#m) }
        }
        UtilityDecl::MaskNone | UtilityDecl::MaskMode(_) | UtilityDecl::MaskLinearAngle(_)
        | UtilityDecl::MaskRadial { .. } | UtilityDecl::MaskRadialAt { .. }
        | UtilityDecl::MaskConicAngle(_) | UtilityDecl::MaskEdgeStop { .. }
        | UtilityDecl::MaskUrl(_) => target,
        UtilityDecl::Visibility(v) => { let vis = visibility_tokens(*v); quote! { #target.visibility(#vis) } }
        UtilityDecl::Transition(preset) => lower_transition_preset(target, *preset),
        UtilityDecl::DurationMs(ms) => { let ms_u32 = lower_duration_or_delay_ms(*ms); quote! { #target.duration_ms(#ms_u32) } }
        UtilityDecl::DelayMs(ms) => { let ms_u32 = lower_duration_or_delay_ms(*ms); quote! { #target.delay_ms(#ms_u32) } }
        UtilityDecl::Ease(kind) => lower_easing(target, kind, span)?,
        UtilityDecl::Animate(preset) => lower_animation_preset(target, *preset),
    };
    Ok(out)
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
    if let nativeview_style_syntax::ColorValue::Semantic(sem) = c.color {
        let role = semantic_color_tokens(sem);
        let alpha = match c.alpha.map(|a| a.as_fraction()) {
            Some(f) => quote! { ::core::option::Option::Some(#f) },
            None => quote! { ::core::option::Option::None },
        };
        if is_patch {
            return Ok(quote! { #target.#binder(#role, #alpha) });
        }
        let col = lower_color(c, themed, span)?;
        return Ok(quote! { #target.#setter(#col).#binder(#role, #alpha) });
    }
    let col = lower_color(c, themed, span)?;
    Ok(quote! { #target.#setter(#col) })
}
