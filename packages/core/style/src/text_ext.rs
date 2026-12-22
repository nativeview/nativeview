//! The less common inherited typography on [`TypedStyle`], kept out of line: list markers
//! (`list-style-type`, `list-style-position`, `::marker { content }`, `::marker { color }`), the
//! line clamp (`line-clamp`) and the mark at its cut (`text-overflow`), superscript / subscript
//! (`vertical-align`) and OpenType features (`font-feature-settings`, `font-variant-numeric`). All
//! are inherited `Typography` fields, so setting them on a container styles every text inside it.

use std::borrow::Cow;
use std::num::NonZeroU16;

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Rgba, RowPatch, TextRes, Transaction};
use nativeview_tables::font_settings::FontFeatures;
use nativeview_tables::tables::{
    ListStylePosition, ListStyleType, TextDecorationStyle, TextOverflow, Typography, VerticalAlign,
};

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

impl TypedStyle {
    fn text_ext_mut(&mut self) -> &mut TextExt {
        self.extra_mut().text_ext.get_or_insert_with(Box::default)
    }

    /// Sets the marker counter style of list items (`list-style-type`).
    pub fn list_style_type(mut self, kind: ListStyleType) -> Self {
        self.text_ext_mut().list_kind = Some(kind);
        self
    }

    /// Sets where list item markers sit (`list-style-position`).
    pub fn list_style_position(mut self, position: ListStylePosition) -> Self {
        self.text_ext_mut().list_position = Some(position);
        self
    }

    /// Sets a marker template (`::marker { content }`), e.g. `"Step {n}: "`: `{n}` becomes the
    /// item's counter in the list style type (`decimal` for `none`), the rest is literal. An empty
    /// template restores the default marker.
    pub fn list_marker(mut self, template: impl Into<Cow<'static, str>>) -> Self {
        self.text_ext_mut().marker = Some(template.into());
        self
    }

    /// Sets the marker color (`::marker { color }`).
    pub fn marker_color(mut self, color: ColorRgba) -> Self {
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
        macro_rules! apply {
            ($f:ident, $set:ident, $clear:ident, $prop:ident, |$v:ident| $conv:expr) => {
                if let Some($v) = e.$f.clone().filter(|_| p.is_none_or(|p| p.$f != e.$f)) {
                    let _ = tx.edit::<Typography>(node).$set($conv);
                }
            };
        }
        text_ext_fields!(apply);
        macro_rules! apply_text_res {
            ($f:ident, $set:ident, $set_with:ident, $clear:ident) => {
                if let Some(v) = e.$f.as_deref().filter(|_| p.is_none_or(|p| p.$f != e.$f)) {
                    if v.is_empty() {
                        let _ = tx.edit::<Typography>(node).$set(None);
                    } else {
                        let _ = tx.edit::<Typography>(node).$set_with(|out| TextRes::write_str(out, v));
                    }
                }
            };
        }
        text_ext_text_resources!(apply_text_res);
        macro_rules! apply_res {
            ($f:ident, $set:ident, $clear:ident) => {
                if let Some(v) = e.$f.as_ref().filter(|_| p.is_none_or(|p| p.$f != e.$f)) {
                    let _ = tx.edit::<Typography>(node).$set((!v.is_empty()).then_some(v));
                }
            };
        }
        text_ext_resources!(apply_res);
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

    /// Adds the scalar patchable fields to a packed `RowPatch`; returns `false` when any
    /// resource-backed field (`list_marker`, `text_overflow_token`, `font_features`) is set,
    /// since packed static styles do not intern resources into a `NodeStore`.
    pub(crate) fn pack_text_ext(&self, patch: &mut RowPatch) -> bool {
        let Some(e) = self.text_ext_value() else { return true };
        macro_rules! pack {
            ($f:ident, $set:ident, $clear:ident, $prop:ident, |$v:ident| $conv:expr) => {
                if let Some($v) = e.$f.clone() { patch.set(Typography::$prop, $conv); }
            };
        }
        text_ext_fields!(pack);
        e.marker.is_none() && e.text_overflow_token.is_none() && e.font_features.is_none()
    }
}
