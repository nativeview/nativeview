//! Focus, grapheme-safe caret, BiDi visual navigation, multi-run range selection, and IME
//! composition/cursor-rect state for [`crate::SkiaBackend`] over `&NodeStore`.

use nve_abi::NodeId;
use nve_engine::{FocusRecoveryResult, LayoutRect};
use nve_layout::{is_subtree_closed_overlay, StoreLayoutEngine};
use nve_store::NodeStore;
use nve_tables::interaction::FocusModality;
use nve_tables::tables::{is_subtree_display_none, InputKind, TextInput, Typography};

/// Dirty summary returned by [`SkiaBackend::reconcile_focus_state`] for commit scene sync.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FocusReconcileOutcome {
    pub dirty: [Option<NodeId>; 2],
    pub layout_rerun: bool,
}

use crate::text::DEFAULT_FONT_WEIGHT;
use crate::text_grapheme::clamp_grapheme_boundary;
use crate::text_input::{
    compute_ime_cursor_rect, compute_text_input_inner_rect, compute_text_input_scroll_x,
    cursor_byte_index_at_local_x, is_multiline_node, is_secure_node, raw_text_input_value,
    selection_rects_for_range as compute_selection_rects,
};
use crate::SkiaBackend;

/// Active focus, caret, range selection, and IME composition state tracked by [`SkiaBackend`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextFocusState {
    pub focused_node: Option<NodeId>,
    pub caret_byte_index: usize,
    pub selection_anchor: usize,
    pub ime_preedit: Option<String>,
    pub ime_preedit_cursor: Option<(usize, usize)>,
    pub(crate) uncontrolled_value: Option<String>,
}

impl TextFocusState {
    #[inline]
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        if self.selection_anchor != self.caret_byte_index {
            Some((
                self.selection_anchor.min(self.caret_byte_index),
                self.selection_anchor.max(self.caret_byte_index),
            ))
        } else {
            None
        }
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    #[inline]
    pub fn focused_node(&self) -> Option<NodeId> {
        self.focus.focused_node
    }

    #[inline]
    pub fn focus_state(&self) -> &TextFocusState {
        &self.focus
    }

    #[inline]
    pub fn is_text_input(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id)
            && store
                .try_row::<TextInput>(node_id)
                .is_some_and(|t| t.input_kind() != InputKind::Hidden)
    }

    #[inline]
    pub fn is_secure_text_input(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id) && is_secure_node(store, node_id)
    }

    #[inline]
    pub fn is_multiline_text_input(&self, store: &NodeStore, node_id: NodeId) -> bool {
        store.is_live(node_id) && is_multiline_node(store, node_id)
    }

    pub fn text_input_value(&self, store: &NodeStore, node_id: NodeId) -> Option<String> {
        if !self.is_text_input(store, node_id) {
            return None;
        }
        if self.focus.focused_node == Some(node_id)
            && let Some(ref v) = self.focus.uncontrolled_value
        {
            return Some(v.clone());
        }
        Some(raw_text_input_value(store, node_id).to_owned())
    }

    pub fn cursor_index_at_x(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        logical_x: f32,
    ) -> Option<usize> {
        if !self.is_text_input(store, node_id) {
            return None;
        }
        let committed = self.text_input_value(store, node_id)?;
        let visual_rect = self.visual_rect_of(store, node_id)?;
        let font_size = store
            .try_row::<Typography>(node_id)
            .map(|t| t.font_size())
            .filter(|&s| s > 0.0)
            .unwrap_or(13.0);
        let text_rect = compute_text_input_inner_rect(store, node_id, visual_rect, font_size);
        let is_secure = is_secure_node(store, node_id);
        let scroll_x = if self.focus.focused_node == Some(node_id) {
            compute_text_input_scroll_x(
                self.text_engine.as_ref(),
                &committed,
                self.focus.caret_byte_index,
                font_size,
                DEFAULT_FONT_WEIGHT,
                is_secure,
                text_rect.width,
            )
        } else {
            0.0
        };
        let local_x = logical_x - text_rect.x + scroll_x;
        Some(cursor_byte_index_at_local_x(
            self.text_engine.as_ref(),
            &committed,
            font_size,
            DEFAULT_FONT_WEIGHT,
            is_secure,
            local_x,
        ))
    }

    pub fn selection_rects_for_range(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        start: usize,
        end: usize,
    ) -> Vec<LayoutRect> {
        let Some(committed) = self.text_input_value(store, node_id) else {
            return Vec::new();
        };
        let Some(visual_rect) = self.visual_rect_of(store, node_id) else {
            return Vec::new();
        };
        let font_size = store
            .try_row::<Typography>(node_id)
            .map(|t| t.font_size())
            .filter(|&s| s > 0.0)
            .unwrap_or(13.0);
        let text_rect = compute_text_input_inner_rect(store, node_id, visual_rect, font_size);
        let is_secure = is_secure_node(store, node_id);
        let scroll_x = compute_text_input_scroll_x(
            self.text_engine.as_ref(),
            &committed,
            self.focus.caret_byte_index,
            font_size,
            DEFAULT_FONT_WEIGHT,
            is_secure,
            text_rect.width,
        );
        compute_selection_rects(
            self.text_engine.as_ref(),
            &committed,
            start,
            end,
            font_size,
            DEFAULT_FONT_WEIGHT,
            is_secure,
            text_rect,
            scroll_x,
        )
    }

    pub fn ime_cursor_rect(&self, store: &NodeStore) -> Option<LayoutRect> {
        let id = self.focus.focused_node?;
        let committed = self.text_input_value(store, id)?;
        let visual_rect = self.visual_rect_of(store, id)?;
        let font_size = store
            .try_row::<Typography>(id)
            .map(|t| t.font_size())
            .filter(|&s| s > 0.0)
            .unwrap_or(13.0);
        let text_rect = compute_text_input_inner_rect(store, id, visual_rect, font_size);
        Some(compute_ime_cursor_rect(
            self.text_engine.as_ref(),
            &committed,
            self.focus.caret_byte_index,
            self.focus.ime_preedit.as_deref(),
            font_size,
            DEFAULT_FONT_WEIGHT,
            is_secure_node(store, id),
            text_rect,
            self.viewport.scale_factor,
        ))
    }

    pub fn set_focused_node(&mut self, store: &NodeStore, node_id: Option<NodeId>) {
        self.set_focused_node_with_modality(store, node_id, FocusModality::Programmatic);
    }

    /// Records the most recent user-initiated input modality (`Pointer` or `Keyboard`),
    /// driving `:focus-visible` for programmatic focus transitions and unmount recovery.
    #[inline]
    pub fn record_input_modality(&mut self, modality: FocusModality) {
        self.layout_tree.scene_mut().record_input_modality(modality);
    }

    /// Drains the focus transition produced by post-commit focus reconciliation:
    /// `(previous_focused, next_focused, focus_visible)`.
    #[inline]
    pub fn take_focus_transition(&mut self) -> Option<(Option<NodeId>, Option<NodeId>, bool)> {
        self.layout_tree.scene_mut().take_focus_transition()
    }

    /// Updates both text focus state and [`InteractionTracker`] focus (`:focus` vs
    /// `:focus-visible`) with zero heap allocations, dirtying all changed nodes in `CompositorScene`.
    pub fn set_focused_node_with_modality(
        &mut self,
        store: &NodeStore,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) {
        let _ = self.layout_tree.scene_mut().take_focus_transition();
        let node_id = node_id.filter(|&id| {
            store.is_live(id)
                && !is_subtree_display_none(store, id)
                && !is_subtree_closed_overlay(store, id)
                && !nve_engine::is_subtree_disabled(store, id)
        });
        let prev = self.focus.focused_node;
        let prev_tracker = self.layout_tree.interaction_tracker().focused();
        let prev_modality = self.layout_tree.interaction_tracker().focus_modality();
        if prev == node_id
            && prev_tracker == node_id
            && (node_id.is_none() || prev_modality == modality)
        {
            return;
        }
        if prev != node_id {
            self.focus = TextFocusState {
                focused_node: node_id,
                caret_byte_index: node_id
                    .and_then(|id| self.text_input_value(store, id))
                    .map_or(0, |s| s.len()),
                selection_anchor: node_id
                    .and_then(|id| self.text_input_value(store, id))
                    .map_or(0, |s| s.len()),
                ime_preedit: None,
                ime_preedit_cursor: None,
                uncontrolled_value: None,
            };
        }
        let mut dirty = [NodeId::ROOT; 4];
        let mut n = 0usize;
        let mut push_unique = |id: NodeId| {
            if n < dirty.len() && !dirty[..n].contains(&id) {
                dirty[n] = id;
                n += 1;
            }
        };
        if prev != node_id {
            if let Some(p) = prev {
                push_unique(p);
            }
            if let Some(cur) = node_id {
                push_unique(cur);
            }
        }
        for &id in self
            .layout_tree
            .scene_mut()
            .set_focus_in_store(store, node_id, modality)
        {
            push_unique(id);
        }
        if n > 0 {
            let needs_para_layout = self
                .layout_tree
                .scene()
                .paragraphs()
                .is_some_and(|p| !p.dirty_layout_paragraphs().is_empty());
            if needs_para_layout {
                let _ = self.layout_tree.scene_mut().recompute_layout(store);
                self.sync_frame_hooks(store, &dirty[..n]);
                self.sync_full_scene(store);
            } else {
                self.sync_frame_hooks(store, &dirty[..n]);
                self.update_scene_paint_nodes(store, &dirty[..n]);
            }
        }
    }

    /// Returns the owning paragraph root for an inline node `id` (O(1) via `ParagraphStore`).
    #[inline]
    pub fn owner_paragraph(&self, id: NodeId) -> Option<NodeId> {
        self.layout_tree
            .scene()
            .paragraphs()
            .and_then(|p| p.owner_paragraph(id))
    }

    /// Returns the concatenated UTF-8 text of paragraph root `paragraph_id`.
    #[inline]
    pub fn paragraph_text<'a>(&'a self, store: &'a NodeStore, paragraph_id: NodeId) -> Option<&'a str> {
        self.layout_tree
            .scene()
            .paragraphs()
            .and_then(|p| p.paragraph_text_str(store, paragraph_id))
    }

    /// Computes the viewport-space visual bounding rectangle of inline node `inline_id` inside
    /// `paragraph_id` (used by AccessKit and inline focus inspection).
    pub fn inline_node_bounds(
        &self,
        store: &NodeStore,
        paragraph_id: NodeId,
        inline_id: NodeId,
    ) -> Option<LayoutRect> {
        let para_rect = self.visual_rect_of(store, paragraph_id)?;
        let (cl, ct, cr, _) = nve_layout::paragraph_content_insets(store, paragraph_id, para_rect.width);
        let content_w = (para_rect.width - cl - cr).max(0.0);
        let paras = self.layout_tree.scene().paragraphs()?;
        let view = paras.paragraph_view(store, paragraph_id)?;
        let local = self
            .text_engine
            .inline_node_bounds(&view, content_w, inline_id, store)?;
        Some(LayoutRect {
            x: para_rect.x + cl + local.x,
            y: para_rect.y + ct + local.y,
            width: local.width,
            height: local.height,
        })
    }

    pub fn set_caret_and_selection(
        &mut self,
        store: &NodeStore,
        caret: usize,
        anchor: usize,
    ) {
        if let Some(id) = self.focus.focused_node
            && let Some(val) = self.text_input_value(store, id)
        {
            self.focus.caret_byte_index = clamp_grapheme_boundary(&val, caret);
            self.focus.selection_anchor = clamp_grapheme_boundary(&val, anchor);
            self.update_scene_paint_nodes(store, &[id]);
        }
    }

    pub fn set_ime_preedit(
        &mut self,
        store: &NodeStore,
        preedit: Option<String>,
        cursor: Option<(usize, usize)>,
    ) {
        self.focus.ime_preedit = preedit.filter(|s| !s.is_empty());
        self.focus.ime_preedit_cursor = cursor;
        if let Some(id) = self.focus.focused_node {
            self.update_scene_paint_nodes(store, &[id]);
        }
    }

    pub fn set_uncontrolled_text_input(
        &mut self,
        store: &NodeStore,
        value: Option<String>,
        caret_byte_index: usize,
    ) {
        let clamped = match value.as_deref() {
            Some(v) => clamp_grapheme_boundary(v, caret_byte_index),
            None => self.focus.focused_node.map_or(0, |id| {
                clamp_grapheme_boundary(raw_text_input_value(store, id), caret_byte_index)
            }),
        };
        self.focus.uncontrolled_value = value;
        self.focus.caret_byte_index = clamped;
        self.focus.selection_anchor = clamped;
        if let Some(id) = self.focus.focused_node {
            self.update_scene_paint_nodes(store, &[id]);
        }
    }

    pub(crate) fn reconcile_focus_state(&mut self, store: &NodeStore) -> FocusReconcileOutcome {
        let (recovery, layout_rerun) = self
            .layout_tree
            .scene_mut()
            .reconcile_focus_after_commit(store);
        match recovery {
            FocusRecoveryResult::Moved { previous, next, .. } => {
                let end_caret = self.text_input_value(store, next).map_or(0, |s| s.len());
                self.focus = TextFocusState {
                    focused_node: Some(next),
                    caret_byte_index: end_caret,
                    selection_anchor: end_caret,
                    ime_preedit: None,
                    ime_preedit_cursor: None,
                    uncontrolled_value: None,
                };
                let prev_live = previous.filter(|&p| p != next && store.is_live(p));
                let mut hook_buf = [NodeId::ROOT; 2];
                let mut hook_len = 0;
                if let Some(p) = prev_live {
                    hook_buf[hook_len] = p;
                    hook_len += 1;
                }
                hook_buf[hook_len] = next;
                hook_len += 1;
                self.sync_frame_hooks(store, &hook_buf[..hook_len]);
                FocusReconcileOutcome {
                    dirty: [prev_live, Some(next)],
                    layout_rerun,
                }
            }
            FocusRecoveryResult::Cleared { previous } => {
                self.focus = TextFocusState::default();
                let prev_live = store.is_live(previous).then_some(previous);
                if let Some(p) = prev_live {
                    self.sync_frame_hooks(store, &[p]);
                }
                FocusReconcileOutcome {
                    dirty: [prev_live, None],
                    layout_rerun,
                }
            }
            FocusRecoveryResult::Unchanged => {
                let Some(id) = self
                    .focus
                    .focused_node
                    .or_else(|| self.layout_tree.interaction_tracker().focused())
                else {
                    return FocusReconcileOutcome::default();
                };
                if self.focus.focused_node == Some(id) && store.is_live(id) {
                    if self.is_text_input(store, id) {
                        if !raw_text_input_value(store, id).is_empty() {
                            self.focus.uncontrolled_value = None;
                        }
                        let current_val = self
                            .focus
                            .uncontrolled_value
                            .as_deref()
                            .unwrap_or_else(|| raw_text_input_value(store, id));
                        self.focus.caret_byte_index =
                            clamp_grapheme_boundary(current_val, self.focus.caret_byte_index);
                        self.focus.selection_anchor =
                            clamp_grapheme_boundary(current_val, self.focus.selection_anchor);
                    } else {
                        self.focus.caret_byte_index = 0;
                        self.focus.selection_anchor = 0;
                        self.focus.ime_preedit = None;
                        self.focus.ime_preedit_cursor = None;
                        self.focus.uncontrolled_value = None;
                    }
                }
                FocusReconcileOutcome::default()
            }
        }
    }
}
