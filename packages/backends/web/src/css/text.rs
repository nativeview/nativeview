//! Text declaration writers shared by the stylesheet, patch and inline paths: `font-style`,
//! `text-transform`, `text-decoration-line`, `user-select`, the line clamp with its
//! `text-overflow`, OpenType settings (`font-variation-settings` / `font-feature-settings`),
//! superscript / subscript (`vertical-align`), CSS strings, and the `font-family` guard.

use core::num::NonZeroU16;

use nativeview_abi::num::{format_f64, write_u64};
use nativeview_store::{NodeStore, ResourceId};
use nativeview_tables::font_settings::{
    Axes, Features, FontSetting, FontSettingKind, FontSettings, FontSettingsView,
};
use nativeview_tables::tables::{
    FontStyle, TextDecoration, TextDecorationStyle, TextOverflow, TextWrap, UserSelect,
    VerticalAlign,
};

use super::{Keyword, WriteCss};

/// Emits CSS `font-style` declaration for `style`.
#[inline]
pub fn write_font_style_css(style: FontStyle, out: &mut String) {
    out.push_str(match style {
        FontStyle::Normal => "font-style:normal;",
        FontStyle::Italic => "font-style:italic;",
        FontStyle::Oblique => "font-style:oblique;",
    });
}

/// Emits CSS `text-transform` declaration for `transform`.
#[inline]
pub fn write_text_transform_css(transform: nativeview_tables::tables::TextTransform, out: &mut String) {
    use nativeview_tables::tables::TextTransform;
    out.push_str(match transform {
        TextTransform::None => "text-transform:none;",
        TextTransform::Uppercase => "text-transform:uppercase;",
        TextTransform::Lowercase => "text-transform:lowercase;",
        TextTransform::Capitalize => "text-transform:capitalize;",
    });
}

/// Emits CSS `text-wrap` declaration (`wrap|nowrap|balance|pretty`).
#[inline]
pub fn write_text_wrap_css(wrap: TextWrap, out: &mut String) {
    out.push_str(match wrap {
        TextWrap::Wrap => "text-wrap:wrap;",
        TextWrap::NoWrap => "text-wrap:nowrap;",
        TextWrap::Balance => "text-wrap:balance;",
        TextWrap::Pretty => "text-wrap:pretty;",
    });
}

/// Emits CSS `text-decoration-line` declaration for `deco` (`none` when empty so `:hover` /
/// responsive patches can clear a base underline or strikethrough).
#[inline]
pub fn write_text_decoration_css(deco: TextDecoration, out: &mut String) {
    if deco.is_empty() {
        out.push_str("text-decoration-line:none;");
        return;
    }
    out.push_str("text-decoration-line:");
    let mut first = true;
    for (flag, kw) in [
        (TextDecoration::UNDERLINE, "underline"),
        (TextDecoration::OVERLINE, "overline"),
        (TextDecoration::LINE_THROUGH, "line-through"),
    ] {
        if deco.contains(flag) {
            if !first {
                out.push(' ');
            }
            out.push_str(kw);
            first = false;
        }
    }
    out.push(';');
}

/// Emits CSS `text-decoration-style` declaration (`solid|double|dotted|dashed|wavy`).
#[inline]
pub fn write_text_decoration_style_css(style: TextDecorationStyle, out: &mut String) {
    out.push_str("text-decoration-style:");
    out.push_str(style.keyword());
    out.push(';');
}

/// Appends standard and `-webkit-` `user-select` CSS declarations for `mode` into `out`.
pub fn write_user_select_css(mode: UserSelect, out: &mut String) {
    let kw = mode.keyword();
    out.push_str("user-select:");
    out.push_str(kw);
    out.push_str(";-webkit-user-select:");
    out.push_str(kw);
    out.push(';');
}

/// A CSS `<string>`: quotes, backslashes and control characters escaped (`\a ` = newline).
pub(crate) fn write_css_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let v = c as usize;
                out.push('\\');
                if v >= 16 {
                    out.push(char::from(HEX[v >> 4]));
                }
                out.push(char::from(HEX[v & 15]));
                out.push(' ');
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Emits the line clamp `max_lines` and its `text-overflow` mark.
///
/// One `nowrap` line clips with standard `text-overflow` (`-webkit-line-clamp: 1` with `nowrap`
/// breaks in Chromium). A custom token is written after an `ellipsis` fallback: browsers without
/// `text-overflow: <string>` drop the declaration they cannot parse and keep the ellipsis. Wrapping text clamps with `-webkit-line-clamp`, which always draws an ellipsis, so
/// there a token falls back to the ellipsis; `clip` instead caps the height at `max_lines`
/// line heights (`lh`).
pub(crate) fn write_line_clamp_css(
    max_lines: NonZeroU16,
    nowrap: bool,
    overflow: TextOverflow,
    token: &str,
    out: &mut String,
) {
    if max_lines.get() == 1 && nowrap {
        out.push_str("display:block;overflow:hidden;");
        write_text_overflow_css(overflow, token, out);
    } else if overflow == TextOverflow::Clip || (overflow == TextOverflow::Token && token.is_empty()) {
        out.push_str("display:block;overflow:hidden;max-height:");
        write_u64(out, u64::from(max_lines.get()));
        out.push_str("lh;");
    } else {
        out.push_str("display:-webkit-box;-webkit-box-orient:vertical;overflow:hidden;-webkit-line-clamp:");
        write_u64(out, u64::from(max_lines.get()));
        out.push(';');
    }
}

/// Emits `text-overflow` for `overflow` (a token after its `ellipsis` fallback; an empty token
/// clips).
pub(crate) fn write_text_overflow_css(overflow: TextOverflow, token: &str, out: &mut String) {
    match overflow {
        TextOverflow::Ellipsis => out.push_str("text-overflow:ellipsis;"),
        TextOverflow::Token if !token.is_empty() => {
            out.push_str("text-overflow:ellipsis;text-overflow:");
            write_css_string(token, out);
            out.push(';');
        }
        TextOverflow::Clip | TextOverflow::Token => out.push_str("text-overflow:clip;"),
    }
}

/// Emits `font-family:<list>;` (or `font-family:initial;` when empty), rejecting unsafe CSS.
#[inline]
pub(crate) fn write_font_family_css(raw: &str, out: &mut String) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        out.push_str("font-family:initial;");
    } else if is_safe_font_family(trimmed) {
        out.push_str("font-family:");
        out.push_str(trimmed);
        out.push(';');
    }
}

/// Validates a CSS `font-family` list against CSS injection, comments, unbalanced quotes, and
/// `<style>` breakout characters.
#[inline]
pub(crate) fn is_safe_font_family(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return false;
    }
    if trimmed.bytes().any(|b| {
        b < 0x20
            || b == 0x7F
            || matches!(
                b,
                b';' | b'{' | b'}' | b'<' | b'>' | b'\\' | b'@' | b'(' | b')' | b'/' | b'*'
            )
    }) {
        return false;
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            return false;
        }
        let bytes = p.as_bytes();
        if bytes[0] == b'"' || bytes[0] == b'\'' {
            let q = bytes[0];
            if bytes.len() < 3 || bytes[bytes.len() - 1] != q {
                return false;
            }
            let inner = &p[1..p.len() - 1];
            if inner.trim().is_empty() || inner.contains('"') || inner.contains('\'') {
                return false;
            }
        } else {
            if p.contains('"') || p.contains('\'') {
                return false;
            }
            for tok in p.split_ascii_whitespace() {
                if !tok
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// CSS spelling of one OpenType setting value kind (the token after the quoted tag).
pub trait FontSettingCss: FontSettingKind {
    /// Appends the CSS value of `value`.
    fn write_value(value: Self::Value, out: &mut String);
}

impl FontSettingCss for Axes {
    fn write_value(value: f32, out: &mut String) {
        let mut buf = [0u8; 24];
        out.push_str(format_f64(&mut buf, f64::from(value)));
    }
}

impl FontSettingCss for Features {
    fn write_value(value: u32, out: &mut String) {
        write_u64(out, u64::from(value));
    }
}

/// Writes settings as a CSS `font-variation-settings` / `font-feature-settings` value (`normal`
/// when empty), escaping `\` and `"` inside quoted tags per CSS Syntax Level 3. Non-canonical
/// values are skipped.
pub fn write_font_settings<K: FontSettingCss>(
    settings: impl IntoIterator<Item = FontSetting<K::Value>>,
    out: &mut String,
) {
    let mut wrote = false;
    for s in settings {
        let Some(value) = K::canonical(s.value) else { continue };
        if wrote {
            out.push_str(", ");
        }
        wrote = true;
        out.push('"');
        for &b in &s.tag.bytes() {
            match b {
                b'\\' => out.push_str("\\\\"),
                b'"' => out.push_str("\\\""),
                _ => out.push(b as char),
            }
        }
        out.push_str("\" ");
        K::write_value(value, out);
    }
    if !wrote {
        out.push_str("normal");
    }
}

impl<K: FontSettingCss> WriteCss for FontSettings<K> {
    fn write_css(&self, out: &mut String) {
        write_font_settings::<K>(self.as_slice().iter().copied(), out);
    }
}

impl<K: FontSettingCss> WriteCss for FontSettingsView<'_, K> {
    fn write_css(&self, out: &mut String) {
        write_font_settings::<K>(self.iter(), out);
    }
}

/// Emits `prop:<settings>;` for the OpenType settings resource `id` (`normal` when `id` is none or
/// unknown): `font-variation-settings` for axes, `font-feature-settings` for features.
pub(crate) fn write_font_settings_css<K: FontSettingCss>(
    prop: &str,
    id: ResourceId,
    store: Option<&NodeStore>,
    out: &mut String,
) {
    out.push_str(prop);
    out.push(':');
    match store.filter(|_| !id.is_none()).and_then(|s| s.resource::<FontSettings<K>>(id)) {
        Some(view) => view.write_css(out),
        None => out.push_str("normal"),
    }
    out.push(';');
}

/// Emits the `vertical-align` of a node. `super` / `sub` mirror core's resolution exactly: an
/// inherited size shrinks to `SCRIPT_FONT_SCALE em`, and the baseline moves by a fraction of the
/// parent size, written in the node's own `em` when its size is the scaled one, else in `px` from
/// `parent_font_size`.
pub(crate) fn write_vertical_align_css(
    align: VerticalAlign,
    font_size_explicit: bool,
    parent_font_size: Option<f32>,
    out: &mut String,
) {
    out.push_str("vertical-align:");
    if !align.is_script() {
        out.push_str(match align {
            VerticalAlign::Top => "top",
            VerticalAlign::Middle => "middle",
            VerticalAlign::Bottom => "bottom",
            VerticalAlign::TextTop => "text-top",
            VerticalAlign::TextBottom => "text-bottom",
            _ => "baseline",
        });
        out.push(';');
        return;
    }
    let unit_shift = align.baseline_shift(1.0);
    match (font_size_explicit, parent_font_size) {
        (true, Some(parent)) => crate::css::write_px(unit_shift * parent, out),
        _ => {
            super::write_compact_num(unit_shift / VerticalAlign::SCRIPT_FONT_SCALE, out);
            out.push_str("em");
        }
    }
    out.push(';');
    if !font_size_explicit {
        out.push_str("font-size:");
        super::write_compact_num(VerticalAlign::SCRIPT_FONT_SCALE, out);
        out.push_str("em;");
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_patch_typography_css(
    tw: &[nativeview_store::Word],
    tm: &[u32],
    text_sem: Option<nativeview_store::SemanticColorSlot>,
    font_family_id: Option<nativeview_store::ResourceId>,
    fv_id: Option<nativeview_store::ResourceId>,
    ff_id: Option<nativeview_store::ResourceId>,
    list_marker_id: Option<nativeview_store::ResourceId>,
    text_overflow_token_id: Option<nativeview_store::ResourceId>,
    node_id: Option<nativeview_store::NodeId>,
    store: Option<&NodeStore>,
    out: &mut String,
) {
    use crate::css::tokens::write_semantic_color_var;
    use crate::css::{Keyword, WriteCss};
    use nativeview_abi::num::write_u64;
    use nativeview_abi::ColorRgba;
    use nativeview_tables::font_settings::{Axes, Features};
    use nativeview_tables::tables::{resolve_inherited_text_overflow_ids, TextOverflow, Typography};

    if let Some(slot) = text_sem {
        out.push_str("color:");
        let _ = write_semantic_color_var(slot, out);
        out.push(';');
    } else if nativeview_store::prop_written(tm, Typography::COLOR) {
        out.push_str("color:");
        ColorRgba::from(Typography::COLOR.get(tw)).write_css(out);
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_SIZE) {
        out.push_str("font-size:");
        crate::css::write_px(super::canonical_f32(Typography::FONT_SIZE.get(tw)).max(1.0), out);
        out.push(';');
    }
    if let Some(id) = font_family_id {
        let family = store.map_or("", |s| s.text_res(id));
        write_font_family_css(family, out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_ALIGN) {
        out.push_str("text-align:");
        out.push_str(Typography::TEXT_ALIGN.get(tw).keyword());
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_WEIGHT) {
        out.push_str("font-weight:");
        write_u64(out, u64::from(Typography::FONT_WEIGHT.get(tw).clamp(1, 1000)));
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::FONT_STYLE) {
        write_font_style_css(Typography::FONT_STYLE.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::LETTER_SPACING) {
        out.push_str("letter-spacing:");
        crate::css::write_px(super::canonical_f32(Typography::LETTER_SPACING.get(tw)), out);
        out.push(';');
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_DECORATION) {
        write_text_decoration_css(Typography::TEXT_DECORATION.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_DECORATION_STYLE) {
        write_text_decoration_style_css(Typography::TEXT_DECORATION_STYLE.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_TRANSFORM) {
        write_text_transform_css(Typography::TEXT_TRANSFORM.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_WRAP) {
        write_text_wrap_css(Typography::TEXT_WRAP.get(tw), out);
    }
    if nativeview_store::prop_written(tm, Typography::TEXT_OVERFLOW)
        || text_overflow_token_id.is_some()
    {
        let mode = if nativeview_store::prop_written(tm, Typography::TEXT_OVERFLOW) {
            Typography::TEXT_OVERFLOW.get(tw)
        } else {
            TextOverflow::Token
        };
        let token_id = text_overflow_token_id.unwrap_or_else(|| {
            match (store, node_id) {
                (Some(s), Some(id)) => resolve_inherited_text_overflow_ids(s, id).1,
                _ => nativeview_store::ResourceId::NONE,
            }
        });
        let token = store.map_or("", |s| s.text_res(token_id));
        write_text_overflow_css(mode, token, out);
    }
    if nativeview_store::prop_written(tm, Typography::USER_SELECT) {
        write_user_select_css(Typography::USER_SELECT.get(tw), out);
    }
    if nativeview_tables::usage::list_style_used() {
        crate::css::list::write_patch_list_css(tw, tm, list_marker_id, store, out);
    }
    if nativeview_tables::usage::font_settings_used() {
        if let Some(id) = fv_id {
            write_font_settings_css::<Axes>("font-variation-settings", id, store, out);
        }
        if let Some(id) = ff_id {
            write_font_settings_css::<Features>("font-feature-settings", id, store, out);
        }
    }
    if nativeview_store::prop_written(tm, Typography::VERTICAL_ALIGN) {
        let size_explicit = nativeview_store::prop_written(tm, Typography::FONT_SIZE);
        write_vertical_align_css(Typography::VERTICAL_ALIGN.get(tw), size_explicit, None, out);
    }
}
