//! [`EditHandler`] of a region.

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::editing::TextFocusState;
use nativeview_engine::{LayoutRect, TextExchange};
use nativeview_layout::{
    A11yEditOp, EditCtx, EditHandler, EditImeEvent, EditKeyInput, EditKeyOutcome, EditOutcome,
    TextMeasurer,
};
use nativeview_store::NodeStore;

use crate::region::{RegionSelection, TextCommand, TextPlace, TextRegion, region_fields};

use super::super::handler::{clicked, ime_in_field, sync_field};
use super::super::ops::{cancel_preedit_and_emit, sanitize_pasted_multiline};
use super::{
    RegionState, TextRegionEditor, ask, in_order, is_read_only, keys, place_at, report, select,
    selection, sync, text_in, text_of,
};

impl EditHandler for TextRegionEditor {
    fn handles_node(&self, store: &NodeStore, node: NodeId) -> bool {
        store.has::<TextRegion>(node)
    }

    fn on_focus_changed(&self, store: &NodeStore, prev: Option<NodeId>, next: Option<NodeId>) {
        if prev == next {
            return;
        }
        let mut st = self.controller.lock_state();
        let next = next.filter(|&id| store.has::<TextRegion>(id));
        if st.region.node.is_none() && next.is_none() {
            return;
        }
        let mut repaint = std::mem::take(&mut st.region.repaint);
        repaint.extend(st.region.selected.iter().map(|s| s.0));
        if st.region.node.is_some() {
            repaint.extend(st.focus.focused_node);
        }
        st.region = RegionState {
            node: next,
            repaint,
            ..RegionState::default()
        };
        if let Some(region) = next {
            st.focus = TextFocusState::default();
            sync(&mut st, store, region);
        }
        st.bump_focus_gen();
    }

    fn on_commit_sync(&self, store: &NodeStore, focused: NodeId) {
        let mut st = self.controller.lock_state();
        if st.region.node != Some(focused) || !store.has::<TextRegion>(focused) {
            return;
        }
        if let Some(field) = st.focus.focused_node {
            sync_field(&mut st, store, field);
        }
        sync(&mut st, store, focused);
    }

    fn reset_edit_state(&self) {
        // The state is that of the fields, who reset it.
    }

    fn node_value(&self, _store: &NodeStore, _node: NodeId) -> Option<String> {
        None
    }

    fn selection_bytes(&self, _node: NodeId) -> Option<(usize, usize)> {
        None
    }

    fn selected_text(&self, store: &NodeStore, node: NodeId) -> Option<String> {
        let st = self.controller.lock_state();
        let range = selection(&st).filter(|r| st.region.node == Some(node) && !r.is_caret())?;
        let fields = region_fields(store, node);
        Some(text_in(&st, store, &fields, range))
    }

    fn is_composing(&self) -> bool {
        // The handler of the fields says so.
        false
    }

    fn cancel_composition(
        &self,
        node: NodeId,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> bool {
        let mut st = self.controller.lock_state();
        let Some(field) = st
            .focus
            .focused_node
            .filter(|_| st.region.node == Some(node))
        else {
            return false;
        };
        st.region.repaint.push(field);
        cancel_preedit_and_emit(&mut st, out, surface_id, field, timestamp)
    }

    fn caret_node(&self, node: NodeId) -> Option<NodeId> {
        let st = self.controller.lock_state();
        st.focus
            .focused_node
            .filter(|_| st.region.node == Some(node))
    }

    fn ime_cursor_rect(
        &self,
        store: &NodeStore,
        node: NodeId,
        visual_rect: LayoutRect,
        scale_factor: f32,
        text_measurer: &dyn TextMeasurer,
    ) -> Option<LayoutRect> {
        let field = self.caret_node(node)?;
        self.controller
            .ime_cursor_rect(store, field, visual_rect, scale_factor, text_measurer)
    }

    fn handle_ime(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        event: EditImeEvent<'_>,
    ) -> EditOutcome {
        let mut st = self.controller.lock_state();
        let Some(now) = selection(&st).filter(|_| !is_read_only(ctx.store, node)) else {
            return EditOutcome::default();
        };
        let fields = region_fields(ctx.store, node);
        let range = in_order(&fields, now);
        let apart = range.anchor.field != range.focus.field;
        let changed = EditOutcome {
            handled: true,
            visual_changed: true,
        };
        match event {
            // A dead key or a dictation brings text without composing it first.
            EditImeEvent::Commit(text) if apart || text.contains('\n') => {
                cancel_preedit_and_emit(
                    &mut st,
                    ctx.events,
                    ctx.surface_id,
                    now.focus.field,
                    ctx.timestamp,
                );
                ask(ctx, node, TextCommand::Insert, range, text);
                return changed;
            }
            // Composed text goes into one field, so the app deletes the selection first.
            EditImeEvent::Preedit { text, .. } if apart && !text.is_empty() => {
                ask(ctx, node, TextCommand::Delete, range, "");
                let start = RegionSelection::caret(range.anchor);
                select(&mut st, ctx.store, &fields, start);
            }
            _ => {}
        }
        let Some(field) = st.focus.focused_node else {
            return EditOutcome::default();
        };
        let out = ime_in_field(&mut st, ctx, field, event);
        if out.visual_changed {
            st.region.repaint.push(field);
        }
        out
    }

    fn handle_key(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        _visual_rect: LayoutRect,
        key: EditKeyInput<'_>,
        clipboard: &mut dyn TextExchange,
    ) -> EditKeyOutcome {
        let mut st = self.controller.lock_state();
        keys::handle_key(&mut st, ctx, node, key, clipboard)
    }

    fn handle_pointer_down(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        x: f32,
        y: f32,
        _visual_rect: LayoutRect,
        click_count: u32,
    ) -> bool {
        let mut st = self.controller.lock_state();
        if st.region.node != Some(node) {
            return false;
        }
        st.goal_x = None;
        let fields = region_fields(ctx.store, node);
        let Some(place) = place_at(&mut st, ctx, &fields, x, y) else {
            return false;
        };
        let value = text_of(&st, ctx.store, place.field);
        let (range, drags) = clicked(value, place.offset as usize, click_count);
        let at = |offset: usize| TextPlace::new(place.field, offset as u32);
        st.region.dragging = drags;
        let range = RegionSelection {
            anchor: at(range.start),
            focus: at(range.end),
        };
        let changed = select(&mut st, ctx.store, &fields, range);
        if changed {
            report(&st, ctx, node);
        }
        changed
    }

    fn handle_pointer_move(
        &self,
        ctx: &mut EditCtx<'_>,
        focused: Option<NodeId>,
        x: f32,
        y: f32,
        _visual_rect: Option<LayoutRect>,
    ) -> Option<NodeId> {
        let mut st = self.controller.lock_state();
        let region = st.region.node.filter(|_| st.region.dragging)?;
        if focused != Some(region) {
            st.region.dragging = false;
            return None;
        }
        let fields = region_fields(ctx.store, region);
        let focus = place_at(&mut st, ctx, &fields, x, y)?;
        let anchor = selection(&st)?.anchor;
        if !select(
            &mut st,
            ctx.store,
            &fields,
            RegionSelection { anchor, focus },
        ) {
            return None;
        }
        report(&st, ctx, region);
        Some(region)
    }

    fn clear_pointer_drag(&self) {
        self.controller.lock_state().region.dragging = false;
    }

    fn is_dragging_selection(&self) -> bool {
        self.controller.lock_state().region.dragging
    }

    fn handle_a11y_edit(
        &self,
        ctx: &mut EditCtx<'_>,
        node: NodeId,
        op: A11yEditOp<'_>,
    ) -> Option<EditOutcome> {
        let A11yEditOp::ReplaceSelectedText(text) = op else {
            return None;
        };
        let st = self.controller.lock_state();
        let now = selection(&st).filter(|_| st.region.node == Some(node))?;
        if is_read_only(ctx.store, node) {
            return Some(EditOutcome::default());
        }
        let range = in_order(&region_fields(ctx.store, node), now);
        ask(
            ctx,
            node,
            TextCommand::Paste,
            range,
            &sanitize_pasted_multiline(text),
        );
        Some(EditOutcome {
            handled: true,
            visual_changed: false,
        })
    }

    fn take_repaint(&self, repaint: &mut dyn FnMut(NodeId)) {
        let nodes = std::mem::take(&mut self.controller.lock_state().region.repaint);
        nodes.into_iter().for_each(repaint);
    }

    fn sync_geometry_events(
        &self,
        store: &NodeStore,
        focused: Option<NodeId>,
        rect_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scale_factor: f32,
        text_measurer: &dyn TextMeasurer,
        surface_id: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) {
        let Some(region_node) = focused.filter(|&id| self.handles_node(store, id)) else {
            return;
        };
        let Some(field) = self.caret_node(region_node) else {
            return;
        };
        self.controller.sync_geometry_events(
            store,
            Some(field),
            rect_of,
            scale_factor,
            text_measurer,
            surface_id,
            timestamp,
            out,
        );
    }
}
