//! Effects, overflow, overscroll, interaction, 2D transform, visibility, transition, and
//! keyframe animation parsers.

use crate::classes::layout::parse_size_value;
use crate::classes::parse_util::{decode_tailwind_underscores, parse_strict_non_neg_f32};
use crate::classes::utility::{
    AnimationPreset, Axis2D, CursorValue, EasingKind, OverflowKind, OverscrollKind,
    ScrollSnapAlign, ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, ScrollbarsKind,
    ShadowKind,
    SizeValue, TouchActionKind, TransformOrigin, TransitionPreset, UtilityDecl, VisibilityKind,
};
use crate::error::StyleSyntaxError;
use crate::span::ByteSpan;

/// Attempts to parse `raw` as an effect, overflow, interaction, transform, or transition utility.
pub(crate) fn try_parse_transform_or_effect(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    if let Some(decl) = match_static_effect_keyword(raw) {
        return Ok(Some(decl));
    }

    if let Some(rest) = raw.strip_prefix("opacity-") {
        return Ok(Some(UtilityDecl::Opacity(parse_opacity(rest, raw, span)?)));
    }

    if let Some(decl) = try_parse_overflow(raw) {
        return Ok(Some(decl));
    }

    if let Some(rest) = raw.strip_prefix("hit-outset-") {
        return parse_hit_outset(rest, raw, span).map(Some);
    }

    if let Some(rest) = raw.strip_prefix("cursor-")
        && let Some(c) = parse_cursor(rest)
    {
        return Ok(Some(UtilityDecl::Cursor(c)));
    }

    if let Some(decl) = try_parse_transform(raw, span)? {
        return Ok(Some(decl));
    }

    if let Some(rest) = raw.strip_prefix("duration-") {
        return Ok(Some(UtilityDecl::DurationMs(parse_duration_ms(rest, raw, span)?)));
    }
    if let Some(rest) = raw.strip_prefix("delay-") {
        return Ok(Some(UtilityDecl::DelayMs(parse_duration_ms(rest, raw, span)?)));
    }
    if let Some(rest) = raw.strip_prefix("ease-")
        && let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
    {
        let t = inner.trim();
        if t.is_empty() {
            return Err(StyleSyntaxError::new(span, "empty easing function `ease-[]`"));
        }
        return Ok(Some(UtilityDecl::Ease(EasingKind::Arbitrary(
            decode_tailwind_underscores(t),
        ))));
    }

    Ok(None)
}

/// `hit-outset-{n}` / `-x-{n}` / `-y-{n}`: spacing scale (`n * 4px`), `px`, or arbitrary
/// `[<n>px]`, never negative and at most `255px` per side.
fn parse_hit_outset(rest: &str, raw: &str, span: ByteSpan) -> Result<UtilityDecl, StyleSyntaxError> {
    let (axis, value) = match rest.split_once('-') {
        Some(("x", v)) => (Axis2D::X, v),
        Some(("y", v)) => (Axis2D::Y, v),
        _ => (Axis2D::Both, rest),
    };
    let px = if value == "px" {
        Some(1.0)
    } else if let Some(n) = parse_strict_non_neg_f32(value) {
        Some(n * 4.0)
    } else {
        value
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix("px]"))
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
    };
    match px {
        Some(px) if px <= 255.0 => Ok(UtilityDecl::HitOutset { axis, px }),
        Some(_) => Err(StyleSyntaxError::new(span, format!("`{raw}` exceeds the 255px hit outset"))),
        None => Err(StyleSyntaxError::new(
            span,
            format!("invalid hit outset `{raw}` (expected `hit-outset-2`, `hit-outset-px` or `hit-outset-[10px]`)"),
        )),
    }
}

fn match_static_effect_keyword(raw: &str) -> Option<UtilityDecl> {
    let d = match raw {
        // Shadow
        "shadow" => UtilityDecl::Shadow(ShadowKind::Md),
        "shadow-none" => UtilityDecl::Shadow(ShadowKind::None),
        "shadow-2xs" => UtilityDecl::Shadow(ShadowKind::TwoXs),
        "shadow-xs" => UtilityDecl::Shadow(ShadowKind::Xs),
        "shadow-sm" => UtilityDecl::Shadow(ShadowKind::Sm),
        "shadow-md" => UtilityDecl::Shadow(ShadowKind::Md),
        "shadow-lg" => UtilityDecl::Shadow(ShadowKind::Lg),
        "shadow-xl" => UtilityDecl::Shadow(ShadowKind::Xl),
        "shadow-2xl" => UtilityDecl::Shadow(ShadowKind::TwoXl),
        // Pointer events
        "pointer-events-none" => UtilityDecl::PointerEvents(false),
        "pointer-events-auto" => UtilityDecl::PointerEvents(true),
        // Touch action
        "touch-auto" => UtilityDecl::TouchAction(TouchActionKind::Auto),
        "touch-none" => UtilityDecl::TouchAction(TouchActionKind::None),
        "touch-pan-x" => UtilityDecl::TouchAction(TouchActionKind::PanX),
        "touch-pan-y" => UtilityDecl::TouchAction(TouchActionKind::PanY),
        "touch-manipulation" => UtilityDecl::TouchAction(TouchActionKind::Manipulation),
        "touch-pinch-zoom" => UtilityDecl::TouchAction(TouchActionKind::PinchZoom),
        // Transform origin
        "origin-center" => UtilityDecl::TransformOrigin(TransformOrigin::Center),
        "origin-top" => UtilityDecl::TransformOrigin(TransformOrigin::Top),
        "origin-top-right" => UtilityDecl::TransformOrigin(TransformOrigin::TopRight),
        "origin-right" => UtilityDecl::TransformOrigin(TransformOrigin::Right),
        "origin-bottom-right" => UtilityDecl::TransformOrigin(TransformOrigin::BottomRight),
        "origin-bottom" => UtilityDecl::TransformOrigin(TransformOrigin::Bottom),
        "origin-bottom-left" => UtilityDecl::TransformOrigin(TransformOrigin::BottomLeft),
        "origin-left" => UtilityDecl::TransformOrigin(TransformOrigin::Left),
        "origin-top-left" => UtilityDecl::TransformOrigin(TransformOrigin::TopLeft),
        // 3D perspective presets, perspective origin, transform-style, backface-visibility
        "perspective-dramatic" => UtilityDecl::Perspective(100.0),
        "perspective-near" => UtilityDecl::Perspective(300.0),
        "perspective-normal" => UtilityDecl::Perspective(500.0),
        "perspective-midrange" => UtilityDecl::Perspective(800.0),
        "perspective-distant" => UtilityDecl::Perspective(1200.0),
        "perspective-none" => UtilityDecl::Perspective(0.0),
        "perspective-origin-center" => UtilityDecl::PerspectiveOrigin(TransformOrigin::Center),
        "perspective-origin-top" => UtilityDecl::PerspectiveOrigin(TransformOrigin::Top),
        "perspective-origin-top-right" => UtilityDecl::PerspectiveOrigin(TransformOrigin::TopRight),
        "perspective-origin-right" => UtilityDecl::PerspectiveOrigin(TransformOrigin::Right),
        "perspective-origin-bottom-right" => UtilityDecl::PerspectiveOrigin(TransformOrigin::BottomRight),
        "perspective-origin-bottom" => UtilityDecl::PerspectiveOrigin(TransformOrigin::Bottom),
        "perspective-origin-bottom-left" => UtilityDecl::PerspectiveOrigin(TransformOrigin::BottomLeft),
        "perspective-origin-left" => UtilityDecl::PerspectiveOrigin(TransformOrigin::Left),
        "perspective-origin-top-left" => UtilityDecl::PerspectiveOrigin(TransformOrigin::TopLeft),
        "transform-3d" => UtilityDecl::TransformStyle3d(true),
        "transform-flat" => UtilityDecl::TransformStyle3d(false),
        "backface-hidden" => UtilityDecl::BackfaceHidden(true),
        "backface-visible" => UtilityDecl::BackfaceHidden(false),
        // Isolation & visibility
        "isolate" => UtilityDecl::Isolate(true),
        "isolation-auto" => UtilityDecl::Isolate(false),
        "visible" => UtilityDecl::Visibility(VisibilityKind::Visible),
        "invisible" => UtilityDecl::Visibility(VisibilityKind::Invisible),
        "collapse" => UtilityDecl::Visibility(VisibilityKind::Collapse),
        // Transition & easing
        "transition" => UtilityDecl::Transition(TransitionPreset::Default),
        "transition-colors" => UtilityDecl::Transition(TransitionPreset::Colors),
        "transition-opacity" => UtilityDecl::Transition(TransitionPreset::Opacity),
        "transition-transform" => UtilityDecl::Transition(TransitionPreset::Transform),
        "transition-shadow" => UtilityDecl::Transition(TransitionPreset::Shadow),
        "transition-shape" => UtilityDecl::Transition(TransitionPreset::Shape),
        "transition-filter" => UtilityDecl::Transition(TransitionPreset::Filter),
        "transition-all" => UtilityDecl::Transition(TransitionPreset::All),
        "transition-none" => UtilityDecl::Transition(TransitionPreset::None),
        "ease-linear" => UtilityDecl::Ease(EasingKind::Linear),
        "ease-in" => UtilityDecl::Ease(EasingKind::In),
        "ease-out" => UtilityDecl::Ease(EasingKind::Out),
        "ease-in-out" => UtilityDecl::Ease(EasingKind::InOut),
        // Keyframe animation presets
        "animate-none" => UtilityDecl::Animate(AnimationPreset::None),
        "animate-spin" => UtilityDecl::Animate(AnimationPreset::Spin),
        "animate-pulse" => UtilityDecl::Animate(AnimationPreset::Pulse),
        "animate-bounce" => UtilityDecl::Animate(AnimationPreset::Bounce),
        "animate-ping" => UtilityDecl::Animate(AnimationPreset::Ping),
        _ => return None,
    };
    Some(d)
}

fn parse_opacity(rest: &str, full: &str, span: ByteSpan) -> Result<f32, StyleSyntaxError> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(pct) = t.strip_suffix('%') {
            if let Some(v) = parse_strict_non_neg_f32(pct)
                && (0.0..=100.0).contains(&v)
            {
                return Ok(v / 100.0);
            }
        } else if let Some(v) = parse_strict_non_neg_f32(t)
            && (0.0..=1.0).contains(&v)
        {
            return Ok(v);
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary opacity `[{inner}]` in `{full}` (expected `0..=1` or `0%..=100%`)"),
        ));
    }
    if let Some(v) = parse_strict_non_neg_f32(rest)
        && (0.0..=100.0).contains(&v)
    {
        return Ok(v / 100.0);
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid opacity `{rest}` in `{full}` (expected `0..=100`)"),
    ))
}

fn try_parse_overflow(raw: &str) -> Option<UtilityDecl> {
    let parse_ov = |s: &str| match s {
        "auto" => Some(OverflowKind::Auto),
        "hidden" => Some(OverflowKind::Hidden),
        "clip" => Some(OverflowKind::Clip),
        "visible" => Some(OverflowKind::Visible),
        "scroll" => Some(OverflowKind::Scroll),
        _ => None,
    };
    if let Some(r) = raw.strip_prefix("overflow-x-") {
        return parse_ov(r).map(|kind| UtilityDecl::Overflow { axis: Axis2D::X, kind });
    }
    if let Some(r) = raw.strip_prefix("overflow-y-") {
        return parse_ov(r).map(|kind| UtilityDecl::Overflow { axis: Axis2D::Y, kind });
    }
    if let Some(r) = raw.strip_prefix("overflow-") {
        return parse_ov(r).map(|kind| UtilityDecl::Overflow { axis: Axis2D::Both, kind });
    }
    let parse_os = |s: &str| match s {
        "auto" => Some(OverscrollKind::Auto),
        "contain" => Some(OverscrollKind::Contain),
        "none" => Some(OverscrollKind::None),
        _ => None,
    };
    if let Some(r) = raw.strip_prefix("overscroll-x-") {
        return parse_os(r).map(|kind| UtilityDecl::Overscroll { axis: Axis2D::X, kind });
    }
    if let Some(r) = raw.strip_prefix("overscroll-y-") {
        return parse_os(r).map(|kind| UtilityDecl::Overscroll { axis: Axis2D::Y, kind });
    }
    if let Some(r) = raw.strip_prefix("overscroll-") {
        return parse_os(r).map(|kind| UtilityDecl::Overscroll { axis: Axis2D::Both, kind });
    }
    match raw {
        "scrollbar-auto" => return Some(UtilityDecl::Scrollbars(ScrollbarsKind::Auto)),
        "scrollbar-always" => return Some(UtilityDecl::Scrollbars(ScrollbarsKind::Always)),
        "scrollbar-none" => return Some(UtilityDecl::Scrollbars(ScrollbarsKind::Never)),
        "snap-none" => return Some(UtilityDecl::ScrollSnapAxis(ScrollSnapAxis::None)),
        "snap-x" => return Some(UtilityDecl::ScrollSnapAxis(ScrollSnapAxis::X)),
        "snap-y" => return Some(UtilityDecl::ScrollSnapAxis(ScrollSnapAxis::Y)),
        "snap-both" => return Some(UtilityDecl::ScrollSnapAxis(ScrollSnapAxis::Both)),
        "snap-mandatory" => return Some(UtilityDecl::ScrollSnapStrictness(ScrollSnapStrictness::Mandatory)),
        "snap-proximity" => return Some(UtilityDecl::ScrollSnapStrictness(ScrollSnapStrictness::Proximity)),
        "snap-start" => return Some(UtilityDecl::ScrollSnapAlign(ScrollSnapAlign::Start)),
        "snap-center" => return Some(UtilityDecl::ScrollSnapAlign(ScrollSnapAlign::Center)),
        "snap-end" => return Some(UtilityDecl::ScrollSnapAlign(ScrollSnapAlign::End)),
        "snap-align-none" => return Some(UtilityDecl::ScrollSnapAlign(ScrollSnapAlign::None)),
        "snap-normal" => return Some(UtilityDecl::ScrollSnapStop(ScrollSnapStop::Normal)),
        "snap-always" => return Some(UtilityDecl::ScrollSnapStop(ScrollSnapStop::Always)),
        _ => {}
    }
    None
}

fn parse_cursor(rest: &str) -> Option<CursorValue> {
    let c = match rest {
        "auto" => CursorValue::Auto,
        "default" => CursorValue::Default,
        "pointer" => CursorValue::Pointer,
        "wait" => CursorValue::Wait,
        "text" => CursorValue::Text,
        "move" => CursorValue::Move,
        "help" => CursorValue::Help,
        "not-allowed" => CursorValue::NotAllowed,
        "none" => CursorValue::None,
        "context-menu" => CursorValue::ContextMenu,
        "progress" => CursorValue::Progress,
        "cell" => CursorValue::Cell,
        "crosshair" => CursorValue::Crosshair,
        "vertical-text" => CursorValue::VerticalText,
        "alias" => CursorValue::Alias,
        "copy" => CursorValue::Copy,
        "no-drop" => CursorValue::NoDrop,
        "grab" => CursorValue::Grab,
        "grabbing" => CursorValue::Grabbing,
        "all-scroll" => CursorValue::AllScroll,
        "col-resize" => CursorValue::ColResize,
        "row-resize" => CursorValue::RowResize,
        "n-resize" => CursorValue::NResize,
        "e-resize" => CursorValue::EResize,
        "s-resize" => CursorValue::SResize,
        "w-resize" => CursorValue::WResize,
        "ne-resize" => CursorValue::NeResize,
        "nw-resize" => CursorValue::NwResize,
        "se-resize" => CursorValue::SeResize,
        "sw-resize" => CursorValue::SwResize,
        "ew-resize" => CursorValue::EwResize,
        "ns-resize" => CursorValue::NsResize,
        "nesw-resize" => CursorValue::NeswResize,
        "nwse-resize" => CursorValue::NwseResize,
        "zoom-in" => CursorValue::ZoomIn,
        "zoom-out" => CursorValue::ZoomOut,
        _ => return None,
    };
    Some(c)
}

fn try_parse_transform(
    raw: &str,
    span: ByteSpan,
) -> Result<Option<UtilityDecl>, StyleSyntaxError> {
    let (negative, unsigned) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };

    let scale_axis = if let Some(r) = unsigned.strip_prefix("scale-x-") {
        Some((Axis2D::X, r))
    } else if let Some(r) = unsigned.strip_prefix("scale-y-") {
        Some((Axis2D::Y, r))
    } else {
        unsigned.strip_prefix("scale-").map(|r| (Axis2D::Both, r))
    };
    if let Some((axis, rest)) = scale_axis {
        let factor = parse_scale_factor(rest, negative, raw, span)?;
        return Ok(Some(UtilityDecl::Scale { axis, factor }));
    }

    if let Some(rest) = unsigned.strip_prefix("rotate-x-") {
        let deg = parse_angle_deg(rest, negative, "rotation", raw, span)?;
        return Ok(Some(UtilityDecl::RotateX(deg)));
    }
    if let Some(rest) = unsigned.strip_prefix("rotate-y-") {
        let deg = parse_angle_deg(rest, negative, "rotation", raw, span)?;
        return Ok(Some(UtilityDecl::RotateY(deg)));
    }
    if let Some(rest) = unsigned.strip_prefix("rotate-z-") {
        let deg = parse_angle_deg(rest, negative, "rotation", raw, span)?;
        return Ok(Some(UtilityDecl::Rotate(deg)));
    }
    if let Some(rest) = unsigned.strip_prefix("rotate-") {
        let deg = parse_angle_deg(rest, negative, "rotation", raw, span)?;
        return Ok(Some(UtilityDecl::Rotate(deg)));
    }

    if let Some(rest) = unsigned.strip_prefix("skew-x-") {
        let deg = parse_angle_deg(rest, negative, "skew", raw, span)?;
        return Ok(Some(UtilityDecl::SkewX(deg)));
    }
    if let Some(rest) = unsigned.strip_prefix("skew-y-") {
        let deg = parse_angle_deg(rest, negative, "skew", raw, span)?;
        return Ok(Some(UtilityDecl::SkewY(deg)));
    }

    if let Some(rest) = unsigned.strip_prefix("translate-x-") {
        let value = parse_translate_value(rest, raw, span)?;
        return Ok(Some(UtilityDecl::Translate {
            axis: Axis2D::X,
            value,
            negative,
        }));
    }
    if let Some(rest) = unsigned.strip_prefix("translate-y-") {
        let value = parse_translate_value(rest, raw, span)?;
        return Ok(Some(UtilityDecl::Translate {
            axis: Axis2D::Y,
            value,
            negative,
        }));
    }
    if let Some(rest) = unsigned.strip_prefix("translate-z-") {
        let value = parse_translate_value(rest, raw, span)?;
        return Ok(Some(UtilityDecl::TranslateZ { value, negative }));
    }
    if !negative
        && let Some(rest) = raw.strip_prefix("perspective-")
    {
        let px = parse_perspective_px(rest, raw, span)?;
        return Ok(Some(UtilityDecl::Perspective(px)));
    }

    Ok(None)
}

fn parse_translate_value(
    rest: &str,
    full: &str,
    span: ByteSpan,
) -> Result<SizeValue, StyleSyntaxError> {
    let val = parse_size_value(rest, false, true, span)?;
    if matches!(
        val,
        SizeValue::Auto
            | SizeValue::Fit
            | SizeValue::Min
            | SizeValue::Max
            | SizeValue::Screen
            | SizeValue::Safe
            | SizeValue::None
            | SizeValue::Named(_)
    ) {
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid translate value `{rest}` in `{full}`"),
        ));
    }
    Ok(val)
}

fn parse_scale_factor(
    rest: &str,
    negative: bool,
    full: &str,
    span: ByteSpan,
) -> Result<f32, StyleSyntaxError> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        let val = if let Some(pct) = t.strip_suffix('%') {
            pct.parse::<f32>().ok().map(|v| v / 100.0)
        } else {
            t.parse::<f32>().ok()
        };
        if let Some(v) = val
            && v.is_finite()
        {
            return Ok(if negative { -v } else { v });
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary scale `[{inner}]` in `{full}`"),
        ));
    }
    if let Some(v) = parse_strict_non_neg_f32(rest) {
        let factor = v / 100.0;
        return Ok(if negative { -factor } else { factor });
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid scale value `{rest}` in `{full}`"),
    ))
}

fn parse_angle_deg(
    rest: &str,
    negative: bool,
    kind: &str,
    full: &str,
    span: ByteSpan,
) -> Result<f32, StyleSyntaxError> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        let deg = if let Some(n) = t.strip_suffix("deg") {
            n.parse::<f32>().ok()
        } else if let Some(n) = t.strip_suffix("turn") {
            n.parse::<f32>().ok().map(|v| v * 360.0)
        } else if let Some(n) = t.strip_suffix("grad") {
            n.parse::<f32>().ok().map(|v| v * 0.9)
        } else if let Some(n) = t.strip_suffix("rad") {
            n.parse::<f32>().ok().map(f32::to_degrees)
        } else {
            t.parse::<f32>().ok()
        };
        if let Some(d) = deg
            && d.is_finite()
        {
            return Ok(if negative { -d } else { d });
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary {kind} `[{inner}]` in `{full}`"),
        ));
    }
    if let Some(d) = parse_strict_non_neg_f32(rest) {
        return Ok(if negative { -d } else { d });
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid {kind} `{rest}` in `{full}`"),
    ))
}

fn parse_perspective_px(rest: &str, full: &str, span: ByteSpan) -> Result<f32, StyleSyntaxError> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        let px = if let Some(n) = t.strip_suffix("px") {
            parse_strict_non_neg_f32(n)
        } else if let Some(n) = t.strip_suffix("rem") {
            parse_strict_non_neg_f32(n).map(|v| v * 16.0)
        } else {
            parse_strict_non_neg_f32(t)
        };
        if let Some(d) = px
            && d.is_finite()
        {
            return Ok(d);
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary perspective `[{inner}]` in `{full}` (expected e.g. `[800px]` or `[50rem]`)"),
        ));
    }
    if let Some(d) = parse_strict_non_neg_f32(rest) {
        return Ok(d);
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid perspective `{rest}` in `{full}` (expected `dramatic`, `near`, `normal`, `midrange`, `distant`, `none`, `<px>`, or `[<len>]`)"),
    ))
}

fn parse_duration_ms(rest: &str, full: &str, span: ByteSpan) -> Result<f32, StyleSyntaxError> {
    if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let t = inner.trim();
        if let Some(ms_raw) = t.strip_suffix("ms") {
            if let Some(v) = parse_strict_non_neg_f32(ms_raw) {
                return Ok(v);
            }
        } else if let Some(s_raw) = t.strip_suffix('s')
            && let Some(v) = parse_strict_non_neg_f32(s_raw)
        {
            return Ok(v * 1000.0);
        }
        return Err(StyleSyntaxError::new(
            span,
            format!("invalid arbitrary duration `[{inner}]` in `{full}` (expected e.g. `[250ms]` or `[0.25s]`)"),
        ));
    }
    if let Some(ms) = parse_strict_non_neg_f32(rest) {
        return Ok(ms);
    }
    Err(StyleSyntaxError::new(
        span,
        format!("invalid duration `{rest}` in `{full}` (expected milliseconds)"),
    ))
}
