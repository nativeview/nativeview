//! Shared enum, length, grid-track, and transform-origin token lowering helpers for `tw!`.

use nativeview_style_syntax::{
    AlignItemsKind, AlignSelfKind, CssLength, CursorValue, DisplayKind, FlexWrapKind, FontSizeValue,
    GridLineValue, GridSpan, GridTemplate, JustifyContentKind, LengthUnit, LineHeightValue, OverflowKind,
    OverscrollKind, PositionKind, RadiusValue, ShadowKind, SizeValue, SpacingValue, StrokeWidth,
    TextAlignKind, TextDecorationKind, TextTransformKind, TouchActionKind, TrackingValue,
    TransformOrigin, UserSelectKind, VisibilityKind, WhiteSpaceKind, WordBreakKind,
};
use proc_macro2::TokenStream;
use quote::quote;

pub(crate) fn lower_spacing_px(v: &SpacingValue, themed: bool) -> TokenStream {
    match v {
        SpacingValue::Scale(step) => {
            if *step == 0.0 || !themed {
                let px = step * 4.0;
                quote! { #px }
            } else {
                quote! { ::nativeview_style::LengthExpr::SpaceStep(#step).resolve_px(__nv_theme, __nv_env) }
            }
        }
        SpacingValue::OnePx { negative } => {
            let v: f32 = if *negative { -1.0 } else { 1.0 };
            quote! { #v }
        }
        SpacingValue::Auto => quote! { 0.0f32 },
        SpacingValue::SafeArea => {
            quote! { ::nativeview_style::LengthExpr::SafeArea(::nativeview_style::SafeAreaEdge::Top).resolve_px(__nv_theme, __nv_env) }
        }
        SpacingValue::Keyboard => {
            quote! { ::nativeview_style::LengthExpr::KeyboardBottom.resolve_px(__nv_theme, __nv_env) }
        }
        SpacingValue::Length(len) => lower_css_length_px(*len, themed),
        SpacingValue::CustomVar { name, negative } => {
            let base = quote! {
                ::nativeview_style::LengthExpr::Custom {
                    id: ::nativeview_style::TokenId::of(#name),
                    fallback_px: 0.0,
                }
                .resolve_px(__nv_theme, __nv_env)
            };
            if *negative {
                quote! { -(#base) }
            } else {
                base
            }
        }
    }
}

pub(crate) fn lower_size_dim(v: &SizeValue, negative: bool, themed: bool) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let sign: f32 = if negative { -1.0 } else { 1.0 };
    match v {
        SizeValue::Scale(step) => {
            let s = step * sign;
            if s == 0.0 || !themed {
                let px = s * 4.0;
                quote! { #ms::Dimension::Points(#px) }
            } else {
                quote! { #ms::Dimension::Points(::nativeview_style::LengthExpr::SpaceStep(#s).resolve_px(__nv_theme, __nv_env)) }
            }
        }
        SizeValue::OnePx => {
            let px = 1.0 * sign;
            quote! { #ms::Dimension::Points(#px) }
        }
        SizeValue::Full | SizeValue::Screen => {
            let pct = 100.0 * sign;
            quote! { #ms::Dimension::Percent(#pct) }
        }
        SizeValue::Auto | SizeValue::Fit | SizeValue::Min | SizeValue::Max | SizeValue::None => {
            quote! { #ms::Dimension::Auto }
        }
        SizeValue::Safe => quote! {
            #ms::Dimension::Points(
                (__nv_env.safe_inset(::nativeview_style::SafeAreaEdge::Top)
                    + __nv_env.safe_inset(::nativeview_style::SafeAreaEdge::Bottom))
                    * #sign
            )
        },
        SizeValue::Named(tok) => {
            let px = tok.px() * sign;
            quote! { #ms::Dimension::Points(#px) }
        }
        SizeValue::Fraction(n, d) => {
            let pct = if *d != 0 {
                (f32::from(*n) / f32::from(*d)) * 100.0 * sign
            } else {
                0.0
            };
            quote! { #ms::Dimension::Percent(#pct) }
        }
        SizeValue::Length(len) => lower_css_length_dim(*len, sign, themed),
        SizeValue::CustomVar(name) => quote! {
            #ms::Dimension::Points(
                ::nativeview_style::LengthExpr::Custom {
                    id: ::nativeview_style::TokenId::of(#name),
                    fallback_px: 0.0,
                }
                .resolve_px(__nv_theme, __nv_env)
                    * #sign
            )
        },
    }
}

pub(crate) fn lower_size_px(v: &SizeValue, negative: bool, themed: bool) -> TokenStream {
    let sign: f32 = if negative { -1.0 } else { 1.0 };
    match v {
        SizeValue::Scale(step) => {
            let s = step * sign;
            if s == 0.0 || !themed {
                let px = s * 4.0;
                quote! { #px }
            } else {
                quote! { ::nativeview_style::LengthExpr::SpaceStep(#s).resolve_px(__nv_theme, __nv_env) }
            }
        }
        SizeValue::OnePx => {
            let px = 1.0 * sign;
            quote! { #px }
        }
        SizeValue::Named(tok) => {
            let px = tok.px() * sign;
            quote! { #px }
        }
        SizeValue::Length(len) => {
            let inner = lower_css_length_px(*len, themed);
            if negative {
                quote! { -(#inner) }
            } else {
                inner
            }
        }
        SizeValue::CustomVar(name) => quote! {
            ::nativeview_style::LengthExpr::Custom {
                id: ::nativeview_style::TokenId::of(#name),
                fallback_px: 0.0,
            }
            .resolve_px(__nv_theme, __nv_env)
                * #sign
        },
        _ => quote! { 0.0f32 },
    }
}

pub(crate) fn lower_css_length_px(len: CssLength, themed: bool) -> TokenStream {
    let v = len.value;
    match len.unit {
        LengthUnit::Px | LengthUnit::Unitless => quote! { #v },
        LengthUnit::Rem | LengthUnit::Em => {
            if themed {
                quote! { ::nativeview_style::LengthExpr::Rem(#v).resolve_px(__nv_theme, __nv_env) }
            } else {
                let px = v * 16.0;
                quote! { #px }
            }
        }
        LengthUnit::Ch => {
            let rem = v * 0.5;
            if themed {
                quote! { ::nativeview_style::LengthExpr::Rem(#rem).resolve_px(__nv_theme, __nv_env) }
            } else {
                let px = v * 8.0;
                quote! { #px }
            }
        }
        _ => quote! { #v },
    }
}

fn lower_css_length_dim(len: CssLength, sign: f32, themed: bool) -> TokenStream {
    let ms = quote! { ::nativeview_style::__macro_support };
    let v = len.value * sign;
    match len.unit {
        LengthUnit::Px | LengthUnit::Unitless => quote! { #ms::Dimension::Points(#v) },
        LengthUnit::Percent
        | LengthUnit::Vw
        | LengthUnit::Vh
        | LengthUnit::Svw
        | LengthUnit::Svh
        | LengthUnit::Lvw
        | LengthUnit::Lvh
        | LengthUnit::Dvw
        | LengthUnit::Dvh => {
            quote! { #ms::Dimension::Percent(#v) }
        }
        LengthUnit::Cqw => quote! { #ms::Dimension::Cqw(#v) },
        LengthUnit::Cqh => quote! { #ms::Dimension::Cqh(#v) },
        LengthUnit::Cqi => quote! { #ms::Dimension::Cqi(#v) },
        LengthUnit::Cqb => quote! { #ms::Dimension::Cqb(#v) },
        LengthUnit::Rem | LengthUnit::Em => {
            if themed {
                quote! { #ms::Dimension::Points(::nativeview_style::LengthExpr::Rem(#v).resolve_px(__nv_theme, __nv_env)) }
            } else {
                let px = v * 16.0;
                quote! { #ms::Dimension::Points(#px) }
            }
        }
        LengthUnit::Ch => {
            let rem = v * 0.5;
            if themed {
                quote! { #ms::Dimension::Points(::nativeview_style::LengthExpr::Rem(#rem).resolve_px(__nv_theme, __nv_env)) }
            } else {
                let px = v * 8.0;
                quote! { #ms::Dimension::Points(#px) }
            }
        }
    }
}

pub(crate) fn lower_stroke_px(w: StrokeWidth, themed: bool) -> TokenStream {
    match w {
        StrokeWidth::Px(v) => quote! { #v },
        StrokeWidth::None => quote! { 0.0f32 },
        StrokeWidth::Hairline => {
            quote! { ::nativeview_style::LengthExpr::Hairline.resolve_px(__nv_theme, __nv_env) }
        }
        StrokeWidth::Length(len) => lower_css_length_px(len, themed),
    }
}

pub(crate) fn lower_radius_px(r: RadiusValue, themed: bool) -> TokenStream {
    let sr = quote! { ::nativeview_style::SemanticRadius };
    match r {
        RadiusValue::None => quote! { 0.0f32 },
        RadiusValue::Full => quote! { 9999.0f32 },
        RadiusValue::Xs => quote! { __nv_theme.radius(#sr::Xs) },
        RadiusValue::Sm => quote! { __nv_theme.radius(#sr::Sm) },
        RadiusValue::Md => quote! { __nv_theme.radius(#sr::Md) },
        RadiusValue::Lg => quote! { __nv_theme.radius(#sr::Lg) },
        RadiusValue::Xl => quote! { __nv_theme.radius(#sr::Xl) },
        RadiusValue::TwoXl => quote! { __nv_theme.radius(#sr::Xl2) },
        RadiusValue::ThreeXl => quote! { __nv_theme.radius(#sr::Xl3) },
        RadiusValue::Length(len) => lower_css_length_px(len, themed),
    }
}

pub(crate) fn lower_font_size(
    target: TokenStream,
    fs: FontSizeValue,
    themed: bool,
) -> TokenStream {
    let st = quote! { ::nativeview_style::SemanticTextSize };
    let sem = match fs {
        FontSizeValue::Xs => Some(quote! { #st::Xs }),
        FontSizeValue::Sm => Some(quote! { #st::Sm }),
        FontSizeValue::Base => Some(quote! { #st::Base }),
        FontSizeValue::Lg => Some(quote! { #st::Lg }),
        FontSizeValue::Xl => Some(quote! { #st::Xl }),
        FontSizeValue::TwoXl => Some(quote! { #st::Xl2 }),
        FontSizeValue::ThreeXl => Some(quote! { #st::Xl3 }),
        FontSizeValue::FourXl => Some(quote! { #st::Xl4 }),
        _ => None,
    };
    if let Some(role) = sem {
        return quote! {
            #target
                .font_size(::nativeview_style::LengthExpr::TextSize(#role).resolve_px(__nv_theme, __nv_env))
                .line_height_ratio(__nv_theme.text_size(#role).1)
        };
    }
    match fs {
        FontSizeValue::FiveXl => quote! { #target.font_size(48.0 * __nv_env.sanitized_text_scale()) },
        FontSizeValue::SixXl => quote! { #target.font_size(60.0 * __nv_env.sanitized_text_scale()) },
        FontSizeValue::SevenXl => quote! { #target.font_size(72.0 * __nv_env.sanitized_text_scale()) },
        FontSizeValue::EightXl => quote! { #target.font_size(96.0 * __nv_env.sanitized_text_scale()) },
        FontSizeValue::NineXl => quote! { #target.font_size(128.0 * __nv_env.sanitized_text_scale()) },
        FontSizeValue::Length(len) => {
            let px = lower_css_length_px(len, themed);
            quote! { #target.font_size(#px) }
        }
        _ => target,
    }
}

pub(crate) fn lower_line_height(
    target: TokenStream,
    lh: LineHeightValue,
    themed: bool,
) -> TokenStream {
    match lh {
        LineHeightValue::None => quote! { #target.line_height_ratio(1.0) },
        LineHeightValue::Tight => quote! { #target.line_height_ratio(1.25) },
        LineHeightValue::Snug => quote! { #target.line_height_ratio(1.375) },
        LineHeightValue::Normal => quote! { #target.line_height_ratio(1.5) },
        LineHeightValue::Relaxed => quote! { #target.line_height_ratio(1.625) },
        LineHeightValue::Loose => quote! { #target.line_height_ratio(2.0) },
        LineHeightValue::Ratio(r) => quote! { #target.line_height_ratio(#r) },
        LineHeightValue::Scale(step) => {
            let px = if step == 0.0 || !themed {
                let p = step * 4.0;
                quote! { #p }
            } else {
                quote! { ::nativeview_style::LengthExpr::SpaceStep(#step).resolve_px(__nv_theme, __nv_env) }
            };
            quote! { #target.line_height_px(#px) }
        }
        LineHeightValue::Length(len) => {
            let px = lower_css_length_px(len, themed);
            quote! { #target.line_height_px(#px) }
        }
    }
}

pub(crate) fn lower_tracking_px(tr: TrackingValue, themed: bool) -> TokenStream {
    match tr {
        TrackingValue::Normal => quote! { 0.0f32 },
        TrackingValue::Tighter => {
            quote! { ::nativeview_style::LengthExpr::Rem(-0.05).resolve_px(__nv_theme, __nv_env) }
        }
        TrackingValue::Tight => {
            quote! { ::nativeview_style::LengthExpr::Rem(-0.025).resolve_px(__nv_theme, __nv_env) }
        }
        TrackingValue::Wide => {
            quote! { ::nativeview_style::LengthExpr::Rem(0.025).resolve_px(__nv_theme, __nv_env) }
        }
        TrackingValue::Wider => {
            quote! { ::nativeview_style::LengthExpr::Rem(0.05).resolve_px(__nv_theme, __nv_env) }
        }
        TrackingValue::Widest => {
            quote! { ::nativeview_style::LengthExpr::Rem(0.1).resolve_px(__nv_theme, __nv_env) }
        }
        TrackingValue::Length(len) => lower_css_length_px(len, themed),
    }
}

pub(crate) fn lower_grid_template(t: &GridTemplate) -> TokenStream {
    let gt = quote! { ::nativeview_style::__macro_support::GridTrack };
    match t {
        GridTemplate::Count(n) => quote! { [#gt::repeat_minmax_zero_fr(#n)] },
        GridTemplate::None | GridTemplate::Subgrid => quote! { ::std::vec::Vec::<#gt>::new() },
        GridTemplate::Arbitrary(raw) => {
            let tracks = parse_arbitrary_grid_tracks(raw);
            quote! { [#(#tracks),*] }
        }
    }
}

fn parse_arbitrary_grid_tracks(raw: &str) -> Vec<TokenStream> {
    let gt = quote! { ::nativeview_style::__macro_support::GridTrack };
    let gu = quote! { ::nativeview_style::__macro_support::GridTrackUnit };
    raw.split(['_', ' '])
        .filter(|s| !s.is_empty())
        .map(|part| {
            let p = part.trim();
            if p == "auto" {
                quote! { #gt::auto() }
            } else if let Some(n) = p.strip_suffix("fr").and_then(|s| s.parse::<f32>().ok()) {
                quote! { #gt::fr(#n) }
            } else if let Some(n) = p.strip_suffix("px").and_then(|s| s.parse::<f32>().ok()) {
                quote! { #gt::px(#n) }
            } else if let Some(n) = p.strip_suffix('%').and_then(|s| s.parse::<f32>().ok()) {
                quote! { #gt::percent(#n) }
            } else if let Some(inner) = p.strip_prefix("minmax(").and_then(|s| s.strip_suffix(')'))
                && let Some((a, b)) = inner.split_once(',')
            {
                let ua = parse_grid_unit(a.trim(), &gu);
                let ub = parse_grid_unit(b.trim(), &gu);
                quote! { #gt::minmax(#ua, #ub) }
            } else {
                quote! { #gt::auto() }
            }
        })
        .collect()
}

fn parse_grid_unit(raw: &str, gu: &TokenStream) -> TokenStream {
    if raw == "auto" {
        quote! { #gu::Auto }
    } else if raw == "min-content" {
        quote! { #gu::MinContent }
    } else if raw == "max-content" {
        quote! { #gu::MaxContent }
    } else if let Some(n) = raw.strip_suffix("fr").and_then(|s| s.parse::<f32>().ok()) {
        quote! { #gu::Fr(#n) }
    } else if let Some(n) = raw.strip_suffix("px").and_then(|s| s.parse::<f32>().ok()) {
        quote! { #gu::Px(#n) }
    } else if let Some(n) = raw.strip_suffix('%').and_then(|s| s.parse::<f32>().ok()) {
        quote! { #gu::Percent(#n) }
    } else if raw == "0" {
        quote! { #gu::Px(0.0) }
    } else {
        quote! { #gu::Auto }
    }
}

pub(crate) fn lower_grid_span(target: TokenStream, span: GridSpan, is_col: bool) -> TokenStream {
    let gp = quote! { ::nativeview_style::__macro_support::GridTrackPlacement };
    match (is_col, span) {
        (true, GridSpan::Count(n)) => quote! { #target.grid_column_span(#n) },
        (false, GridSpan::Count(n)) => quote! { #target.grid_row_span(#n) },
        (true, GridSpan::Full) => quote! { #target.grid_column(#gp::range(1, -1)) },
        (false, GridSpan::Full) => quote! { #target.grid_row(#gp::range(1, -1)) },
        (true, GridSpan::Auto) => quote! { #target.grid_column(#gp::AUTO) },
        (false, GridSpan::Auto) => quote! { #target.grid_row(#gp::AUTO) },
    }
}

pub(crate) fn grid_line_tokens(line: GridLineValue) -> TokenStream {
    let gl = quote! { ::nativeview_style::__macro_support::GridLine };
    match line {
        GridLineValue::Auto => quote! { #gl::Auto },
        GridLineValue::Line(n) => quote! { #gl::Line(#n) },
    }
}

pub(crate) fn display_tokens(k: DisplayKind) -> TokenStream {
    let d = quote! { ::nativeview_style::__macro_support::Display };
    match k {
        DisplayKind::Flex => quote! { #d::Flex },
        DisplayKind::InlineFlex => quote! { #d::InlineFlex },
        DisplayKind::Grid => quote! { #d::Grid },
        DisplayKind::Block => quote! { #d::Block },
        DisplayKind::Contents => quote! { #d::Contents },
        DisplayKind::Hidden => quote! { #d::None },
    }
}

pub(crate) fn position_tokens(k: PositionKind) -> TokenStream {
    let p = quote! { ::nativeview_style::__macro_support::PositionMode };
    match k {
        PositionKind::Relative => quote! { #p::Relative },
        PositionKind::Absolute => quote! { #p::Absolute },
        PositionKind::Fixed => quote! { #p::Fixed },
        PositionKind::Sticky => quote! { #p::Sticky },
        PositionKind::Static => quote! { #p::Static },
    }
}

pub(crate) fn flex_wrap_tokens(w: FlexWrapKind) -> TokenStream {
    let fw = quote! { ::nativeview_style::__macro_support::FlexWrap };
    match w {
        FlexWrapKind::Wrap => quote! { #fw::Wrap },
        FlexWrapKind::NoWrap => quote! { #fw::NoWrap },
        FlexWrapKind::WrapReverse => quote! { #fw::WrapReverse },
    }
}

pub(crate) fn align_items_tokens(a: AlignItemsKind) -> TokenStream {
    let fa = quote! { ::nativeview_style::__macro_support::FlexAlign };
    match a {
        AlignItemsKind::Start => quote! { #fa::FlexStart },
        AlignItemsKind::End => quote! { #fa::FlexEnd },
        AlignItemsKind::Center => quote! { #fa::Center },
        AlignItemsKind::Baseline => quote! { #fa::Baseline },
        AlignItemsKind::Stretch => quote! { #fa::Stretch },
    }
}

pub(crate) fn align_self_tokens(a: AlignSelfKind) -> TokenStream {
    let s = quote! { ::nativeview_style::__macro_support::AlignSelf };
    match a {
        AlignSelfKind::Auto => quote! { #s::Auto },
        AlignSelfKind::Start => quote! { #s::FlexStart },
        AlignSelfKind::End => quote! { #s::FlexEnd },
        AlignSelfKind::Center => quote! { #s::Center },
        AlignSelfKind::Baseline => quote! { #s::Baseline },
        AlignSelfKind::Stretch => quote! { #s::Stretch },
    }
}

pub(crate) fn justify_tokens(j: JustifyContentKind) -> TokenStream {
    let fj = quote! { ::nativeview_style::__macro_support::FlexJustify };
    match j {
        JustifyContentKind::Start | JustifyContentKind::Normal | JustifyContentKind::Stretch => {
            quote! { #fj::FlexStart }
        }
        JustifyContentKind::End => quote! { #fj::FlexEnd },
        JustifyContentKind::Center => quote! { #fj::Center },
        JustifyContentKind::Between => quote! { #fj::SpaceBetween },
        JustifyContentKind::Around => quote! { #fj::SpaceAround },
        JustifyContentKind::Evenly => quote! { #fj::SpaceEvenly },
    }
}

pub(crate) fn text_align_tokens(ta: TextAlignKind) -> TokenStream {
    let t = quote! { ::nativeview_style::__macro_support::TextAlign };
    match ta {
        TextAlignKind::Left => quote! { #t::Left },
        TextAlignKind::Center => quote! { #t::Center },
        TextAlignKind::Right => quote! { #t::Right },
        TextAlignKind::Justify => quote! { #t::Justify },
        TextAlignKind::Start => quote! { #t::Start },
        TextAlignKind::End => quote! { #t::End },
    }
}

pub(crate) fn text_decoration_tokens(td: TextDecorationKind) -> TokenStream {
    let t = quote! { ::nativeview_style::__macro_support::TextDecoration };
    match td {
        TextDecorationKind::Underline => quote! { #t::UNDERLINE },
        TextDecorationKind::LineThrough => quote! { #t::LINE_THROUGH },
        TextDecorationKind::Overline => quote! { #t::OVERLINE },
        TextDecorationKind::None => quote! { #t::NONE },
    }
}

pub(crate) fn text_transform_tokens(tt: TextTransformKind) -> TokenStream {
    let t = quote! { ::nativeview_style::__macro_support::TextTransform };
    match tt {
        TextTransformKind::None => quote! { #t::None },
        TextTransformKind::Uppercase => quote! { #t::Uppercase },
        TextTransformKind::Lowercase => quote! { #t::Lowercase },
        TextTransformKind::Capitalize => quote! { #t::Capitalize },
    }
}

pub(crate) fn white_space_tokens(ws: WhiteSpaceKind) -> TokenStream {
    let w = quote! { ::nativeview_style::__macro_support::WhiteSpace };
    match ws {
        WhiteSpaceKind::Normal => quote! { #w::Normal },
        WhiteSpaceKind::NoWrap => quote! { #w::NoWrap },
        WhiteSpaceKind::Pre => quote! { #w::Pre },
        WhiteSpaceKind::PreLine => quote! { #w::PreLine },
        WhiteSpaceKind::PreWrap => quote! { #w::PreWrap },
        WhiteSpaceKind::BreakSpaces => quote! { #w::BreakSpaces },
    }
}

pub(crate) fn word_break_tokens(wb: WordBreakKind) -> TokenStream {
    let w = quote! { ::nativeview_style::__macro_support::OverflowWrap };
    match wb {
        WordBreakKind::Normal | WordBreakKind::Keep => quote! { #w::Normal },
        WordBreakKind::Words => quote! { #w::BreakWord },
        WordBreakKind::All => quote! { #w::Anywhere },
    }
}

pub(crate) fn user_select_tokens(us: UserSelectKind) -> TokenStream {
    let u = quote! { ::nativeview_style::__macro_support::UserSelect };
    match us {
        UserSelectKind::None => quote! { #u::None },
        UserSelectKind::Text => quote! { #u::Text },
        UserSelectKind::All => quote! { #u::All },
        UserSelectKind::Auto => quote! { #u::Auto },
    }
}

pub(crate) fn semantic_shadow_tokens(sk: ShadowKind) -> TokenStream {
    let s = quote! { ::nativeview_style::SemanticShadow };
    match sk {
        ShadowKind::None => quote! { #s::None },
        ShadowKind::TwoXs | ShadowKind::Xs => quote! { #s::Xs },
        ShadowKind::Sm => quote! { #s::Sm },
        ShadowKind::Md => quote! { #s::Md },
        ShadowKind::Lg => quote! { #s::Lg },
        ShadowKind::Xl | ShadowKind::TwoXl => quote! { #s::Xl },
    }
}

pub(crate) fn overflow_tokens(k: OverflowKind) -> TokenStream {
    let o = quote! { ::nativeview_style::__macro_support::Overflow };
    match k {
        OverflowKind::Auto => quote! { #o::Auto },
        OverflowKind::Hidden => quote! { #o::Hidden },
        OverflowKind::Clip => quote! { #o::Clip },
        OverflowKind::Visible => quote! { #o::Visible },
        OverflowKind::Scroll => quote! { #o::Scroll },
    }
}

pub(crate) fn overscroll_tokens(k: OverscrollKind) -> TokenStream {
    let o = quote! { ::nativeview_style::__macro_support::OverscrollBehavior };
    match k {
        OverscrollKind::Auto => quote! { #o::Auto },
        OverscrollKind::Contain => quote! { #o::Contain },
        OverscrollKind::None => quote! { #o::None },
    }
}

pub(crate) fn cursor_tokens(c: CursorValue) -> TokenStream {
    let ck = quote! { ::nativeview_style::__macro_support::CursorKind };
    match c {
        CursorValue::Auto => quote! { #ck::Auto },
        CursorValue::Default => quote! { #ck::Default },
        CursorValue::Pointer | CursorValue::ContextMenu | CursorValue::Help => {
            quote! { #ck::Pointer }
        }
        CursorValue::Wait => quote! { #ck::Wait },
        CursorValue::Text | CursorValue::VerticalText => quote! { #ck::Text },
        CursorValue::Move | CursorValue::AllScroll => quote! { #ck::Move },
        CursorValue::NotAllowed | CursorValue::NoDrop => quote! { #ck::NotAllowed },
        CursorValue::Progress => quote! { #ck::Progress },
        CursorValue::Crosshair | CursorValue::Cell => quote! { #ck::Crosshair },
        CursorValue::Alias => quote! { #ck::Alias },
        CursorValue::Copy => quote! { #ck::Copy },
        CursorValue::Grab => quote! { #ck::Grab },
        CursorValue::Grabbing => quote! { #ck::Grabbing },
        CursorValue::ColResize
        | CursorValue::EResize
        | CursorValue::WResize
        | CursorValue::EwResize => quote! { #ck::ColResize },
        CursorValue::RowResize
        | CursorValue::NResize
        | CursorValue::SResize
        | CursorValue::NsResize => quote! { #ck::RowResize },
        CursorValue::None
        | CursorValue::NeResize
        | CursorValue::NwResize
        | CursorValue::SeResize
        | CursorValue::SwResize
        | CursorValue::NeswResize
        | CursorValue::NwseResize
        | CursorValue::ZoomIn
        | CursorValue::ZoomOut => quote! { #ck::Default },
    }
}

pub(crate) fn touch_action_tokens(ta: TouchActionKind) -> TokenStream {
    let t = quote! { ::nativeview_style::__macro_support::TouchAction };
    match ta {
        TouchActionKind::Auto => quote! { #t::AUTO },
        TouchActionKind::None => quote! { #t::NONE },
        TouchActionKind::PanX => quote! { #t::PAN_X },
        TouchActionKind::PanY => quote! { #t::PAN_Y },
        TouchActionKind::Manipulation => quote! { #t::MANIPULATION },
        TouchActionKind::PinchZoom => quote! { #t::PINCH_ZOOM },
    }
}

pub(crate) fn transform_origin_coords(o: TransformOrigin) -> (f32, f32) {
    match o {
        TransformOrigin::Center => (0.5, 0.5),
        TransformOrigin::Top => (0.5, 0.0),
        TransformOrigin::TopRight => (1.0, 0.0),
        TransformOrigin::Right => (1.0, 0.5),
        TransformOrigin::BottomRight => (1.0, 1.0),
        TransformOrigin::Bottom => (0.5, 1.0),
        TransformOrigin::BottomLeft => (0.0, 1.0),
        TransformOrigin::Left => (0.0, 0.5),
        TransformOrigin::TopLeft => (0.0, 0.0),
    }
}

pub(crate) fn visibility_tokens(v: VisibilityKind) -> TokenStream {
    let vis = quote! { ::nativeview_style::__macro_support::Visibility };
    match v {
        VisibilityKind::Visible => quote! { #vis::Visible },
        VisibilityKind::Invisible | VisibilityKind::Collapse => quote! { #vis::Hidden },
    }
}
