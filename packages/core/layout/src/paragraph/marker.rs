//! List markers (`::marker`): the inherited marker style carried in every resolved text style,
//! the marker text of `GeneratedText::ListMarker` nodes (computed once here, so every host lays
//! out and paints the same string), and the invalidation that keeps it current when a list's
//! items, start or direction change.

use nativeview_store::{NodeId, NodeStore, ResourceId, Rgba, RowPatchView};
use nativeview_tables::tables::list_marker::{
    is_counted_list_item, is_list_marker, list_item_value, InheritedListStyle,
};
use nativeview_tables::tables::{
    Accessibility, AriaRole, ListStylePosition, ListStyleType, Typography, TypographyRef,
};

use super::ParagraphStore;

/// A node's resolved inherited list marker style.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResolvedListStyle {
    /// Counter style (`list-style-type`).
    pub kind: ListStyleType,
    /// Marker placement (`list-style-position`).
    pub position: ListStylePosition,
    /// Marker template [`nativeview_store::TextRes`] resource id (`ResourceId::NONE` = default marker).
    pub template: ResourceId,
    /// Marker color (`None` = the text color).
    pub color: Option<Rgba>,
}

impl ResolvedListStyle {
    /// Overrides every list field `row` sets explicitly.
    #[inline]
    pub(crate) fn inherit(&mut self, store: &NodeStore, row: &TypographyRef<'_>) {
        if row.is_list_style_type_explicit() {
            self.kind = row.list_style_type();
        }
        if row.is_list_style_position_explicit() {
            self.position = row.list_style_position();
        }
        if row.is_list_marker_explicit() {
            let id = row.list_marker();
            self.template = if store.text_res(id).is_empty() {
                ResourceId::NONE
            } else {
                id
            };
        }
        if row.is_marker_color_explicit() {
            self.color = row.marker_color();
        }
    }

    /// Applies the list fields of a `@media` / `@container` / state patch.
    #[inline]
    pub(crate) fn apply_patch(&mut self, store: &NodeStore, pv: RowPatchView<'_>) {
        if let Some(kind) = pv.get_prop(Typography::LIST_STYLE_TYPE) {
            self.kind = kind;
        }
        if let Some(position) = pv.get_prop(Typography::LIST_STYLE_POSITION) {
            self.position = position;
        }
        if let Some(id) = pv.get_res_id(Typography::LIST_MARKER) {
            self.template = if store.text_res(id).is_empty() {
                ResourceId::NONE
            } else {
                id
            };
        }
        if let Some(color) = pv.get_prop(Typography::MARKER_COLOR) {
            self.color = color;
        }
    }

    /// `true` when both shape the same marker text and box.
    #[inline]
    pub(crate) fn measure_eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.position == other.position && self.template == other.template
    }

    /// The store-level view of this style.
    #[inline]
    pub fn inherited(&self) -> InheritedListStyle {
        InheritedListStyle {
            kind: self.kind,
            position: self.position,
            template: self.template,
            color: self.color,
        }
    }
}

/// Memo of the last list whose items were numbered, so compiling the markers of an `n`-item list
/// in document order costs O(n) instead of O(n²). Valid for one committed store frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MarkerMemo {
    store: (u64, u64),
    list: NodeId,
    count: u32,
    /// Child index and counted ordinal of the last numbered item.
    last: Option<(u32, u32)>,
}

/// Child index and counted ordinal of `item`, scanning `children[from..]` with `ordinal` counted
/// items before `from`.
fn find_item(
    store: &NodeStore,
    children: &[NodeId],
    from: usize,
    mut ordinal: u32,
    item: NodeId,
) -> Option<(usize, u32)> {
    for (index, &c) in children.iter().enumerate().skip(from) {
        if c == item {
            return Some((index, ordinal));
        }
        ordinal += u32::from(is_counted_list_item(store, c));
    }
    None
}

impl ParagraphStore {
    /// Appends the marker text of marker node `marker` styled by `style` into `scratch_text`.
    pub(super) fn write_marker_text(&mut self, store: &NodeStore, marker: NodeId, style: &ResolvedListStyle) {
        let inherited = style.inherited();
        if !inherited.has_marker() {
            return;
        }
        let Some(item) = store.parent(marker).filter(|&p| p != marker) else { return };
        let Some(value) = self.list_item_value(store, item) else { return };
        inherited.kind.write_marker(store.text_res(inherited.template), value, &mut self.scratch_text);
    }

    fn list_item_value(&mut self, store: &NodeStore, item: NodeId) -> Option<i32> {
        if !is_counted_list_item(store, item) {
            return None;
        }
        let list = store.parent(item).filter(|&p| p != item)?;
        let children = store.children(list);
        let key = (store.instance_id(), store.frame());
        let memo = &mut self.marker_memo;
        if memo.store != key || memo.list != list {
            let count = children.iter().filter(|&&c| is_counted_list_item(store, c)).count();
            *memo = MarkerMemo {
                store: key,
                list,
                count: u32::try_from(count).unwrap_or(u32::MAX),
                last: None,
            };
        }
        // Resume after the last numbered item (markers compile in document order), else rescan.
        let resume = memo.last.and_then(|(index, ordinal)| {
            let prev = *children.get(index as usize)?;
            Some((index as usize + 1, ordinal + u32::from(is_counted_list_item(store, prev))))
        });
        let (index, ordinal) = resume
            .and_then(|(from, ordinal)| find_item(store, children, from, ordinal, item))
            .or_else(|| find_item(store, children, 0, 0, item))?;
        memo.last = Some((index as u32, ordinal));
        let (start, reversed) = store
            .try_row::<Accessibility>(list)
            .map_or((None, false), |a| (a.list_start(), a.reversed()));
        Some(list_item_value(start, reversed, ordinal, memo.count))
    }

    /// Queues the markers of every item of `list` for recompilation (numbering may have shifted).
    pub(super) fn dirty_list_markers(&mut self, store: &NodeStore, list: NodeId, push_list: bool) {
        if self.marker_lists.contains(&list) {
            return;
        }
        self.marker_lists.push(list);
        for &item in store.children(list) {
            for &child in store.children(item) {
                if is_list_marker(store, child) {
                    self.queue_dirty(child, push_list);
                }
            }
        }
    }

    /// Re-numbers lists affected by `id` changing: a list item (its list), a list (itself), or a
    /// parent whose children changed.
    pub(super) fn dirty_markers_around(&mut self, store: &NodeStore, id: NodeId, push_list: bool) {
        let Some(a11y) = store.try_row::<Accessibility>(id) else { return };
        match a11y.role() {
            Some(AriaRole::List) => self.dirty_list_markers(store, id, push_list),
            Some(AriaRole::ListItem) => {
                if let Some(list) = store.parent(id).filter(|&p| p != id) {
                    self.dirty_list_markers(store, list, push_list);
                }
            }
            _ => {}
        }
    }
}
