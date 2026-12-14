//! Synchronized rich-span visual backdrop highlighting for `nv.text_input` on Web DOM & SSR.
//!
//! - Zero overhead when `TextInput::spans` is absent (`ResourceId::NONE`) or on password inputs
//!   (`is_password_input`), which always suppress spans and emit plain `<input>`/`<textarea>`.
//! - SSR legibility: SSR never emits `color:transparent` without a mounted backdrop. Transparent
//!   foreground ink activates strictly on live `wasm32` elements once the backdrop is mounted via
//!   `[data-nv-spans-live="1"]` in a single deduplicated stylesheet rule (`WebTableSystem::resolve_style`).
//! - Zero DOM read-back (`[INV:web-no-dom-readback]`) and zero parent inline-style mutation
//!   (`[INV:web-plugin-dom-ownership]`): backdrop background, border, padding, direction, and
//!   inherited typography are derived directly from `NodeStore`, and positioning uses CSS Anchor
//!   Positioning (`anchor-name` / `position-anchor` with `inset:0` fallback) plus a zero-specificity
//!   `:where(:has(>[data-nv-spans-live="1"])){position:relative}` parent rule.
//! - IME composition safety: `compositionstart` temporarily removes `data-nv-spans-live` and hides
//!   the backdrop so native preedit text and IME underlines stay 100% visible; `compositionend` and
//!   blur restore live rich spans and re-sync value & scroll offsets.

#[cfg(target_arch = "wasm32")]
mod dom;

#[cfg(target_arch = "wasm32")]
pub(crate) use dom::SpanBackdropStore;

use core::fmt::Write as _;

use nativeview_abi::{ColorRgba, NodeId};
use nativeview_backend_web::css::layout_ext::{snap_non_neg_px, write_directional_padding_css};
use nativeview_backend_web::css::{write_font_style_css, write_px, WriteCss};
use nativeview_backend_web::html::push_text_escaped;
use nativeview_backend_web::ResolvedNodeStyle;
use nativeview_store::{Length, NodeStore, ResourceId, Rgba};
use nativeview_tables::tables::{
    BackgroundFillRes, Direction, FontStyle, Layout, TextAlign, Typography, Visual,
};
use nativeview_text_input::{
    clamp_span_to_text, is_password_input, TextInputRef, TextInputSpan, TextInputSpans,
    TextInputSpansView,
};

/// Deduplicated stylesheet key for `nv.text_input` rich-span backdrop rules.
pub const SPANS_STYLE_RULE_KEY: &str = "nv-text-input-spans";

/// Fallback monospace font stack shared by both the live input and backdrop when a span requests
/// `MONOSPACE` on an input without an explicit monospace `font-family`.
pub const SPANS_MONOSPACE_STACK: &str =
    "ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace";

/// Deduplicated CSS rules governing live rich-span inputs and their backdrop elements.
///
/// Transparent foreground ink is gated strictly on `[data-nv-spans-live="1"]` (applied only when
/// the live `wasm32` backdrop is mounted and no IME composition is active), keeping SSR and active
/// IME preedit text 100% legible.
pub const SPANS_STYLESHEET_RULES: &str = concat!(
    "[data-nv-spans-live=\"1\"]{",
    "color:transparent!important;",
    "-webkit-text-fill-color:transparent!important;",
    "background:transparent!important;",
    "caret-color:var(--nv-tis-caret,CanvasText)!important;",
    "font-kerning:none;font-variant-ligatures:none;",
    "position:relative;z-index:1}",
    "[data-nv-spans-live=\"1\"][data-nv-spans-mono=\"1\"],",
    "[data-nv-spans-backdrop=\"1\"][data-nv-spans-mono=\"1\"]{",
    "font-family:ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace!important}",
    ":where(:has(>[data-nv-spans-live=\"1\"])){position:relative}",
    "[data-nv-spans-backdrop=\"1\"]{",
    "position:absolute;inset:0;pointer-events:none;overflow:hidden;z-index:0;",
    "box-sizing:border-box;border-style:solid;border-color:transparent;margin:0;",
    "font-kerning:none;font-variant-ligatures:none;",
    "white-space:pre;overflow-wrap:normal}",
    "[data-nv-spans-backdrop=\"1\"][data-nv-spans-multiline=\"1\"]{",
    "white-space:pre-wrap;overflow-wrap:break-word}",
    "[data-nv-spans-backdrop=\"1\"][data-nv-spans-composing=\"1\"]{visibility:hidden}",
    "@supports (anchor-name:--nv-a){",
    "[data-nv-spans-backdrop=\"1\"]{",
    "inset:auto;top:anchor(top);left:anchor(left);width:anchor-size(width);height:anchor-size(height)}}",
);

/// Returns the active non-empty [`TextInputSpansView`] for `ti`, or `None` when absent, empty,
/// or suppressed because `ti` is a password input.
#[inline]
pub fn active_spans<'a>(
    store: &'a NodeStore,
    ti: TextInputRef<'a>,
) -> Option<TextInputSpansView<'a>> {
    if is_password_input(ti) || ti.value().is_empty() {
        return None;
    }
    let handle = ti.spans();
    if handle == ResourceId::NONE {
        return None;
    }
    store
        .resource::<TextInputSpans>(handle)
        .filter(|v| !v.is_empty())
}

/// Returns `true` when any span in `spans` requests the `MONOSPACE` flag.
#[inline]
pub fn has_monospace_span(spans: TextInputSpansView<'_>) -> bool {
    spans.iter().any(|s| s.flags.monospace())
}

#[inline]
fn is_safe_font_family(family: &str) -> bool {
    let trimmed = family.trim();
    !trimmed.is_empty()
        && !trimmed
            .bytes()
            .any(|b| matches!(b, b';' | b'{' | b'}' | b'<' | b'>' | b'\\' | b'\r' | b'\n'))
}

#[inline]
fn is_monospace_family(family: &str) -> bool {
    family
        .split(',')
        .map(|part| part.trim().trim_matches(|c| c == '"' || c == '\''))
        .any(|tok| {
            tok.eq_ignore_ascii_case("monospace")
                || tok.eq_ignore_ascii_case("ui-monospace")
                || tok.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"mono"))
                || tok.eq_ignore_ascii_case("menlo")
                || tok.eq_ignore_ascii_case("consolas")
                || tok.eq_ignore_ascii_case("courier")
                || tok.eq_ignore_ascii_case("courier new")
        })
}

/// Inherited typography properties resolved directly from `NodeStore` (zero DOM read-back).
#[derive(Debug, Default)]
struct InheritedTypography<'a> {
    color: Option<Rgba>,
    font_family: Option<&'a str>,
    font_size: Option<f32>,
    font_weight: Option<u16>,
    font_style: Option<FontStyle>,
    line_height: Option<Length>,
    letter_spacing: Option<f32>,
    text_align: Option<TextAlign>,
}

fn resolve_inherited_typography<'a>(store: &'a NodeStore, node: NodeId) -> InheritedTypography<'a> {
    let mut out = InheritedTypography::default();
    let mut cur = Some(node);
    for _ in 0..128 {
        let Some(nid) = cur else {
            break;
        };
        if let Some(t) = store.try_row::<Typography>(nid) {
            if out.color.is_none() && t.is_color_explicit() {
                out.color = Some(t.color());
            }
            if out.font_family.is_none() && t.is_font_family_explicit() {
                let fam = t.font_family().trim();
                if is_safe_font_family(fam) {
                    out.font_family = Some(fam);
                }
            }
            if out.font_size.is_none() && t.is_font_size_explicit() {
                out.font_size = Some(t.font_size());
            }
            if out.font_weight.is_none() && t.is_font_weight_explicit() {
                out.font_weight = Some(t.font_weight());
            }
            if out.font_style.is_none() && t.is_font_style_explicit() {
                out.font_style = Some(t.font_style());
            }
            if out.line_height.is_none() && t.is_line_height_explicit() {
                out.line_height = Some(t.line_height());
            }
            if out.letter_spacing.is_none() && t.is_letter_spacing_explicit() {
                out.letter_spacing = Some(t.letter_spacing());
            }
            if out.text_align.is_none() && t.is_text_align_explicit() {
                out.text_align = Some(t.text_align());
            }
            if out.color.is_some()
                && out.font_family.is_some()
                && out.font_size.is_some()
                && out.font_weight.is_some()
                && out.font_style.is_some()
                && out.line_height.is_some()
                && out.letter_spacing.is_some()
                && out.text_align.is_some()
            {
                break;
            }
        }
        cur = store.parent(nid);
    }
    out
}

/// Resolves the inherited explicit foreground `Typography::color` for `node` (used to keep
/// `caret-color` and backdrop default text ink visible when the live foreground control text is
/// transparent).
pub fn resolve_inherited_text_color(store: &NodeStore, node: NodeId) -> Option<Rgba> {
    let mut cur = Some(node);
    for _ in 0..128 {
        let nid = cur?;
        if let Some(typo) = store.try_row::<Typography>(nid)
            && typo.is_color_explicit()
        {
            return Some(typo.color());
        }
        cur = store.parent(nid);
    }
    None
}

#[inline]
fn write_css_rgba(c: ColorRgba, out: &mut String) {
    if c.a == 255 {
        out.push_str("rgb(");
        nativeview_abi::num::write_u64(out, u64::from(c.r));
        out.push(',');
        nativeview_abi::num::write_u64(out, u64::from(c.g));
        out.push(',');
        nativeview_abi::num::write_u64(out, u64::from(c.b));
        out.push(')');
    } else {
        out.push_str("rgba(");
        nativeview_abi::num::write_u64(out, u64::from(c.r));
        out.push(',');
        nativeview_abi::num::write_u64(out, u64::from(c.g));
        out.push(',');
        nativeview_abi::num::write_u64(out, u64::from(c.b));
        out.push(',');
        nativeview_abi::num::write_f32_fixed(out, f32::from(c.a) / 255.0, 3);
        out.push(')');
    }
}

#[inline]
fn write_length_css(len: Length, out: &mut String) {
    if len.is_points() {
        write_px(len.value(), out);
    } else if len.is_percent() {
        nativeview_abi::num::write_f32(out, len.value());
        out.push('%');
    } else {
        out.push('0');
    }
}

/// Registers the deduplicated rich-span stylesheet rules when `ti` has active spans.
pub fn resolve_spans_style(
    store: &NodeStore,
    ti: TextInputRef<'_>,
    out: &mut ResolvedNodeStyle,
) {
    if active_spans(store, ti).is_some() {
        out.push_at_rule(SPANS_STYLE_RULE_KEY, SPANS_STYLESHEET_RULES);
    }
}

/// Emits non-destructive inline CSS custom properties and CSS anchor name on `<input>`/`<textarea>`
/// when rich spans are active on a non-password field.
///
/// Never emits `color:transparent` here so SSR and pre-hydration text stay 100% legible until the
/// live `wasm32` backdrop mounts and sets `data-nv-spans-live="1"`.
pub fn write_spans_inline_css(
    store: &NodeStore,
    node: NodeId,
    ti: TextInputRef<'_>,
    out: &mut String,
) {
    if active_spans(store, ti).is_none() {
        return;
    }
    if let Some(ink) = resolve_inherited_text_color(store, node) {
        out.push_str("--nv-tis-caret:");
        write_css_rgba(ColorRgba::from(ink), out);
        out.push(';');
    } else {
        out.push_str("--nv-tis-caret:CanvasText;");
    }
    let _ = write!(
        out,
        "anchor-name:--nv-tis-{}-{};",
        node.index(),
        node.generation()
    );
}

/// Returns `true` when `node` should activate `data-nv-spans-mono="1"` on both the live input and
/// its backdrop to guarantee 1:1 glyph advance alignment for monospace spans.
pub fn needs_shared_monospace_metrics(
    store: &NodeStore,
    node: NodeId,
    spans: TextInputSpansView<'_>,
) -> bool {
    if !has_monospace_span(spans) {
        return false;
    }
    let typo = resolve_inherited_typography(store, node);
    !typo.font_family.is_some_and(is_monospace_family)
}

/// Derives the complete inline CSS for the rich-span backdrop `<div>` strictly from `NodeStore`
/// (`Visual`, `Layout`, and inherited `Typography`) with zero DOM read-back, preserving the
/// input's own `nv_style` background, padding, border geometry, and typography.
pub fn write_backdrop_node_css(
    store: &NodeStore,
    node: NodeId,
    spans: TextInputSpansView<'_>,
    out: &mut String,
) {
    let _ = write!(
        out,
        "position-anchor:--nv-tis-{}-{};",
        node.index(),
        node.generation()
    );

    // 1. Visual: preserve the input's own `nv_style` background, border width, and border radius.
    if let Some(v) = store.try_row::<Visual>(node) {
        if !v.background_fill().is_none()
            && let Some(fill) = store.resource::<BackgroundFillRes>(v.background_fill())
        {
            out.push_str("background:");
            fill.write_css(out);
            out.push(';');
        } else if v.background() != Rgba::TRANSPARENT {
            out.push_str("background:");
            ColorRgba::from(v.background()).write_css(out);
            out.push(';');
        }
        if v.border_width() > 0.0 {
            out.push_str("border-width:");
            write_px(v.border_width(), out);
            out.push(';');
        } else {
            out.push_str("border-width:0;");
        }
        if v.border_radius() > 0.0 {
            out.push_str("border-radius:");
            write_px(v.border_radius(), out);
            out.push(';');
        }
    } else {
        out.push_str("border-width:0;");
    }

    // 2. Layout: padding + writing direction.
    if let Some(l) = store.try_row::<Layout>(node) {
        match l.direction() {
            Direction::Inherit => {}
            Direction::Ltr => out.push_str("direction:ltr;--nv-rtl:0;"),
            Direction::Rtl => out.push_str("direction:rtl;--nv-rtl:1;"),
        }
        let emit_pad = |prop: &str, len: Length, dst: &mut String| {
            if !len.is_auto() && len.value() != 0.0 {
                dst.push_str(prop);
                write_length_css(len, dst);
                dst.push(';');
            }
        };
        emit_pad("padding-top:", l.padding_top(), out);
        emit_pad("padding-bottom:", l.padding_bottom(), out);
        let ex_l = snap_non_neg_px(l.padding_phys_left());
        let ex_r = snap_non_neg_px(l.padding_phys_right());
        if ex_l > 0.0 || ex_r > 0.0 {
            write_directional_padding_css(
                l.direction(),
                l.padding_inline_logical(),
                l.padding_left(),
                l.padding_right(),
                ex_l,
                ex_r,
                out,
            );
        } else if l.padding_inline_logical() {
            emit_pad("padding-inline-start:", l.padding_left(), out);
            emit_pad("padding-inline-end:", l.padding_right(), out);
        } else {
            emit_pad("padding-left:", l.padding_left(), out);
            emit_pad("padding-right:", l.padding_right(), out);
        }
    }

    // 3. Inherited Typography from `NodeStore`.
    let typo = resolve_inherited_typography(store, node);
    if let Some(ink) = typo.color {
        out.push_str("color:");
        write_css_rgba(ColorRgba::from(ink), out);
        out.push(';');
    } else {
        out.push_str("color:CanvasText;");
    }
    if let Some(fam) = typo.font_family {
        out.push_str("font-family:");
        out.push_str(fam);
        out.push(';');
        if is_monospace_family(fam) {
            // Keep monospace spans on the exact same monospace face as the input (zero drift).
            out.push_str("--nv-tis-mono:inherit;");
        }
    }
    if has_monospace_span(spans) && !typo.font_family.is_some_and(is_monospace_family) {
        out.push_str("--nv-tis-mono:inherit;");
    }
    if let Some(size) = typo.font_size {
        out.push_str("font-size:");
        write_px(size, out);
        out.push(';');
    }
    if let Some(weight) = typo.font_weight {
        let _ = write!(out, "font-weight:{weight};");
    }
    if let Some(style) = typo.font_style {
        write_font_style_css(style, out);
    }
    if let Some(lh) = typo.line_height {
        out.push_str("line-height:");
        if lh.is_auto() {
            out.push_str("normal");
        } else if lh.is_points() {
            write_px(lh.value(), out);
        } else {
            nativeview_abi::num::write_f32(out, lh.value() / 100.0);
        }
        out.push(';');
    }
    if let Some(ls) = typo.letter_spacing {
        out.push_str("letter-spacing:");
        write_px(ls, out);
        out.push(';');
    }
    if let Some(align) = typo.text_align {
        out.push_str("text-align:");
        out.push_str(match align {
            TextAlign::Start => "start",
            TextAlign::End => "end",
            TextAlign::Left => "left",
            TextAlign::Right => "right",
            TextAlign::Center => "center",
            TextAlign::Justify => "justify",
        });
        out.push(';');
    }
}

fn write_span_css(span: TextInputSpan, out: &mut String) {
    if let Some(fg) = span.color() {
        out.push_str("color:");
        write_css_rgba(fg, out);
        out.push(';');
    }
    if let Some(bg) = span.background() {
        out.push_str("background-color:");
        write_css_rgba(bg, out);
        out.push_str(";border-radius:3px;");
    }
    if span.font_weight > 0 {
        let _ = write!(out, "font-weight:{};", span.font_weight);
    }
    if span.flags.italic() {
        out.push_str("font-style:italic;");
    }
    if span.flags.monospace() {
        out.push_str("font-family:var(--nv-tis-mono,");
        out.push_str(SPANS_MONOSPACE_STACK);
        out.push_str(");");
    }
    match (span.flags.underline(), span.flags.strikethrough()) {
        (true, true) => out.push_str("text-decoration:underline line-through;"),
        (true, false) => out.push_str("text-decoration:underline;"),
        (false, true) => out.push_str("text-decoration:line-through;"),
        (false, false) => {}
    }
}

/// Renders HTML-escaped rich-span markup for the synchronized `inert` backdrop `<div>`.
///
/// Every text slice passes through [`push_text_escaped`], guaranteeing zero HTML/XSS injection
/// for `<script>`, `&`, `"`, and malformed UTF-8 offsets (clamped via [`clamp_span_to_text`]).
pub fn render_spans_backdrop_html(
    text: &str,
    spans: TextInputSpansView<'_>,
    multiline: bool,
    out: &mut String,
) {
    let mut cursor = 0usize;
    for span in spans.iter() {
        let Some((s, e)) = clamp_span_to_text(span, text) else {
            continue;
        };
        if s < cursor {
            continue;
        }
        if s > cursor {
            push_text_escaped(&text[cursor..s], out);
        }
        if span.has_style() {
            out.push_str("<span style=\"");
            write_span_css(span, out);
            out.push_str("\">");
            push_text_escaped(&text[s..e], out);
            out.push_str("</span>");
        } else {
            push_text_escaped(&text[s..e], out);
        }
        cursor = e;
    }
    if cursor < text.len() {
        push_text_escaped(&text[cursor..], out);
    }
    if multiline && text.ends_with('\n') {
        out.push_str("&#8203;");
    }
}
