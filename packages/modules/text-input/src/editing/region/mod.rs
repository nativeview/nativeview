//! Editing a [`TextRegion`]: the region has the focus, one of its fields the caret.
//!
//! [`TextRegionEditor`] shares the state of [`TextInputEditController`]. What stays in one field is
//! done by the code for a single field; crossing from field to field, selecting over several, and
//! asking the app is done here.

mod handler;
mod keys;

use std::ops::Range;

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_engine::editing::{TextFocusState, clamp_grapheme_boundary};
use nativeview_layout::EditCtx;
use nativeview_store::NodeStore;

use crate::region::{
    RegionCommand, RegionSelection, TextCommand, TextPlace, TextRegion, TextRegionEventBufExt,
    region_fields,
};

use super::field::FieldText;
use super::ops::effective_value_str;
use super::{TextInputEditController, TextInputEditState};

/// The part of the editing state that only a region has. The field with the caret is
/// [`TextFocusState::focused_node`].
#[derive(Debug, Default)]
pub(crate) struct RegionState {
    /// The region with the focus.
    pub(crate) node: Option<NodeId>,
    /// The other end of a selection that goes over several fields. In the field with the caret
    /// nothing is selected then; [`Self::selected`] has all of it.
    anchor: Option<TextPlace>,
    /// What is selected in every field, when it is more than one, in the order of the text.
    selected: Vec<(NodeId, Range<usize>)>,
    /// The last request of the app for a selection that was fulfilled.
    asked: u32,
    /// Where among the fields the caret was, for when its field is gone.
    index: usize,
    dragging: bool,
    /// Fields that look different now.
    repaint: Vec<NodeId>,
}

impl RegionState {
    /// Selected range of `node`, when the selection goes over several fields.
    pub(crate) fn selected_in(&self, node: NodeId) -> Option<Range<usize>> {
        let (_, range) = self.selected.iter().find(|(id, _)| *id == node)?;
        Some(range.clone())
    }
}

/// [`EditHandler`](nativeview_layout::EditHandler) of [`TextRegion`]s.
#[derive(Debug, Clone, Default)]
pub struct TextRegionEditor {
    controller: TextInputEditController,
}

impl TextRegionEditor {
    /// Edits regions of the fields `controller` edits.
    #[must_use]
    pub fn new(controller: TextInputEditController) -> Self {
        Self { controller }
    }
}

/// The text of a field as the user sees it.
fn text_of<'a>(st: &'a TextInputEditState, store: &'a NodeStore, field: NodeId) -> &'a str {
    effective_value_str(st, store, field).unwrap_or("")
}

fn end_of(st: &TextInputEditState, store: &NodeStore, field: NodeId) -> TextPlace {
    TextPlace::new(field, text_of(st, store, field).len() as u32)
}

/// The selection: from where it began to the caret.
pub(super) fn selection(st: &TextInputEditState) -> Option<RegionSelection> {
    let field = st.focus.focused_node?;
    let anchor = TextPlace::new(field, st.focus.selection_anchor as u32);
    Some(RegionSelection {
        anchor: st.region.anchor.unwrap_or(anchor),
        focus: TextPlace::new(field, st.focus.caret_byte_index as u32),
    })
}

/// The same range from its start to its end.
fn in_order(fields: &[NodeId], range: RegionSelection) -> RegionSelection {
    let at = |p: TextPlace| (fields.iter().position(|&f| f == p.field), p.offset);
    if at(range.focus) < at(range.anchor) {
        RegionSelection {
            anchor: range.focus,
            focus: range.anchor,
        }
    } else {
        range
    }
}

/// What a range covers in every field it touches.
fn covered(
    st: &TextInputEditState,
    store: &NodeStore,
    fields: &[NodeId],
    range: RegionSelection,
) -> Vec<(NodeId, Range<usize>)> {
    let RegionSelection { anchor, focus } = in_order(fields, range);
    let mut out = Vec::new();
    for &id in fields.iter().skip_while(|&&id| id != anchor.field) {
        let start = if id == anchor.field {
            anchor.offset as usize
        } else {
            0
        };
        let end = if id == focus.field {
            focus.offset as usize
        } else {
            text_of(st, store, id).len()
        };
        out.push((id, start..end));
        if id == focus.field {
            break;
        }
    }
    out
}

/// The text of a range, a line for every field.
fn text_in(
    st: &TextInputEditState,
    store: &NodeStore,
    fields: &[NodeId],
    range: RegionSelection,
) -> String {
    let mut out = String::new();
    for (ix, (id, range)) in covered(st, store, fields, range).into_iter().enumerate() {
        if ix > 0 {
            out.push('\n');
        }
        out.push_str(text_of(st, store, id).get(range).unwrap_or_default());
    }
    out
}

/// Selects from one place to another and puts the caret there. `false` when it was so already.
fn select(
    st: &mut TextInputEditState,
    store: &NodeStore,
    fields: &[NodeId],
    range: RegionSelection,
) -> bool {
    let clamp = |st: &TextInputEditState, p: TextPlace| {
        let at = clamp_grapheme_boundary(text_of(st, store, p.field), p.offset as usize);
        TextPlace::new(p.field, at as u32)
    };
    let range = RegionSelection {
        anchor: clamp(st, range.anchor),
        focus: clamp(st, range.focus),
    };
    if selection(st) == Some(range) {
        return false;
    }
    let RegionSelection { anchor, focus } = range;
    let apart = anchor.field != focus.field;
    let selected = if apart {
        covered(st, store, fields, range)
    } else {
        Vec::new()
    };
    let old = st.focus.focused_node;
    st.region.repaint.extend(old);
    st.region
        .repaint
        .extend(st.region.selected.iter().map(|s| s.0));
    st.region.repaint.extend(selected.iter().map(|s| s.0));
    st.region.repaint.push(focus.field);
    if old != Some(focus.field) {
        st.focus = TextFocusState {
            focused_node: Some(focus.field),
            ..TextFocusState::default()
        };
        st.last_value_gen = store
            .try_row::<crate::TextInput>(focus.field)
            .map_or(0, |row| row.value_gen());
        st.pending_selection = None;
    }
    st.focus.caret_byte_index = focus.offset as usize;
    st.focus.selection_anchor = if apart { focus.offset } else { anchor.offset } as usize;
    st.region.anchor = apart.then_some(anchor);
    st.region.selected = selected;
    st.region.index = fields.iter().position(|&f| f == focus.field).unwrap_or(0);
    st.bump_focus_gen();
    true
}

fn report(st: &TextInputEditState, ctx: &mut EditCtx<'_>, region: NodeId) {
    if let Some(selection) = selection(st) {
        ctx.events
            .push_region_selection(ctx.surface_id, region, ctx.timestamp, selection);
    }
}

fn ask(
    ctx: &mut EditCtx<'_>,
    region: NodeId,
    command: TextCommand,
    range: RegionSelection,
    text: &str,
) {
    let command = RegionCommand {
        command,
        range,
        text,
        html: "",
    };
    ctx.events
        .push_text_command(ctx.surface_id, region, ctx.timestamp, command);
}

fn is_read_only(store: &NodeStore, region: NodeId) -> bool {
    store
        .try_row::<TextRegion>(region)
        .is_some_and(|row| row.read_only())
}

/// How far a point is from a box; nothing inside of it. Lines above and below count before what is
/// beside.
fn distance(r: LayoutRect, x: f32, y: f32) -> (f32, f32) {
    let off = |at: f32, start: f32, len: f32| (start - at).max(at - start - len).max(0.0);
    (off(y, r.y, r.height), off(x, r.x, r.width))
}

/// The place in the field nearest to a point.
fn place_at(
    st: &TextInputEditState,
    ctx: &EditCtx<'_>,
    fields: &[NodeId],
    x: f32,
    y: f32,
) -> Option<TextPlace> {
    let boxes = fields
        .iter()
        .filter_map(|&id| Some((id, (ctx.rect_of)(id)?)));
    let (id, rect) = boxes.min_by(|(_, a), (_, b)| {
        let (a, b) = (distance(*a, x, y), distance(*b, x, y));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    })?;
    let value = text_of(st, ctx.store, id);
    let focus = (st.focus.focused_node == Some(id)).then_some(&st.focus);
    let field = FieldText::new(ctx.store, ctx.text_measurer, id, rect, value, focus);
    Some(TextPlace::new(id, field.hit(x, y) as u32))
}

/// Puts the caret back into the text after a commit: where the app asks for it, else where it was,
/// or near it when its field is gone.
fn sync(st: &mut TextInputEditState, store: &NodeStore, region: NodeId) {
    let fields = region_fields(store, region);
    let row = store.try_row::<TextRegion>(region);
    let selection_gen = row.map_or(0, |row| row.selection_gen());
    let is_here = |p: TextPlace| fields.contains(&p.field);
    if selection_gen != st.region.asked {
        st.region.asked = selection_gen;
        // While the user composes, the caret is theirs.
        let wanted = row
            .filter(|_| st.focus.ime_preedit.is_none())
            .and_then(|row| row.wanted_selection());
        if let Some(wanted) = wanted.filter(|w| is_here(w.anchor) && is_here(w.focus)) {
            select(st, store, &fields, wanted);
            return;
        }
    }
    let now = selection(st);
    let next = match now {
        Some(now) if is_here(now.focus) => {
            let anchor = if is_here(now.anchor) {
                now.anchor
            } else {
                now.focus
            };
            Some(RegionSelection {
                anchor,
                focus: now.focus,
            })
        }
        _ => fields
            .get(st.region.index.min(fields.len().saturating_sub(1)))
            .map(|&id| RegionSelection::caret(TextPlace::new(id, 0))),
    };
    let Some(next) = next else {
        st.focus = TextFocusState::default();
        st.region.anchor = None;
        st.region.selected.clear();
        return;
    };
    // What others wrote may have changed what the selection covers.
    if next.anchor.field != next.focus.field {
        let covers = covered(st, store, &fields, next);
        if covers != st.region.selected {
            st.region.repaint.extend(covers.iter().map(|s| s.0));
            st.region.selected = covers;
            st.bump_focus_gen();
        }
    }
    select(st, store, &fields, next);
}
