//! List marker styling on [`TypedStyle`]: `list-style-type`, `list-style-position`, the marker
//! template (`::marker { content }`) and the marker color (`::marker { color }`). All four are
//! inherited `Typography` fields, so setting them on a list styles every nested item's marker.

use std::borrow::Cow;

use nativeview_abi::ColorRgba;
use nativeview_store::{NodeId, Rgba, RowPatch, Transaction};
use nativeview_tables::tables::{ListStylePosition, ListStyleType, Typography};

use crate::TypedStyle;

/// The list marker part of a [`TypedStyle`]; `None` fields are left untouched.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListStyle {
    /// Counter style (`list-style-type`).
    pub kind: Option<ListStyleType>,
    /// Marker placement (`list-style-position`).
    pub position: Option<ListStylePosition>,
    /// Marker template; `{n}` is the item's counter (`::marker { content }`).
    pub marker: Option<Cow<'static, str>>,
    /// Marker color (`::marker { color }`).
    pub marker_color: Option<ColorRgba>,
}

impl ListStyle {
    fn merge_from(&mut self, other: &Self) {
        if let Some(v) = other.kind { self.kind = Some(v); }
        if let Some(v) = other.position { self.position = Some(v); }
        if let Some(ref v) = other.marker { self.marker = Some(v.clone()); }
        if let Some(v) = other.marker_color { self.marker_color = Some(v); }
    }
}

impl TypedStyle {
    fn list_mut(&mut self) -> &mut ListStyle {
        self.list.get_or_insert_with(Box::default)
    }

    /// Sets the marker counter style of list items (`list-style-type`).
    #[inline]
    pub fn list_style_type(mut self, kind: ListStyleType) -> Self {
        self.list_mut().kind = Some(kind);
        self
    }

    /// Sets where list item markers sit (`list-style-position`).
    #[inline]
    pub fn list_style_position(mut self, position: ListStylePosition) -> Self {
        self.list_mut().position = Some(position);
        self
    }

    /// Sets a marker template (`::marker { content }`), e.g. `"Step {n}: "`: `{n}` becomes the
    /// item's counter in the list style type (`decimal` for `none`), the rest is literal. An empty
    /// template restores the default marker.
    #[inline]
    pub fn list_marker(mut self, template: impl Into<Cow<'static, str>>) -> Self {
        self.list_mut().marker = Some(template.into());
        self
    }

    /// Sets the marker color (`::marker { color }`).
    #[inline]
    pub fn marker_color(mut self, color: ColorRgba) -> Self {
        self.list_mut().marker_color = Some(color);
        self
    }

    pub(crate) fn merge_list(&mut self, other: &TypedStyle) {
        if let Some(ref ol) = other.list {
            self.list_mut().merge_from(ol);
        }
    }

    /// Writes the list fields that differ from `prev` (all of them when `prev` is `None`).
    pub(crate) fn apply_list(&self, prev: Option<&TypedStyle>, tx: &mut Transaction<'_>, node: NodeId) {
        let Some(ref l) = self.list else { return };
        let p = prev.and_then(|p| p.list.as_deref());
        let kind = l.kind.filter(|_| p.is_none_or(|p| p.kind != l.kind));
        let position = l.position.filter(|_| p.is_none_or(|p| p.position != l.position));
        let marker = l.marker.as_deref().filter(|_| p.is_none_or(|p| p.marker != l.marker));
        let color = l.marker_color.filter(|_| p.is_none_or(|p| p.marker_color != l.marker_color));
        if kind.is_none() && position.is_none() && marker.is_none() && color.is_none() {
            return;
        }
        let mut typo = tx.edit::<Typography>(node);
        if let Some(v) = kind { typo = typo.list_style_type(v); }
        if let Some(v) = position { typo = typo.list_style_position(v); }
        if let Some(v) = marker { typo = typo.list_marker(v); }
        if let Some(v) = color { typo = typo.marker_color(Some(Rgba::from(v))); }
        let _ = typo;
    }

    /// Clears the list fields `self` set that `next` no longer sets.
    pub(crate) fn clear_list_diff(&self, next: Option<&TypedStyle>, tx: &mut Transaction<'_>, node: NodeId) {
        let Some(ref l) = self.list else { return };
        let n = next.and_then(|n| n.list.as_deref());
        let drop_kind = l.kind.is_some() && n.is_none_or(|n| n.kind.is_none());
        let drop_position = l.position.is_some() && n.is_none_or(|n| n.position.is_none());
        let drop_marker = l.marker.is_some() && n.is_none_or(|n| n.marker.is_none());
        let drop_color = l.marker_color.is_some() && n.is_none_or(|n| n.marker_color.is_none());
        if !(drop_kind || drop_position || drop_marker || drop_color) || !tx.store().has::<Typography>(node) {
            return;
        }
        let mut typo = tx.edit::<Typography>(node);
        if drop_kind { typo = typo.clear_list_style_type(); }
        if drop_position { typo = typo.clear_list_style_position(); }
        if drop_marker { typo = typo.clear_list_marker(); }
        if drop_color { typo = typo.clear_marker_color(); }
        let _ = typo;
    }

    /// Adds the patchable list fields to a state / responsive `patch`; returns `false` when a
    /// marker template is set (strings do not travel in row patches).
    pub(crate) fn pack_list(&self, patch: &mut RowPatch) -> bool {
        let Some(ref l) = self.list else { return true };
        if let Some(v) = l.kind { patch.set(Typography::LIST_STYLE_TYPE, v); }
        if let Some(v) = l.position { patch.set(Typography::LIST_STYLE_POSITION, v); }
        if let Some(v) = l.marker_color { patch.set(Typography::MARKER_COLOR, Some(Rgba::from(v))); }
        l.marker.is_none()
    }
}
