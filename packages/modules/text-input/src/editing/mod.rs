//! Renderer-neutral focused text-input editing state machine ([`TextInputEditController`])
//! implementing [`nativeview_layout::EditHandler`] over [`nativeview_layout::TextMeasurer`].
//!
//! Shared by `nativeview-text-input-skia`, future `nativeview-text-input-tui`, and custom
//! retained backends without duplicating UAX #29 editing, selection, IME composition, clipboard,
//! or accessibility edit logic.

pub mod field;
pub mod geometry;
mod handler;
mod key;
mod measure;
pub mod ops;
mod region;
mod sync;

use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::hash::HashMap;
use nativeview_abi::NodeId;
use nativeview_engine::editing::{clamp_grapheme_boundary, TextFocusState};
use nativeview_engine::LayoutRect;
use nativeview_layout::{EditOutcome, TextMeasurer};
use nativeview_store::NodeStore;

use crate::TextInput;

use field::FieldText;
use geometry::{is_text_input_node, raw_text_input_value};
use ops::{effective_value, effective_value_str};

/// Borrows the effective text value of `node` using only `focus` and `store` (split-borrow safe).
#[inline]
pub(crate) fn effective_value_str_parts<'a>(
    focus: &'a TextFocusState,
    store: &'a NodeStore,
    node: NodeId,
) -> Option<&'a str> {
    if !is_text_input_node(store, node) {
        return None;
    }
    if focus.focused_node == Some(node)
        && let Some(u) = focus.uncontrolled_value.as_deref()
    {
        return Some(u);
    }
    Some(raw_text_input_value(store, node))
}

pub use measure::RichTextMeasure;
pub use region::TextRegionEditor;

pub use ops::{
    classify_edit_key, delete_backward, delete_forward, is_printable_text, CaretStep, DeleteStep,
    FocusedKeyAction,
};

/// Controlled `selection_gen` request that arrived while an IME preedit was active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingSelection {
    pub(crate) node: NodeId,
    pub(crate) anchor: usize,
    pub(crate) caret: usize,
    pub(crate) selection_gen: u32,
}

/// Steady-state cache key avoiding redundant `FieldText` layout rebuilds on unchanged live frames.
/// Covers text content, spans, typography, direction, padding, border, layout rect, and DPI scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LiveRectKey {
    pub(crate) node: NodeId,
    pub(crate) focus_gen: u64,
    pub(crate) value_gen: u32,
    pub(crate) value_hash: u64,
    pub(crate) spans_res: u32,
    pub(crate) style_hash: u64,
    pub(crate) sel_gen: u32,
    pub(crate) rect_bits: [u32; 4],
    pub(crate) scale_bits: u32,
}

#[derive(Debug, Default)]
pub(crate) struct TextInputEditState {
    pub(crate) focus: TextFocusState,
    pub(crate) focus_gen: u64,
    /// Distance from the logical start of the shaped line, independent of its width.
    pub(crate) scroll_x: f32,
    pub(crate) last_value_gen: u32,
    pub(crate) last_selection_gens: HashMap<NodeId, u32>,
    pub(crate) last_rect_query_gens: HashMap<NodeId, u32>,
    pub(crate) pending_rect_queries: Vec<NodeId>,
    pub(crate) pending_rect_scratch: Vec<NodeId>,
    pub(crate) rect_boxes_scratch: Vec<nativeview_layout::CaretRect>,
    pub(crate) last_emitted_rects: HashMap<NodeId, crate::TextSelectionRect>,
    pub(crate) last_live_rect_key: Option<LiveRectKey>,
    pub(crate) pending_selection: Option<PendingSelection>,
    pub(crate) dragging_node: Option<NodeId>,
    /// Viewport x that moving up and down keeps to across shorter lines.
    pub(crate) goal_x: Option<f32>,
    pub(crate) region: region::RegionState,
}

/// How a field takes part in the editing: what it shows of it.
#[derive(Debug, Clone, Default)]
pub struct FieldFocus {
    /// Caret, selection, and text being composed, when [`TextFocusState::focused_node`] is the field.
    pub state: TextFocusState,
    /// Whether the caret is in it.
    pub caret: bool,
    /// Whether it is the focused control itself, not a region around it.
    pub ring: bool,
}

impl TextInputEditState {
    #[inline]
    pub(crate) fn bump_focus_gen(&mut self) {
        self.focus_gen = self.focus_gen.wrapping_add(1).max(1);
    }

    #[inline]
    pub(super) fn finish_edit(
        &mut self,
        ctx: &nativeview_layout::EditCtx<'_>,
        node: NodeId,
        inserted: Option<std::ops::Range<usize>>,
    ) {
        self.bump_focus_gen();
        // Text and composition changes need fresh advances. A host without geometry
        // yet resolves the viewport on the first subsequent layout instead.
        if self.focus.focused_node == Some(node)
            && !geometry::is_multiline_node(ctx.store, node)
            && ctx.text_measurer.cell_grid_size().is_none()
            && let Some(rect) = (ctx.rect_of)(node)
        {
            let field = FieldText::for_navigation(self, ctx, node, rect);
            if let Some(range) = inserted {
                self.scroll_x = field.scroll_after_insert(range);
            }
        }
    }

    #[inline]
    pub(crate) fn applied_selection_gen(&self, node: NodeId) -> u32 {
        self.last_selection_gens.get(&node).copied().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn record_selection_gen(&mut self, node: NodeId, selection_gen: u32) {
        if selection_gen == 0 {
            self.last_selection_gens.remove(&node);
        } else {
            self.last_selection_gens.insert(node, selection_gen);
        }
    }

    #[inline]
    pub(crate) fn consume_pending_selection(&mut self) {
        if let Some(p) = self.pending_selection.take() {
            self.record_selection_gen(p.node, p.selection_gen);
        }
    }

    pub(crate) fn cancel_preedit(&mut self) -> bool {
        let had = self.focus.ime_preedit.take().is_some();
        self.focus.ime_preedit_cursor = None;
        if let Some(p) = self.pending_selection.take() {
            if self.focus.focused_node == Some(p.node) {
                self.focus.selection_anchor = p.anchor;
                self.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(p.caret);
            }
            self.record_selection_gen(p.node, p.selection_gen);
        }
        self.bump_focus_gen();
        had
    }

    #[inline]
    pub(crate) fn forget_node(&mut self, node: NodeId) {
        self.last_selection_gens.remove(&node);
        self.last_rect_query_gens.remove(&node);
        self.last_emitted_rects.remove(&node);
        self.pending_rect_queries.retain(|&n| n != node);
        if self.last_live_rect_key.is_some_and(|k| k.node == node) {
            self.last_live_rect_key = None;
        }
        if self.pending_selection.is_some_and(|p| p.node == node) {
            self.pending_selection = None;
        }
    }
}

#[inline]
fn cancel_outcome(cancelled: bool) -> EditOutcome {
    EditOutcome {
        handled: cancelled,
        visual_changed: cancelled,
    }
}

/// Shared, thread-safe focused editing controller for [`TextInput`] (`nv.text_input`) controls.
///
/// Cloning shares the same internal editing state (`Arc<Mutex<...>>`).
#[derive(Debug, Clone, Default)]
pub struct TextInputEditController {
    state: Arc<Mutex<TextInputEditState>>,
}

impl TextInputEditController {
    /// Creates a new [`TextInputEditController`] with empty initial focus and IME state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_state(&self) -> MutexGuard<'_, TextInputEditState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Snapshot of the current [`TextFocusState`] (caret, selection anchor, IME preedit,
    /// uncontrolled value).
    pub fn focus_state(&self) -> TextFocusState {
        self.lock_state().focus.clone()
    }

    /// Borrows the current [`TextFocusState`] under the controller lock without cloning strings.
    pub fn with_focus_state<R>(&self, f: impl FnOnce(&TextFocusState) -> R) -> R {
        let st = self.lock_state();
        f(&st.focus)
    }

    /// What `node` shows of the editing: in a region, a part of the selection may be in it without
    /// the caret.
    pub fn field_focus(&self, node: NodeId) -> FieldFocus {
        let st = self.lock_state();
        let caret = st.focus.focused_node == Some(node);
        let ring = caret && st.region.node.is_none();
        let Some(range) = st.region.selected_in(node) else {
            return FieldFocus { state: st.focus.clone(), caret, ring };
        };
        let mut state = if caret { st.focus.clone() } else { TextFocusState::default() };
        state.focused_node = Some(node);
        let (anchor, caret_idx) = if caret && state.caret_byte_index.raw() == range.start {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        state.selection_anchor = anchor;
        state.caret_byte_index = nativeview_engine::editing::CaretByteIndex(caret_idx);
        FieldFocus { state, caret, ring }
    }

    /// Returns a non-zero paint cache invalidation key when `node` is focused, else `0`.
    pub fn focus_paint_key(&self, node: NodeId) -> u64 {
        let st = self.lock_state();
        if st.focus.focused_node == Some(node) || st.region.selected_in(node).is_some() {
            st.focus_gen.max(1)
        } else {
            0
        }
    }

    /// Effective text value of `node` (including uncommitted uncontrolled edits while focused).
    pub fn value(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        effective_value(&self.lock_state(), store, node)
    }

    /// The selection in the region with the focus.
    pub fn region_selection(&self) -> Option<crate::RegionSelection> {
        let st = self.lock_state();
        st.region.node.and_then(|_| region::selection(&st))
    }

    /// Lays out the text of `node` as it stands on the screen: caret, selection boxes, hits.
    /// `None` when `node` is no text input.
    pub fn with_field_text<R>(
        &self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        read: impl FnOnce(&FieldText<'_>) -> R,
    ) -> Option<R> {
        if !is_text_input_node(store, node) {
            return None;
        }
        let mut st = self.lock_state();
        let state = &mut *st;
        let field = FieldText::tracked(store, measurer, node, visual_rect, &state.focus, &mut state.scroll_x);
        Some(read(&field))
    }

    /// Lay out the focus snapshot used to record a field. A region can show a selection
    /// in several fields, but only its live caret owns the viewport.
    pub fn field_for_paint<'a>(
        &self,
        store: &'a NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        rect: LayoutRect,
        focus: &'a FieldFocus,
    ) -> FieldText<'a> {
        if focus.caret {
            let mut st = self.lock_state();
            if st.focus.focused_node == Some(node) {
                return FieldText::tracked(store, measurer, node, rect, &focus.state, &mut st.scroll_x);
            }
        }
        let mut detached = 0.0;
        FieldText::tracked(store, measurer, node, rect, &focus.state, &mut detached)
    }

    /// Computes the surface-space bounding rectangle of `query` on `node` (live caret/selection or
    /// explicit UTF-8 byte offset/range). Returns `None` when `node` is not a text input.
    pub fn selection_rect(
        &self,
        store: &NodeStore,
        measurer: &dyn TextMeasurer,
        node: NodeId,
        visual_rect: LayoutRect,
        query: crate::TextRectQuery,
        scale_factor: f32,
    ) -> Option<crate::TextSelectionRect> {
        let mut st = self.lock_state();
        let focused = st.focus.focused_node == Some(node);
        let composing = focused && st.focus.ime_preedit.is_some();
        let live_composing = composing && matches!(query, crate::TextRectQuery::LiveSelection);
        let range = match query {
            crate::TextRectQuery::LiveSelection => {
                if focused {
                    st.focus.selection_anchor..st.focus.caret_byte_index.raw()
                } else {
                    let row = store.try_row::<TextInput>(node)?;
                    let value = effective_value_str(&st, store, node)?;
                    let end = value.len();
                    if row.selection_gen() != 0 {
                        (row.selection_start() as usize)..(row.selection_end() as usize)
                    } else {
                        end..end
                    }
                }
            }
            crate::TextRectQuery::Caret(off) => (off as usize)..(off as usize),
            crate::TextRectQuery::Range { start, end } => (start as usize)..(end as usize),
        };
        let state = &mut *st;
        if !is_text_input_node(store, node) {
            return None;
        }
        let field = FieldText::tracked(store, measurer, node, visual_rect, &state.focus, &mut state.scroll_x);
        Some(field.selection_rect_with_scratch(
            range,
            live_composing,
            composing,
            scale_factor,
            0,
            &mut state.rect_boxes_scratch,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_geometry_events_inner(
        &self,
        store: &NodeStore,
        focused: Option<NodeId>,
        rect_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scale_factor: f32,
        text_measurer: &dyn TextMeasurer,
        surface_id: nativeview_abi::SurfaceId,
        timestamp: nativeview_abi::TimestampUs,
        out: &mut nativeview_abi::EventBatchBuf,
    ) {
        use crate::{TextInputEvent, TextInputEventBufExt};
        let mut st = self.lock_state();
        st.pending_rect_scratch.clear();
        let mut pending = Vec::new();
        std::mem::swap(&mut pending, &mut st.pending_rect_scratch);
        std::mem::swap(&mut pending, &mut st.pending_rect_queries);

        let mut emit_for = |st: &mut TextInputEditState, node: NodeId, force_query: bool| {
            let Some(row) = store.try_row::<TextInput>(node) else {
                return;
            };
            if !is_text_input_node(store, node) {
                return;
            }
            let rqg = row.rect_query_gen();
            let wants_live = row.listeners().contains(TextInputEvent::SelectionRect);
            if !wants_live {
                st.last_emitted_rects.remove(&node);
                if st.last_live_rect_key.is_some_and(|k| k.node == node) {
                    st.last_live_rect_key = None;
                }
            }
            let query_bumped = rqg != 0 && st.last_rect_query_gens.get(&node).copied() != Some(rqg);
            if rqg == 0 {
                st.last_rect_query_gens.remove(&node);
            }
            if !query_bumped && !(wants_live && !force_query) {
                return;
            }
            let Some(visual_rect) = rect_of(node) else {
                if query_bumped && !st.pending_rect_queries.contains(&node) {
                    st.pending_rect_queries.push(node);
                }
                return;
            };
            let is_focused = st.focus.focused_node == Some(node);
            let value_hash = effective_value_str_parts(&st.focus, store, node)
                .map_or(0, |v| nativeview_hash::xxh64(v.as_bytes(), 0));
            let style_hash = field_style_hash(store, node);
            let live_key = LiveRectKey {
                node,
                focus_gen: if is_focused { st.focus_gen } else { 0 },
                value_gen: row.value_gen(),
                value_hash,
                spans_res: row.spans().raw(),
                style_hash,
                sel_gen: row.selection_gen(),
                rect_bits: [
                    visual_rect.x.to_bits(),
                    visual_rect.y.to_bits(),
                    visual_rect.width.to_bits(),
                    visual_rect.height.to_bits(),
                ],
                scale_bits: scale_factor.to_bits(),
            };
            if !query_bumped
                && st.last_live_rect_key == Some(live_key)
                && st.last_emitted_rects.contains_key(&node)
            {
                return;
            }
            let (query, echo_gen) = if query_bumped {
                (
                    crate::TextRectQuery::from_table_bounds(
                        row.rect_query_start(),
                        row.rect_query_end(),
                    ),
                    rqg,
                )
            } else {
                (crate::TextRectQuery::LiveSelection, 0)
            };
            let composing = is_focused && st.focus.ime_preedit.is_some();
            let live_composing = composing && matches!(query, crate::TextRectQuery::LiveSelection);
            let rect = {
                let focus_ref = &st.focus;
                let boxes_scratch = &mut st.rect_boxes_scratch;
                let Some(value) = effective_value_str_parts(focus_ref, store, node) else {
                    return;
                };
                let range = match query {
                    crate::TextRectQuery::LiveSelection => {
                        if is_focused {
                            focus_ref.selection_anchor..focus_ref.caret_byte_index.raw()
                        } else {
                            let end = value.len();
                            if row.selection_gen() != 0 {
                                (row.selection_start() as usize)..(row.selection_end() as usize)
                            } else {
                                end..end
                            }
                        }
                    }
                    crate::TextRectQuery::Caret(off) => (off as usize)..(off as usize),
                    crate::TextRectQuery::Range { start, end } => (start as usize)..(end as usize),
                };
                let field = FieldText::tracked(store, text_measurer, node, visual_rect, focus_ref, &mut st.scroll_x);
                field.selection_rect_with_scratch(
                    range,
                    live_composing,
                    composing,
                    scale_factor,
                    echo_gen,
                    boxes_scratch,
                )
            };
            if query_bumped {
                st.last_rect_query_gens.insert(node, rqg);
            } else {
                st.last_live_rect_key = Some(live_key);
            }
            if query_bumped || st.last_emitted_rects.get(&node).copied() != Some(rect) {
                if echo_gen == 0 {
                    st.last_emitted_rects.insert(node, rect);
                }
                out.push_selection_rect(surface_id, node, timestamp, rect);
            }
        };

        for &node in &pending {
            emit_for(&mut st, node, true);
        }
        pending.clear();
        st.pending_rect_scratch = pending;
        if let Some(fnode) = focused {
            emit_for(&mut st, fnode, false);
        }
    }

    /// Programmatically updates caret and selection anchor (clamped to UAX #29 grapheme bounds).
    pub fn set_caret_and_selection(&self, store: &NodeStore, caret: usize, anchor: usize) {
        let mut st = self.lock_state();
        let next = st.focus.focused_node.and_then(|id| {
            let val = effective_value_str(&st, store, id)?;
            Some((
                clamp_grapheme_boundary(val, caret),
                clamp_grapheme_boundary(val, anchor),
            ))
        });
        if let Some((c, a)) = next {
            st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(c);
            st.focus.selection_anchor = a;
            st.bump_focus_gen();
        }
    }

    /// Programmatically updates the active IME preedit string and cursor range.
    pub fn set_ime_preedit(&self, preedit: Option<String>, cursor: Option<(usize, usize)>) {
        let mut st = self.lock_state();
        match preedit.filter(|s| !s.is_empty()) {
            Some(text) => {
                st.focus.ime_preedit = Some(text);
                st.focus.ime_preedit_cursor = cursor;
                st.bump_focus_gen();
            }
            None => {
                st.cancel_preedit();
            }
        }
    }

    /// Programmatically sets or clears the focused node's uncontrolled value and caret.
    pub fn set_uncontrolled_value(
        &self,
        store: &NodeStore,
        value: Option<String>,
        caret_byte_index: usize,
    ) {
        let mut st = self.lock_state();
        let clamped = match value.as_deref() {
            Some(v) => clamp_grapheme_boundary(v, caret_byte_index),
            None => st.focus.focused_node.map_or(0, |id| {
                clamp_grapheme_boundary(raw_text_input_value(store, id), caret_byte_index)
            }),
        };
        st.focus.uncontrolled_value = value;
        st.focus.caret_byte_index = nativeview_engine::editing::CaretByteIndex(clamped);
        st.focus.selection_anchor = clamped;
        st.bump_focus_gen();
    }

    /// Resets stored `selection_gen` / `rect_query_gen` baselines when cleared to `0` and queues
    /// any newly bumped `rect_query_gen` nodes for geometry event emission.
    pub fn prepare_batch(&self, store: &NodeStore, dirty: &[NodeId]) {
        let mut st = self.lock_state();
        for &id in dirty {
            if let Some(r) = store.try_row::<TextInput>(id) {
                if r.selection_gen() == 0 {
                    st.last_selection_gens.remove(&id);
                }
                let rqg = r.rect_query_gen();
                if rqg == 0 {
                    st.last_rect_query_gens.remove(&id);
                } else if st.last_rect_query_gens.get(&id).copied() != Some(rqg)
                    && !st.pending_rect_queries.contains(&id)
                {
                    st.pending_rect_queries.push(id);
                }
            }
        }
    }

    /// Forgets per-node selection tracking when `node` detaches or is removed.
    pub fn forget_node(&self, node: NodeId) {
        self.lock_state().forget_node(node);
    }
}

/// Zero-allocation hash of every typography, direction, padding, and border word affecting caret
/// geometry on `node`.
pub fn field_style_hash(store: &NodeStore, node: NodeId) -> u64 {
    use nativeview_store::WordValue;
    use nativeview_tables::tables::{is_node_rtl, Layout, Typography, Visual};
    let mut words = [0u32; 16];
    let (fs, fw) = geometry::resolved_typography(store, node);
    words[0] = fs.to_bits();
    words[1] = u32::from(fw);
    if let Some(t) = store.try_row::<Typography>(node) {
        words[2] = WordValue::to_bits(t.line_height());
        words[3] = t.font_style() as u32;
        words[4] = t.font_family().raw();
        words[5] = t.letter_spacing().to_bits();
    }
    if let Some(l) = store.try_row::<Layout>(node) {
        words[6] = WordValue::to_bits(l.padding_left());
        words[7] = WordValue::to_bits(l.padding_top());
        words[8] = WordValue::to_bits(l.padding_right());
        words[9] = WordValue::to_bits(l.padding_bottom());
    }
    if let Some(v) = store.try_row::<Visual>(node) {
        words[10] = v.border_width().to_bits();
    }
    let flags = u32::from(is_node_rtl(store, node))
        | (u32::from(geometry::is_secure_node(store, node)) << 1)
        | (u32::from(geometry::is_multiline_node(store, node)) << 2);
    words[11] = flags;
    let fam_hash = nativeview_hash::xxh64(geometry::resolved_font_family(store, node).as_bytes(), 0);
    words[12] = fam_hash as u32;
    words[13] = (fam_hash >> 32) as u32;
    words[14] = store.try_row::<TextInput>(node).map_or(0, |r| r.input_kind() as u32);
    words[15] = geometry::resolved_text_align(store, node) as u32;
    nativeview_hash::xxh64_words(&words, 0)
}
