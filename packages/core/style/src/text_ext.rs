//! The less common inherited typography on [`TypedStyle`], kept out of line: list markers
//! (`list-style-type`, `list-style-position`, `::marker { content }`, `::marker { color }`), the
//! line clamp (`line-clamp`) and the mark at its cut (`text-overflow`), superscript / subscript
//! (`vertical-align`), how decoration lines look (`text-decoration-*`, `text-underline-offset`)
//! and OpenType features (`font-feature-settings`, `font-variant-numeric`). All are inherited
//! `Typography` fields, so setting them on a container styles every text inside it.

use crate::origins;
use std::borrow::Cow;
use std::num::NonZeroU16;

use nativeview_abi::ColorRgba;
use nativeview_store::{Length, NodeId, Rgba, TextRes, Transaction};
use nativeview_tables::font_settings::FontFeatures;
use nativeview_tables::tables::{
    ListStylePosition, ListStyleType, TextDecorationStyle, TextOverflow, TextWrap, Typography,
    VerticalAlign,
};

use crate::payload::{StyleWordSink, TxTableSink};
use crate::TypedStyle;

/// The out-of-line typography of a [`TypedStyle`]; `None` fields are left untouched.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextExt {
    /// Counter style (`list-style-type`).
    pub list_kind: Option<ListStyleType>,
    /// Marker placement (`list-style-position`).
    pub list_position: Option<ListStylePosition>,
    /// Marker template; `{n}` is the item's counter (`::marker { content }`).
    pub marker: Option<Cow<'static, str>>,
    /// Marker color (`::marker { color }`).
    pub marker_color: Option<ColorRgba>,
    /// Line clamp (`line-clamp`; `Some(None)` = unlimited).
    pub max_lines: Option<Option<NonZeroU16>>,
    /// Mark at the line clamp's cut (`text-overflow`).
    pub text_overflow: Option<TextOverflow>,
    /// String drawn at the cut by [`TextOverflow::Token`] (`text-overflow: "<string>"`).
    pub text_overflow_token: Option<Cow<'static, str>>,
    /// Inline alignment; `Super` / `Sub` raise or lower the text and shrink an inherited size.
    pub vertical_align: Option<VerticalAlign>,
    /// Decoration line stroke pattern (`text-decoration-style`).
    pub text_decoration_style: Option<TextDecorationStyle>,
    /// Color of decoration lines (`text-decoration-color`; `Some(None)` = the color of the text).
    pub text_decoration_color: Option<Option<ColorRgba>>,
    /// Thickness of decoration lines (`text-decoration-thickness`).
    pub text_decoration_thickness: Option<Length>,
    /// Distance from the baseline to the underline (`text-underline-offset`).
    pub text_underline_offset: Option<Length>,
    /// Line-wrapping algorithm (`text-wrap: wrap | nowrap | balance | pretty`).
    pub text_wrap: Option<TextWrap>,
    /// OpenType feature list (`font-feature-settings`; an empty list resets to `normal`).
    pub font_features: Option<FontFeatures>,
}

/// Every patchable `TextExt` field as `(field, setter, clearer, Typography prop, conversion)`: one
/// list drives merge, apply, clear and patch packing, so no step can miss a field.
macro_rules! text_ext_fields {
    ($m:ident) => {
        $m!(list_kind, list_style_type, clear_list_style_type, LIST_STYLE_TYPE, |v| v);
        $m!(list_position, list_style_position, clear_list_style_position, LIST_STYLE_POSITION, |v| v);
        $m!(marker_color, marker_color, clear_marker_color, MARKER_COLOR, |v| Some(Rgba::from(v)));
        $m!(max_lines, max_lines, clear_max_lines, MAX_LINES, |v| v);
        $m!(text_overflow, text_overflow, clear_text_overflow, TEXT_OVERFLOW, |v| v);
        $m!(vertical_align, vertical_align, clear_vertical_align, VERTICAL_ALIGN, |v| v);
        $m!(text_decoration_style, text_decoration_style, clear_text_decoration_style, TEXT_DECORATION_STYLE, |v| v);
        $m!(text_decoration_color, text_decoration_color, clear_text_decoration_color, TEXT_DECORATION_COLOR, |v| v.map(Rgba::from));
        $m!(text_decoration_thickness, text_decoration_thickness, clear_text_decoration_thickness, TEXT_DECORATION_THICKNESS, |v| v);
        $m!(text_underline_offset, text_underline_offset, clear_text_underline_offset, TEXT_UNDERLINE_OFFSET, |v| v);
        $m!(text_wrap, text_wrap, clear_text_wrap, TEXT_WRAP, |v| v);
    };
}

/// The resource fields, interned on apply (they never travel in packed row patches).
macro_rules! text_ext_resources {
    ($m:ident) => {
        $m!(font_features, font_features, clear_font_features);
    };
}

/// The `TextRes` resource fields, interned on apply (they travel as `Res<TextRes>` in patches).
macro_rules! text_ext_text_resources {
    ($m:ident) => {
        $m!(marker, list_marker, list_marker_with, clear_list_marker);
        $m!(text_overflow_token, text_overflow_token, text_overflow_token_with, clear_text_overflow_token);
    };
}

/// Writes every scalar [`TextExt`] field that differs from `prev` into `sink`.
#[inline]
pub(crate) fn lower_text_ext_scalars(
    ext: &TextExt,
    prev: Option<&TextExt>,
    sink: &mut impl StyleWordSink<Typography>,
) {
    macro_rules! lower {
        ($f:ident, $set:ident, $clear:ident, $prop:ident, |$v:ident| $value:expr) => {
            if let Some($v) = ext.$f.filter(|_| prev.is_none_or(|p| p.$f != ext.$f)) {
                sink.set(Typography::$prop, $value);
            }
        };
    }
    text_ext_fields!(lower);
}

impl TextExt {
    fn merge_from(&mut self, other: &Self) {
        macro_rules! merge {
            ($f:ident, $($rest:tt)*) => {
                if let Some(ref v) = other.$f { self.$f = Some(v.clone()); }
            };
        }
        text_ext_fields!(merge);
        text_ext_text_resources!(merge);
        text_ext_resources!(merge);
    }
}

#[origins(writes)]
impl TypedStyle {
    fn text_ext_mut(&mut self) -> &mut TextExt {
        self.extra_mut().text_ext.get_or_insert_with(Box::default)
    }

    /// Sets the marker counter style of list items (`list-style-type`).
    pub fn list_style_type(mut self, kind: ListStyleType) -> Self {
        nativeview_tables::usage::LIST_STYLE.mark();
        self.text_ext_mut().list_kind = Some(kind);
        self
    }

    /// Sets where list item markers sit (`list-style-position`).
    pub fn list_style_position(mut self, position: ListStylePosition) -> Self {
        nativeview_tables::usage::LIST_STYLE.mark();
        self.text_ext_mut().list_position = Some(position);
        self
    }

    /// Sets a marker template (`::marker { content }`), e.g. `"Step {n}: "`: `{n}` becomes the
    /// item's counter in the list style type (`decimal` for `none`), the rest is literal. An empty
    /// template restores the default marker.
    pub fn list_marker(mut self, template: impl Into<Cow<'static, str>>) -> Self {
        nativeview_tables::usage::LIST_STYLE.mark();
        self.text_ext_mut().marker = Some(template.into());
        self
    }

    /// Sets the marker color (`::marker { color }`).
    pub fn marker_color(mut self, color: ColorRgba) -> Self {
        nativeview_tables::usage::LIST_STYLE.mark();
        self.text_ext_mut().marker_color = Some(color);
        self
    }

    /// Clamps text to at most `lines` lines (`line-clamp`; `0` = unlimited). The cut is marked
    /// by [`Self::text_overflow`].
    pub fn max_lines(mut self, lines: u16) -> Self {
        self.text_ext_mut().max_lines = Some(NonZeroU16::new(lines));
        self
    }

    /// Sets what marks the cut where [`Self::max_lines`] truncates text (`text-overflow`):
    /// [`TextOverflow::Ellipsis`] (default) or [`TextOverflow::Clip`]. For a custom string use
    /// [`Self::text_overflow_token`].
    pub fn text_overflow(mut self, mode: TextOverflow) -> Self {
        self.text_ext_mut().text_overflow = Some(mode);
        self
    }

    /// Marks the cut where [`Self::max_lines`] truncates text with `token`, e.g. `"… more"`
    /// (`text-overflow: "<string>"`; an empty token clips).
    pub fn text_overflow_token(mut self, token: impl Into<Cow<'static, str>>) -> Self {
        let ext = self.text_ext_mut();
        ext.text_overflow = Some(TextOverflow::Token);
        ext.text_overflow_token = Some(token.into());
        self
    }

    /// Sets the inline alignment (`vertical-align`). [`VerticalAlign::Super`] and
    /// [`VerticalAlign::Sub`] raise or lower text by a fixed fraction of the parent font size and
    /// scale an inherited font size by [`VerticalAlign::SCRIPT_FONT_SCALE`] (an explicit
    /// `font_size` on the same node wins).
    pub fn vertical_align(mut self, align: VerticalAlign) -> Self {
        self.text_ext_mut().vertical_align = Some(align);
        self
    }

    /// Superscript text (`vertical-align: super`), e.g. the cents in `£32⁵⁰`.
    pub fn superscript(self) -> Self {
        self.vertical_align(VerticalAlign::Super)
    }

    /// Subscript text (`vertical-align: sub`), e.g. the `2` in `H₂O`.
    pub fn subscript(self) -> Self {
        self.vertical_align(VerticalAlign::Sub)
    }

    /// Sets the stroke pattern for text decoration lines (`text-decoration-style`).
    pub fn text_decoration_style(mut self, style: TextDecorationStyle) -> Self {
        self.text_ext_mut().text_decoration_style = Some(style);
        self
    }

    /// Sets `text-decoration-style: solid`.
    pub fn decoration_solid(self) -> Self {
        self.text_decoration_style(TextDecorationStyle::Solid)
    }

    /// Sets `text-decoration-style: double`.
    pub fn decoration_double(self) -> Self {
        self.text_decoration_style(TextDecorationStyle::Double)
    }

    /// Sets `text-decoration-style: dotted`.
    pub fn decoration_dotted(self) -> Self {
        self.text_decoration_style(TextDecorationStyle::Dotted)
    }

    /// Sets `text-decoration-style: dashed`.
    pub fn decoration_dashed(self) -> Self {
        self.text_decoration_style(TextDecorationStyle::Dashed)
    }

    /// Sets `text-decoration-style: wavy`.
    pub fn decoration_wavy(self) -> Self {
        self.text_decoration_style(TextDecorationStyle::Wavy)
    }

    /// Sets the color of underlines, overlines and strike-throughs (`text-decoration-color`).
    /// Without one they have the color of the text.
    pub fn text_decoration_color(mut self, color: ColorRgba) -> Self {
        self.text_ext_mut().text_decoration_color = Some(Some(color));
        self
    }

    /// Gives decoration lines the color of the text again (`text-decoration-color: currentcolor`).
    pub fn decoration_current(mut self) -> Self {
        self.text_ext_mut().text_decoration_color = Some(None);
        self
    }

    /// Sets how thick underlines, overlines and strike-throughs are
    /// (`text-decoration-thickness`): [`Length::points`], [`Length::percent`] of the font size, or
    /// [`Length::AUTO`]. A line is never thinner than one pixel of the screen.
    pub fn text_decoration_thickness(mut self, thickness: Length) -> Self {
        self.text_ext_mut().text_decoration_thickness = Some(thickness);
        self
    }

    /// Sets how far the top edge of an underline is below the baseline (`text-underline-offset`):
    /// [`Length::points`], [`Length::percent`] of the font size, or [`Length::AUTO`]. Overlines
    /// and strike-throughs do not move.
    pub fn text_underline_offset(mut self, offset: Length) -> Self {
        self.text_ext_mut().text_underline_offset = Some(offset);
        self
    }

    /// Sets CSS `text-wrap` (`Wrap`, `NoWrap`, `Balance`, or `Pretty`).
    pub fn text_wrap(mut self, mode: TextWrap) -> Self {
        self.text_ext_mut().text_wrap = Some(mode);
        self
    }

    /// Sets `text-wrap: balance` (equalizes line lengths for headings and short blocks).
    pub fn text_balance(self) -> Self {
        self.text_wrap(TextWrap::Balance)
    }

    /// Sets `text-wrap: pretty` (avoids short orphan final lines in prose paragraphs).
    pub fn text_pretty(self) -> Self {
        self.text_wrap(TextWrap::Pretty)
    }

    /// Sets `text-wrap: nowrap`.
    pub fn text_nowrap(self) -> Self {
        self.text_wrap(TextWrap::NoWrap)
    }

    pub(crate) fn font_features_mut(&mut self) -> &mut Option<FontFeatures> {
        &mut self.text_ext_mut().font_features
    }

    pub(crate) fn merge_text_ext(&mut self, other: &TypedStyle) {
        if let Some(o) = other.text_ext_value() {
            self.text_ext_mut().merge_from(o);
        }
    }

    /// Writes the fields that differ from `prev` (all of them when `prev` is `None`).
    pub(crate) fn apply_text_ext(&self, prev: Option<&TypedStyle>, tx: &mut Transaction<'_>, node: NodeId) {
        let Some(e) = self.text_ext_value() else { return };
        let p = prev.and_then(TypedStyle::text_ext_value);
        let mut has_scalar = false;
        macro_rules! differs {
            ($f:ident, $($rest:tt)*) => {
                has_scalar |= e.$f.is_some() && p.is_none_or(|p| p.$f != e.$f);
            };
        }
        text_ext_fields!(differs);
        if has_scalar {
            let mut sink = TxTableSink::<Typography>::new(tx.edit_row_writer::<Typography>(node));
            lower_text_ext_scalars(e, p, &mut sink);
        }
        if nativeview_tables::usage::list_style_used()
            && let Some(v) = e.marker.as_deref().filter(|_| p.is_none_or(|p| p.marker != e.marker))
        {
            if v.is_empty() {
                tx.set_resource(node, Typography::LIST_MARKER, None);
            } else {
                tx.set_resource_with(node, Typography::LIST_MARKER, |out| TextRes::write_str(out, v));
            }
        }
        if let Some(v) = e.text_overflow_token.as_deref().filter(|_| p.is_none_or(|p| p.text_overflow_token != e.text_overflow_token)) {
            if v.is_empty() {
                tx.set_resource(node, Typography::TEXT_OVERFLOW_TOKEN, None);
            } else {
                tx.set_resource_with(node, Typography::TEXT_OVERFLOW_TOKEN, |out| TextRes::write_str(out, v));
            }
        }
        if nativeview_tables::usage::font_settings_used()
            && let Some(v) = e.font_features.as_ref().filter(|_| p.is_none_or(|p| p.font_features != e.font_features))
        {
            tx.set_resource(node, Typography::FONT_FEATURES, (!v.is_empty()).then_some(v));
        }
    }

    /// Clears the fields `self` set that `next` no longer sets.
    pub(crate) fn clear_text_ext_diff(&self, next: Option<&TypedStyle>, tx: &mut Transaction<'_>, node: NodeId) {
        let Some(e) = self.text_ext_value() else { return };
        if !tx.store().has::<Typography>(node) {
            return;
        }
        let n = next.and_then(TypedStyle::text_ext_value);
        macro_rules! clear {
            ($f:ident, $set:ident, $clear:ident $(, $($rest:tt)*)?) => {
                if e.$f.is_some() && n.is_none_or(|n| n.$f.is_none()) {
                    let _ = tx.edit::<Typography>(node).$clear();
                }
            };
        }
        macro_rules! clear_text_res {
            ($f:ident, $set:ident, $set_with:ident, $clear:ident) => {
                if e.$f.is_some() && n.is_none_or(|n| n.$f.is_none()) {
                    let _ = tx.edit::<Typography>(node).$clear();
                }
            };
        }
        text_ext_fields!(clear);
        text_ext_text_resources!(clear_text_res);
        text_ext_resources!(clear);
    }
}

impl TypedStyle {
    /// Returns the explicit `font_size` in logical pixels when authored on this style, else `None`.
    #[inline]
    pub const fn explicit_font_size(&self) -> Option<f32> {
        if (self.style_mask.bits() & crate::S_FONT_SIZE) != 0 {
            Some(self.style.font_size)
        } else {
            None
        }
    }

    /// Resolves the line height in logical pixels for this style, falling back to
    /// `fallback_font_size` and `fallback_ratio` when `font_size` or `line_height` are unset.
    ///
    /// - `Length::points(px)` returns `px` (when finite and positive).
    /// - `Length::percent(pct)` returns `font_size * (pct / 100.0)` (matching
    ///   [`TypedStyle::line_height_ratio`]).
    /// - Unset or auto falls back to `font_size * fallback_ratio`.
    #[inline]
    pub fn resolved_line_height_px(&self, fallback_font_size: f32, fallback_ratio: f32) -> f32 {
        let fs = self
            .explicit_font_size()
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| {
                if fallback_font_size.is_finite() && fallback_font_size > 0.0 {
                    fallback_font_size
                } else {
                    15.0
                }
            });
        let ratio = if fallback_ratio.is_finite() && fallback_ratio > 0.0 {
            fallback_ratio
        } else {
            1.4
        };
        match self.line_height {
            Some(lh) if lh.is_points() && lh.value().is_finite() && lh.value() > 0.0 => lh.value(),
            Some(lh) if lh.is_percent() && lh.value().is_finite() && lh.value() > 0.0 => {
                fs * (lh.value() / 100.0)
            }
            _ => fs * ratio,
        }
    }
}
