//! Lowers compile-time packable [`UtilityDecl`] variants directly onto
//! `::nativeview_style::__macro_support::ConstStyleBuilder` `const fn` chains.

use nativeview_style_syntax::{
    AlignItemsKind, AspectValue, Axis2D, ContainerKind, CornerCurveKind, FlexDir, FlexShorthand,
    FontSizeValue, InsetEdge, JustifyContentKind, PositionKind, ScrollSnapAlign, ScrollSnapStop,
    ShadowKind, SizeProperty, SizeValue, SpacingEdge, StrokeWidth, TextOverflowValue,
    TrackingValue, UtilityDecl, ZIndexValue,
};
use proc_macro2::{Span, TokenStream};
use quote::quote;

use super::super::borders::{border_style_tokens, lower_border_corner_join};
use super::super::decoration::{decoration_length, is_current};
use super::super::grid::lower_grid_auto_flow;
use super::super::values::{
    align_self_tokens, cursor_tokens, display_tokens, flex_wrap_tokens, grid_line_tokens,
    overflow_tokens, text_align_tokens, text_decoration_tokens, text_transform_tokens,
    touch_action_tokens, transform_origin_coords, user_select_tokens, visibility_tokens,
    white_space_tokens, word_break_tokens,
};
use super::values::{
    const_css_length_px, const_line_height_length, const_radius_px, const_size_length,
    const_size_px, const_spacing_px, const_stroke_px, lower_const_color, lower_const_grid_span,
};

pub(super) fn lower_const_utility(
    target: TokenStream,
    decl: &UtilityDecl,
    span: Span,
) -> syn::Result<TokenStream> {
    let ms = quote! { ::nativeview_style::__macro_support };
    let out = match decl {
        UtilityDecl::Group(None) => quote! { #target.is_group(true) },
        UtilityDecl::Peer(None) => quote! { #target.is_peer(true) },
        UtilityDecl::Container { kind, name: None } => {
            let ct = match kind {
                ContainerKind::InlineSize => quote! { #ms::ContainerType::InlineSize },
                ContainerKind::Size => quote! { #ms::ContainerType::Size },
            };
            quote! { #target.container_type(#ct) }
        }
        UtilityDecl::Display(k) => {
            let d = display_tokens(*k);
            quote! { #target.display(#d) }
        }
        UtilityDecl::Position(k) => {
            let p = match k {
                PositionKind::Relative => quote! { #ms::Position::Relative },
                PositionKind::Absolute => quote! { #ms::Position::Absolute },
                PositionKind::Fixed => quote! { #ms::Position::Fixed },
                PositionKind::Sticky => quote! { #ms::Position::Sticky },
                PositionKind::Static => quote! { #ms::Position::Static },
            };
            quote! { #target.position(#p) }
        }
        UtilityDecl::Inset { edge, value, negative } => {
            let is_vert = matches!(edge, InsetEdge::Top | InsetEdge::Bottom | InsetEdge::Y);
            let len = const_size_length(value, is_vert, *negative);
            match edge {
                InsetEdge::All => quote! {
                    #target.inset_top(#len).inset_right(#len).inset_bottom(#len).inset_left(#len)
                },
                InsetEdge::X => quote! { #target.inset_left(#len).inset_right(#len) },
                InsetEdge::Y => quote! { #target.inset_top(#len).inset_bottom(#len) },
                InsetEdge::Top => quote! { #target.inset_top(#len) },
                InsetEdge::Right => quote! { #target.inset_right(#len) },
                InsetEdge::Bottom => quote! { #target.inset_bottom(#len) },
                InsetEdge::Left => quote! { #target.inset_left(#len) },
                InsetEdge::Start | InsetEdge::End => target,
            }
        }
        UtilityDecl::ZIndex(z) => match z {
            ZIndexValue::Auto => quote! { #target.z_index(::core::option::Option::None) },
            ZIndexValue::Int(v) => quote! { #target.z_index(::core::option::Option::Some(#v)) },
        },
        UtilityDecl::Order(v) => quote! { #target.order(#v) },
        UtilityDecl::FlexDirection(d) => {
            let fd = match d {
                FlexDir::Row => quote! { #ms::FlexDirection::Row },
                FlexDir::Col => quote! { #ms::FlexDirection::Column },
                FlexDir::RowReverse => quote! { #ms::FlexDirection::RowReverse },
                FlexDir::ColReverse => quote! { #ms::FlexDirection::ColumnReverse },
            };
            quote! { #target.flex_direction(#fd) }
        }
        UtilityDecl::FlexWrap(w) => {
            let fw = flex_wrap_tokens(*w);
            quote! { #target.flex_wrap(#fw) }
        }
        UtilityDecl::FlexShorthand(s) => match s {
            FlexShorthand::One => {
                quote! { #target.flex_grow(1.0f32).flex_shrink(1.0f32).flex_basis(#ms::Length::percent(0.0f32)) }
            }
            FlexShorthand::Auto => {
                quote! { #target.flex_grow(1.0f32).flex_shrink(1.0f32).flex_basis(#ms::Length::AUTO) }
            }
            FlexShorthand::Initial => {
                quote! { #target.flex_grow(0.0f32).flex_shrink(1.0f32).flex_basis(#ms::Length::AUTO) }
            }
            FlexShorthand::None => {
                quote! { #target.flex_grow(0.0f32).flex_shrink(0.0f32).flex_basis(#ms::Length::AUTO) }
            }
        },
        UtilityDecl::FlexGrow(v) => quote! { #target.flex_grow(#v) },
        UtilityDecl::FlexShrink(v) => quote! { #target.flex_shrink(#v) },
        UtilityDecl::AlignItems(a) => {
            let ai = match a {
                AlignItemsKind::Start => quote! { #ms::AlignItems::FlexStart },
                AlignItemsKind::End => quote! { #ms::AlignItems::FlexEnd },
                AlignItemsKind::Center => quote! { #ms::AlignItems::Center },
                AlignItemsKind::Baseline => quote! { #ms::AlignItems::Baseline },
                AlignItemsKind::Stretch => quote! { #ms::AlignItems::Stretch },
            };
            quote! { #target.align_items(#ai) }
        }
        UtilityDecl::AlignSelf(a) => {
            let al = align_self_tokens(*a);
            quote! { #target.align_self(#al) }
        }
        UtilityDecl::JustifyContent(j) => {
            let jc = match j {
                JustifyContentKind::Start
                | JustifyContentKind::Normal
                | JustifyContentKind::Stretch => quote! { #ms::JustifyContent::FlexStart },
                JustifyContentKind::End => quote! { #ms::JustifyContent::FlexEnd },
                JustifyContentKind::Center => quote! { #ms::JustifyContent::Center },
                JustifyContentKind::Between => quote! { #ms::JustifyContent::SpaceBetween },
                JustifyContentKind::Around => quote! { #ms::JustifyContent::SpaceAround },
                JustifyContentKind::Evenly => quote! { #ms::JustifyContent::SpaceEvenly },
            };
            quote! { #target.justify_content(#jc) }
        }
        UtilityDecl::Gap { axis, value } => {
            let px = const_spacing_px(value);
            match axis {
                Axis2D::Both => quote! { #target.gap(#px) },
                Axis2D::X => quote! { #target.column_gap(#px) },
                Axis2D::Y => quote! { #target.row_gap(#px) },
            }
        }
        UtilityDecl::GridAutoFlow(f) => {
            let flow = lower_grid_auto_flow(*f);
            quote! { #target.grid_auto_flow(#flow) }
        }
        UtilityDecl::ColSpan(s) => lower_const_grid_span(target, *s, true),
        UtilityDecl::RowSpan(s) => lower_const_grid_span(target, *s, false),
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
            if matches!(property, SizeProperty::Size) && matches!(value, SizeValue::Screen) {
                quote! { #target.width(#ms::Length::vw(100.0f32)).height(#ms::Length::vh(100.0f32)) }
            } else {
                let is_vert = matches!(
                    property,
                    SizeProperty::Height | SizeProperty::MinHeight | SizeProperty::MaxHeight
                );
                let len = const_size_length(value, is_vert, false);
                super::super::size::apply_size_property(target, *property, len, false)
            }
        }
        UtilityDecl::AspectRatio(ar) => match ar {
            AspectValue::Square => quote! { #target.aspect_ratio(1.0f32) },
            AspectValue::Video => {
                let v = 16.0f32 / 9.0f32;
                quote! { #target.aspect_ratio(#v) }
            }
            AspectValue::Auto => target,
            AspectValue::Ratio(w, h) => {
                let r = if *h != 0.0 { w / h } else { 1.0 };
                quote! { #target.aspect_ratio(#r) }
            }
        },
        UtilityDecl::Padding { edge, value } => {
            let px = const_spacing_px(value);
            super::super::spacing::apply_padding_edge(target, *edge, quote! { #px }, true)
        }
        UtilityDecl::Margin { edge, value } => {
            let px = const_spacing_px(value);
            match edge {
                SpacingEdge::All => quote! {
                    #target.margin_top(#px).margin_right(#px).margin_bottom(#px).margin_left(#px)
                },
                SpacingEdge::X => quote! { #target.margin_left(#px).margin_right(#px) },
                SpacingEdge::Y => quote! { #target.margin_top(#px).margin_bottom(#px) },
                SpacingEdge::Top => quote! { #target.margin_top(#px) },
                SpacingEdge::Right => quote! { #target.margin_right(#px) },
                SpacingEdge::Bottom => quote! { #target.margin_bottom(#px) },
                SpacingEdge::Left => quote! { #target.margin_left(#px) },
                SpacingEdge::Start => quote! { #target.margin_inline_start(#px) },
                SpacingEdge::End => quote! { #target.margin_inline_end(#px) },
            }
        }
        UtilityDecl::BgColor(c) => {
            lower_const_color(target, c, span, quote! { bg }, quote! { bg_semantic })?
        }
        UtilityDecl::TextColor(c) => {
            lower_const_color(target, c, span, quote! { color }, quote! { color_semantic })?
        }
        UtilityDecl::BorderColor(c) => lower_const_color(
            target,
            c,
            span,
            quote! { border_color },
            quote! { border_color_semantic },
        )?,
        UtilityDecl::OutlineColor(c) => lower_const_color(
            target,
            c,
            span,
            quote! { outline_color },
            quote! { outline_color_semantic },
        )?,
        UtilityDecl::BorderWidth(w) => {
            let px = const_stroke_px(*w);
            quote! { #target.border_width(#px) }
        }
        UtilityDecl::BorderStyle(st) => {
            let s = border_style_tokens(*st);
            quote! { #target.border_style(#s) }
        }
        UtilityDecl::BorderCornerJoin(j) => lower_border_corner_join(target, *j),
        UtilityDecl::OutlineStyle(st) => {
            let s = border_style_tokens(*st);
            quote! { #target.outline_style(#s) }
        }
        UtilityDecl::OutlineWidth(w) => {
            if matches!(w, StrokeWidth::None) {
                quote! { #target.outline_width(0.0f32).outline_style(#ms::BorderStyle::None) }
            } else {
                let px = const_stroke_px(*w);
                quote! { #target.outline_width(#px) }
            }
        }
        UtilityDecl::OutlineOffset(len) => {
            let px = const_css_length_px(*len);
            quote! { #target.outline_offset(#px) }
        }
        UtilityDecl::BorderRadius(r) => {
            let px = const_radius_px(*r);
            quote! { #target.border_radius(#px) }
        }
        UtilityDecl::CornerRadiusConcentric(None) => quote! { #target.rounded_concentric() },
        UtilityDecl::CornerRadiusConcentric(Some(len)) => {
            let px = const_css_length_px(*len);
            quote! { #target.rounded_concentric_min(#px) }
        }
        UtilityDecl::CornerCurve(c) => match c {
            CornerCurveKind::Squircle => {
                quote! { #target.corner_curve(#ms::CornerCurve::Continuous) }
            }
            CornerCurveKind::Round => {
                quote! { #target.corner_curve(#ms::CornerCurve::Circular) }
            }
            CornerCurveKind::Bevel => quote! { #target.corner_shape(#ms::CornerShapeKind::Bevel) },
            CornerCurveKind::Scoop => quote! { #target.corner_shape(#ms::CornerShapeKind::Scoop) },
            CornerCurveKind::Notch => quote! { #target.corner_shape(#ms::CornerShapeKind::Notch) },
            CornerCurveKind::Square => {
                quote! { #target.corner_shape(#ms::CornerShapeKind::Square) }
            }
        },
        UtilityDecl::FontSize { size, line_height } => {
            let px = match size {
                FontSizeValue::Length(len) => const_css_length_px(*len),
                _ => 16.0f32,
            };
            let next = quote! { #target.font_size(#px) };
            if let Some(lh) = line_height {
                let l = const_line_height_length(*lh);
                quote! { #next.line_height(#l) }
            } else {
                next
            }
        }
        UtilityDecl::FontWeight(w) => quote! { #target.font_weight(#w) },
        UtilityDecl::Italic(b) => {
            let fs = if *b {
                quote! { #ms::FontStyle::Italic }
            } else {
                quote! { #ms::FontStyle::Normal }
            };
            quote! { #target.font_style(#fs) }
        }
        UtilityDecl::LineHeight(lh) => {
            let l = const_line_height_length(*lh);
            quote! { #target.line_height(#l) }
        }
        UtilityDecl::LetterSpacing(tr) => {
            let px = match tr {
                TrackingValue::Normal => 0.0f32,
                TrackingValue::Length(len) => const_css_length_px(*len),
                _ => 0.0f32,
            };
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
        UtilityDecl::TextDecorationColor(c) if is_current(c) => quote! { #target.decoration_current() },
        UtilityDecl::TextDecorationColor(c) => {
            let set = quote! { text_decoration_color };
            lower_const_color(target, c, span, set.clone(), set)?
        }
        UtilityDecl::TextDecorationThickness(len) => {
            let len = decoration_length(*len, false);
            quote! { #target.text_decoration_thickness(#len) }
        }
        UtilityDecl::TextUnderlineOffset(len) => {
            let len = decoration_length(*len, false);
            quote! { #target.text_underline_offset(#len) }
        }
        UtilityDecl::TextTransform(tt) => {
            let t = text_transform_tokens(*tt);
            quote! { #target.text_transform(#t) }
        }
        UtilityDecl::ListStyleType(kind) => {
            let ident = syn::Ident::new(&format!("{kind:?}"), span);
            quote! { #target.list_style_type(#ms::ListStyleType::#ident) }
        }
        UtilityDecl::ListStylePosition(position) => {
            let ident = syn::Ident::new(&format!("{position:?}"), span);
            quote! { #target.list_style_position(#ms::ListStylePosition::#ident) }
        }
        UtilityDecl::WhiteSpace(ws) => {
            let w = white_space_tokens(*ws);
            quote! { #target.white_space(#w) }
        }
        UtilityDecl::TextWrap(tw) => {
            let ident = syn::Ident::new(&format!("{tw:?}"), span);
            quote! { #target.text_wrap(#ms::TextWrap::#ident) }
        }
        UtilityDecl::WordBreak(wb) => {
            let w = word_break_tokens(*wb);
            quote! { #target.overflow_wrap(#w) }
        }
        UtilityDecl::Truncate => quote! {
            #target
                .white_space(#ms::WhiteSpace::NoWrap)
                .overflow_x(#ms::Overflow::Hidden)
                .overflow_y(#ms::Overflow::Hidden)
                .max_lines(1u16)
                .text_overflow(#ms::TextOverflow::Ellipsis)
        },
        UtilityDecl::LineClamp(lines) => quote! { #target.max_lines(#lines) },
        UtilityDecl::TextOverflow(TextOverflowValue::Ellipsis) => {
            quote! { #target.text_overflow(#ms::TextOverflow::Ellipsis) }
        }
        UtilityDecl::TextOverflow(TextOverflowValue::Clip) => {
            quote! { #target.text_overflow(#ms::TextOverflow::Clip) }
        }
        UtilityDecl::VerticalAlign(va) => {
            let ident = syn::Ident::new(&format!("{va:?}"), span);
            quote! { #target.vertical_align(#ms::VerticalAlign::#ident) }
        }
        UtilityDecl::UserSelect(us) => {
            let u = user_select_tokens(*us);
            quote! { #target.user_select(#u) }
        }
        UtilityDecl::Opacity(o) => quote! { #target.opacity(#o) },
        UtilityDecl::Shadow(ShadowKind::None) => quote! { #target.clear_box_shadows() },
        UtilityDecl::Overflow { axis, kind } => {
            let ov = overflow_tokens(*kind);
            match axis {
                Axis2D::Both => quote! { #target.overflow_x(#ov).overflow_y(#ov) },
                Axis2D::X => quote! { #target.overflow_x(#ov) },
                Axis2D::Y => quote! { #target.overflow_y(#ov) },
            }
        }
        UtilityDecl::ScrollSnapAlign(a) => {
            let sa = match a {
                ScrollSnapAlign::None => quote! { #ms::ScrollSnapAlign::None },
                ScrollSnapAlign::Start => quote! { #ms::ScrollSnapAlign::Start },
                ScrollSnapAlign::Center => quote! { #ms::ScrollSnapAlign::Center },
                ScrollSnapAlign::End => quote! { #ms::ScrollSnapAlign::End },
            };
            quote! { #target.scroll_snap_align(#sa) }
        }
        UtilityDecl::ScrollSnapStop(s) => {
            let ss = match s {
                ScrollSnapStop::Normal => quote! { #ms::ScrollSnapStop::Normal },
                ScrollSnapStop::Always => quote! { #ms::ScrollSnapStop::Always },
            };
            quote! { #target.scroll_snap_stop(#ss) }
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
            Axis2D::Both => quote! { #target.hit_outset(#px, #px, #px, #px) },
            Axis2D::X => quote! { #target.hit_outset_x(#px) },
            Axis2D::Y => quote! { #target.hit_outset_y(#px) },
        },
        UtilityDecl::Scale { axis, factor } => match axis {
            Axis2D::Both => quote! { #target.scale_x(#factor).scale_y(#factor) },
            Axis2D::X => quote! { #target.scale_x(#factor) },
            Axis2D::Y => quote! { #target.scale_y(#factor) },
        },
        UtilityDecl::Rotate(deg) => quote! { #target.rotate_deg(#deg) },
        UtilityDecl::RotateX(deg) => quote! { #target.rotate_x(#deg) },
        UtilityDecl::RotateY(deg) => quote! { #target.rotate_y(#deg) },
        UtilityDecl::SkewX(deg) => quote! { #target.skew_x(#deg) },
        UtilityDecl::SkewY(deg) => quote! { #target.skew_y(#deg) },
        UtilityDecl::Translate { axis, value, negative } => {
            let px = const_size_px(value, *negative);
            match axis {
                Axis2D::X => quote! { #target.translate_x(#px) },
                Axis2D::Y => quote! { #target.translate_y(#px) },
                Axis2D::Both => quote! { #target.translate_x(#px).translate_y(#px) },
            }
        }
        UtilityDecl::TranslateZ { value, negative } => {
            let px = const_size_px(value, *negative);
            quote! { #target.translate_z(#px) }
        }
        UtilityDecl::Perspective(px) => quote! { #target.perspective(#px) },
        UtilityDecl::PerspectiveOrigin(o) => {
            let (ox, oy) = transform_origin_coords(*o);
            quote! { #target.perspective_origin(#ox, #oy) }
        }
        UtilityDecl::TransformStyle3d(preserve) => {
            let ts = if *preserve {
                quote! { #ms::TransformStyle::Preserve3d }
            } else {
                quote! { #ms::TransformStyle::Flat }
            };
            quote! { #target.transform_style(#ts) }
        }
        UtilityDecl::BackfaceHidden(hidden) => {
            let bv = if *hidden {
                quote! { #ms::BackfaceVisibility::Hidden }
            } else {
                quote! { #ms::BackfaceVisibility::Visible }
            };
            quote! { #target.backface_visibility(#bv) }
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
        UtilityDecl::MixBlendMode(m) => {
            let bm = super::super::mask::blend_mode_tokens(*m);
            quote! { #target.mix_blend_mode(#bm) }
        }
        UtilityDecl::Visibility(v) => {
            let vis = visibility_tokens(*v);
            quote! { #target.visibility(#vis) }
        }
        _ => {
            return Err(syn::Error::new(
                span,
                "internal error: non-const-packable utility reached ConstStyleBuilder lowering",
            ));
        }
    };
    Ok(out)
}
