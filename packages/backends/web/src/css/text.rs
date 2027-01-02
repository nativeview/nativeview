//! Text declaration writers shared by the stylesheet, patch and inline paths: `font-style`,
//! `text-transform`, `text-decoration-*`, `text-underline-offset`, `user-select`, the line clamp with its
//! `text-overflow`, OpenType settings (`font-variation-settings` / `font-feature-settings`),
//! superscript / subscript (`vertical-align`), CSS strings, and the `font-family` guard.

use core::num::NonZeroU16;

use nativeview_abi::num::{format_f64, write_u64};
use nativeview_abi::ColorRgba;
use nativeview_store::{Length, NodeStore, ResourceId};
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

/// Emits CSS `line-height`. A percentage is a factor of the font size. An impossible height
/// (negative, not finite) writes nothing, so the one below it stays, as on native hosts.
pub(crate) fn write_line_height_css(height: Length, out: &mut String) {
    let value = height.value();
    if !height.is_auto() && (!value.is_finite() || value < 0.0) {
        return;
    }
    out.push_str("line-height:");
    if height.is_auto() {
        out.push_str("normal");
    } else if height.is_percent() {
        super::write_compact_num(value / 100.0, out);
    } else {
        super::write_px(value, out);
    }
    out.push(';');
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
///
/// How lines look is inherited on native hosts, but not in CSS. So color, style and thickness travel
/// in custom properties, which inherit by themselves, and only an element with a line reads them.
/// `inherit` on every element would do the same, but then the browser can no longer share the styles
/// of equal elements, which makes scrolling several times as expensive.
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
    out.push_str(concat!(
        ";text-decoration-color:var(--nv-tdc,currentcolor);text-decoration-style:var(--nv-tds,solid);",
        "text-decoration-thickness:var(--nv-tdt,auto);",
    ));
}

/// Emits the `text-decoration-style` (`solid|double|dotted|dashed|wavy`) of the lines in the element.
#[inline]
pub fn write_text_decoration_style_css(style: TextDecorationStyle, out: &mut String) {
    out.push_str("--nv-tds:");
    out.push_str(style.keyword());
    out.push(';');
}

/// Emits the `text-decoration-color` of the lines in the element (`None` = the color of the text
/// that has the line).
pub fn write_text_decoration_color_css(color: Option<ColorRgba>, out: &mut String) {
    out.push_str("--nv-tdc:");
    match color {
        Some(color) => color.write_css(out),
        None => out.push_str("currentcolor"),
    }
    out.push(';');
}

/// Emits the `text-decoration-thickness` of the lines in the element.
pub fn write_text_decoration_thickness_css(thickness: Length, out: &mut String) {
    let valid = TextDecoration::thickness_points(thickness, 1.0).is_some();
    write_decoration_length("--nv-tdt:", thickness, valid, out);
}

/// Emits CSS `text-underline-offset`, and with it whether the line has gaps at the letters it meets.
///
/// Gaps keep a line clear of descenders. A line with a negative offset crosses every letter, so with
/// gaps nothing of it would be left, and native hosts draw it behind the letters.
pub fn write_text_underline_offset_css(offset: Length, out: &mut String) {
    let points = TextDecoration::underline_offset_points(offset, 1.0);
    write_decoration_length("text-underline-offset:", offset, points.is_some(), out);
    let crosses = points.is_some_and(|p| p < 0.0);
    out.push_str(if crosses { "text-decoration-skip-ink:none;" } else { "text-decoration-skip-ink:auto;" });
}

/// What native hosts take for `auto` (a unit that text has no size for) is `auto` here too.
fn write_decoration_length(property: &str, length: Length, valid: bool, out: &mut String) {
    out.push_str(property);
    super::write_compact_length(if valid { length } else { Length::AUTO }, out);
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

/// Emits the line clamp `max_lines` in `form`, without the `display` it needs
/// ([`LineClamp::display`]).
///
/// One `nowrap` line clips with standard `text-overflow` (`-webkit-line-clamp: 1` with `nowrap`
/// breaks in Chromium). A custom token is written after an `ellipsis` fallback: browsers without
/// `text-overflow: <string>` drop the declaration they cannot parse and keep the ellipsis.
/// Wrapping text clamps with `-webkit-line-clamp`, which always draws an ellipsis, so there a
/// token falls back to the ellipsis; `clip` instead caps the height at `max_lines` line heights
/// (`lh`).
pub(crate) fn write_line_clamp_css(
    max_lines: NonZeroU16,
    form: LineClamp,
    overflow: TextOverflow,
    token: &str,
    out: &mut String,
) {
    out.push_str("overflow:hidden;");
    if form == LineClamp::Height {
        write_lines_max_height(max_lines, out);
    }
    write_clamp_mark_css(max_lines, form, overflow, token, out);
}

/// The part of [`write_line_clamp_css`] besides `overflow` and `max-height`.
pub(crate) fn write_clamp_mark_css(
    max_lines: NonZeroU16,
    form: LineClamp,
    overflow: TextOverflow,
    token: &str,
    out: &mut String,
) {
    match form {
        LineClamp::OneLine => write_text_overflow_css(overflow, token, out),
        LineClamp::Height => {}
        LineClamp::Ellipsis => {
            out.push_str("-webkit-box-orient:vertical;-webkit-line-clamp:");
            write_u64(out, u64::from(max_lines.get()));
            out.push(';');
        }
    }
}

pub(crate) fn write_lines_max_height(max_lines: NonZeroU16, out: &mut String) {
    out.push_str("max-height:");
    write_u64(out, u64::from(max_lines.get()));
    out.push_str("lh;");
}

/// The three ways [`write_line_clamp_css`] cuts text.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineClamp {
    /// `text-overflow` of one line that does not wrap.
    OneLine,
    /// A `max-height` in lines.
    Height,
    /// `-webkit-line-clamp`.
    Ellipsis,
}

impl LineClamp {
    pub(crate) fn of(max_lines: NonZeroU16, nowrap: bool, overflow: TextOverflow, token: &str) -> Self {
        if max_lines.get() == 1 && nowrap {
            Self::OneLine
        } else if overflow == TextOverflow::Clip || (overflow == TextOverflow::Token && token.is_empty()) {
            Self::Height
        } else {
            Self::Ellipsis
        }
    }

    /// The declaration a node needs for the clamp, unless it is hidden.
    pub(crate) const fn display(self) -> &'static str {
        match self {
            Self::Ellipsis => "display:-webkit-box;",
            Self::OneLine | Self::Height => "display:block;",
        }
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
pub fn write_font_family_css(raw: &str, out: &mut String) {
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
}

/// The size of a superscript or subscript that has none of its own.
pub(crate) fn write_script_font_size_css(out: &mut String) {
    out.push_str("font-size:");
    super::write_compact_num(VerticalAlign::SCRIPT_FONT_SCALE, out);
    out.push_str("em;");
}
