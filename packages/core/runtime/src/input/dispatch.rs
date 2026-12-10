//! Zero-allocation 4-stage input dispatch funnel on [`RuntimeInner`].

use nativeview_abi::{
    EventBatchBuf, InteractionEvent, NodeId, ScrollEvent, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::ext::input::{DefaultAction, Disposition};
use nativeview_layout::{CloseRequestAction, DynLayoutEngine, LaidOutScene};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::Scroll;

use super::{
    merge_disposition, sync_incoming_focus_event, InputDispatchOutcome, RuntimeInputCtx,
};
use crate::state::RuntimeInner;

#[inline]
fn sync_focus_batch(
    store: &NodeStore,
    mut scene: Option<&mut LaidOutScene<DynLayoutEngine>>,
    headless_focused: &mut Option<NodeId>,
    events: ValidatedEvents<'_>,
) -> bool {
    let mut changed = false;
    for ev in events.iter() {
        if ev.interaction() == Some(InteractionEvent::KeyDown)
            && let Some(sc) = scene.as_deref_mut()
        {
            sc.interaction_tracker_mut().reset_click_count();
        }
        changed |= sync_incoming_focus_event(store, scene.as_deref_mut(), headless_focused, &ev);
    }
    changed
}

impl RuntimeInner {
    /// Collects changed per-node `LayoutEvent::Layout` rects from the latest `commit_frame` and
    /// dispatches them through the runtime input funnel. Returns `true` when the attached app
    /// dirtied state. Zero steady-state allocations once scratch buffers are warm.
    pub(crate) fn dispatch_changed_layout_events(
        &mut self,
        changes: &ChangeSet,
        surface_id: SurfaceId,
        now_ms: u64,
    ) -> bool {
        if self.app.is_none() || self.state.scene.is_none() {
            return false;
        }
        let mut batch = std::mem::take(&mut self.state.layout_event_scratch);
        batch.clear();
        let ts = TimestampUs(now_ms.saturating_mul(1_000));
        {
            let (store, _, state) = self.split_store_and_state();
            if let Some(scene) = state.scene.as_mut() {
                scene.push_changed_layout_events(store, changes, surface_id, ts, &mut batch);
            }
        }
        let dirty = if batch.is_empty() {
            false
        } else {
            let outcome = self.dispatch_app_events_with_outcome(surface_id, batch.as_validated());
            self.state.needs_publish |= outcome.scene_dirty;
            outcome.dirty
        };
        self.state.layout_event_scratch = batch;
        dirty
    }

    /// Dispatches `events` through the complete runtime input funnel (pointer norms,
    /// `InputInterceptor`s, attached app, static #0 `CloseRequestAction`, dynamic
    /// `DefaultAction`s #1..N, and non-recursive synthetic follow-up). Zero steady-state
    /// allocations once scratch buffers are warm.
    ///
    /// Each raw pointer sample ends a segment that is resolved, dispatched and followed by the
    /// app's capture requests before the next sample resolves, so a capture requested from a
    /// `PointerDown` listener routes the batch's very next `PointerMove` (W3C: pending capture is
    /// processed before the pointer's next event). The `#0` close request still runs at most once
    /// per batch.
    pub(crate) fn dispatch_app_events_with_outcome(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
    ) -> InputDispatchOutcome {
        if self.app.is_none() {
            return InputDispatchOutcome::default();
        }
        let mut outcome = InputDispatchOutcome::default();
        let mut close_done = false;
        let mut rest = events;
        loop {
            let end = rest.iter().position(|ev| ev.is_raw_pointer()).map_or(rest.len(), |i| i + 1);
            let (part, tail) = rest.split_at(end);
            outcome = outcome.merge(self.dispatch_segment(surface_id, part, &mut close_done));
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        outcome
    }

    /// Resolves (stage 0), dispatches and applies the capture requests (stage 5) of one segment.
    fn dispatch_segment(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
        close_done: &mut bool,
    ) -> InputDispatchOutcome {
        let prepared = self.prepare_pointer_batch(events);
        let mut outcome = match prepared.batch {
            None => self.dispatch_normed_events_with_outcome(surface_id, events, close_done),
            Some(batch) => {
                let outcome = self.dispatch_normed_events_with_outcome(surface_id, batch.as_validated(), close_done);
                self.recycle_pointer_batch(batch);
                outcome
            }
        };
        self.apply_pointer_capture_requests();
        outcome.pointer = prepared.outcome;
        outcome.scene_dirty |= prepared.scene_dirty;
        outcome.gesture_pending = prepared.gesture_pending;
        outcome
    }

    fn dispatch_normed_events_with_outcome(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
        close_done: &mut bool,
    ) -> InputDispatchOutcome {
        let mut dirty = false;
        let mut scene_dirty = false;
        let mut disposition = Disposition::PassThrough;
        let mut prevent_default = false;
        self.state.input_synthetic_scratch.clear();

        // Stage 2: Pre-dispatch InputInterceptors (1 branch when empty; O(1) mask skip; 0-copy pass-through).
        let mut filtered = false;
        let mut took_filter_scratch = false;
        let mut filter_scratch = EventBatchBuf::new();
        if !self.state.input_interceptors.is_empty() {
            let any_match = events
                .iter()
                .any(|ev| self.state.input_interceptors.matches(&ev));
            if any_match {
                filter_scratch = std::mem::take(&mut self.state.input_filter_scratch);
                took_filter_scratch = true;
                let (store, _, state) = self.split_store_and_state();
                let mut cx = RuntimeInputCtx::new(
                    surface_id,
                    store,
                    state.scene.as_mut(),
                    &mut state.headless_focused,
                    &mut state.input_synthetic_scratch,
                );
                for (idx, ev) in events.iter().enumerate() {
                    if state.input_interceptors.matches(&ev) {
                        let d = state
                            .input_interceptors
                            .run(&ev, |hook| hook.intercept(&ev, &mut cx));
                        disposition = merge_disposition(disposition, d);
                        prevent_default |= cx.prevent_default;
                        cx.prevent_default = false;
                        if d.is_consumed() {
                            if !filtered {
                                filter_scratch.clear();
                                for prev in events.iter().take(idx) {
                                    filter_scratch.push_validated(prev);
                                }
                                filtered = true;
                            }
                            continue;
                        }
                    }
                    // Suppress interceptor-only `ScrollEvent::Snap` events before Stage 3 app
                    // dispatch when the target node does not subscribe to `ScrollEvent::Snap`.
                    if ev.scroll_event() == Some(ScrollEvent::Snap)
                        && !cx
                            .store()
                            .try_row::<Scroll>(ev.node())
                            .is_some_and(|s| s.listeners().contains(ScrollEvent::Snap))
                    {
                        if !filtered {
                            filter_scratch.clear();
                            for prev in events.iter().take(idx) {
                                filter_scratch.push_validated(prev);
                            }
                            filtered = true;
                        }
                        continue;
                    }
                    cx.sync_incoming_focus(&ev);
                    if filtered {
                        filter_scratch.push_validated(ev);
                    }
                }
                scene_dirty |= cx.scene_dirty;
                state.needs_publish |= cx.scene_dirty;
            } else {
                let (store, _, state) = self.split_store_and_state();
                let focus_changed =
                    sync_focus_batch(store, state.scene.as_mut(), &mut state.headless_focused, events);
                scene_dirty |= focus_changed;
                state.needs_publish |= focus_changed;
            }
        } else {
            let (store, _, state) = self.split_store_and_state();
            let focus_changed =
                sync_focus_batch(store, state.scene.as_mut(), &mut state.headless_focused, events);
            scene_dirty |= focus_changed;
            state.needs_publish |= focus_changed;
        }

        // Stage 3: App dispatch + static #0 CloseRequestAction + dynamic DefaultActions #1..N.
        let app_events = if filtered {
            filter_scratch.as_validated()
        } else {
            events
        };
        if !app_events.is_empty() {
            if self.state.default_actions.is_empty() {
                let (app_dirty, app_disp) = self.dispatch_app_fast_no_default_actions(app_events, close_done);
                dirty |= app_dirty;
                disposition = merge_disposition(disposition, app_disp);
            } else {
                let (app_dirty, da_scene_dirty, app_disp, da_prevent) =
                    self.dispatch_app_with_default_actions(surface_id, app_events, close_done);
                dirty |= app_dirty;
                scene_dirty |= da_scene_dirty;
                disposition = merge_disposition(disposition, app_disp);
                prevent_default |= da_prevent;
            }
        }

        if took_filter_scratch {
            self.state.input_filter_scratch = filter_scratch;
        }

        // Stage 4: Non-recursive synthetic follow-up dispatch (guaranteed O(1) stack & termination).
        if !self.state.input_synthetic_scratch.is_empty() {
            let mut synthetic = std::mem::take(&mut self.state.input_synthetic_scratch);
            if let Some(app) = self.app.as_mut() {
                dirty |= app.dispatch_events(synthetic.as_validated());
                let _ = app.take_close_request();
                let _ = app.take_unconsumed_key();
            }
            synthetic.clear();
            self.state.input_synthetic_scratch = synthetic;
        }

        if prevent_default && !disposition.prevents_default() {
            disposition = Disposition::ConsumedPreventDefault;
        }
        InputDispatchOutcome {
            dirty,
            scene_dirty,
            disposition,
            pointer: nativeview_layout::PointerOutcomeFlags::empty(),
            gesture_pending: false,
        }
    }

    /// Fast path when `default_actions` is empty: splits only on close-request keys and runs
    /// static `#0 CloseRequestAction` at most once per batch (`close_done`) against the last
    /// unconsumed close key (matching [`LaidOutScene::dispatch_routing_close_request`]).
    fn dispatch_app_fast_no_default_actions(
        &mut self,
        events: ValidatedEvents<'_>,
        close_done: &mut bool,
    ) -> (bool, Disposition) {
        if self.state.scene.is_none() {
            let Some(app) = self.app.as_mut() else {
                return (false, Disposition::PassThrough);
            };
            let dirty = app.dispatch_events(events);
            let close_req = app.take_close_request();
            let unconsumed_key = app.take_unconsumed_key();
            let disp = if dirty
                && !unconsumed_key
                && !close_req
                && events
                    .iter()
                    .any(|ev| ev.interaction() == Some(InteractionEvent::KeyDown))
            {
                Disposition::Consumed
            } else {
                Disposition::PassThrough
            };
            return (dirty, disp);
        }

        let mut dirty = false;
        let mut disposition = Disposition::PassThrough;
        let mut trigger = None;
        let mut ctx_menu_trigger = None;
        let mut rest = events;
        loop {
            let end = rest
                .iter()
                .position(|ev| ev.is_close_request_key_down() || ev.is_context_menu_key_down())
                .map_or(rest.len(), |i| i + 1);
            let (part, tail) = rest.split_at(end);
            let (part_dirty, close_req, unconsumed_key) = {
                let Some(app) = self.app.as_mut() else {
                    break;
                };
                let d = app.dispatch_events(part);
                (d, app.take_close_request(), app.take_unconsumed_key())
            };
            dirty |= part_dirty;
            if part_dirty
                && !unconsumed_key
                && !close_req
                && part
                    .iter()
                    .any(|e| e.interaction() == Some(InteractionEvent::KeyDown))
            {
                disposition = merge_disposition(disposition, Disposition::Consumed);
            }
            if let Some(key) = end.checked_sub(1).and_then(|last| part.get(last)) {
                if close_req && key.is_close_request_key_down() {
                    trigger = Some(key);
                } else if (unconsumed_key || !part_dirty) && key.is_context_menu_key_down() {
                    ctx_menu_trigger = Some(key);
                }
            }
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        if let Some(trigger) = trigger
            && !*close_done
        {
            let close_disp = {
                let scene = self.state.scene.as_ref().expect("checked scene.is_some()");
                CloseRequestAction(scene).run(&trigger, &mut self.state.close_request_batch)
            };
            if close_disp.is_consumed() {
                *close_done = true;
                disposition = merge_disposition(disposition, close_disp);
                let close_batch = std::mem::take(&mut self.state.close_request_batch);
                if let Some(app) = self.app.as_mut() {
                    dirty |= app.dispatch_events(close_batch.as_validated());
                    let _ = app.take_close_request();
                    let _ = app.take_unconsumed_key();
                }
                self.state.close_request_batch = close_batch;
            }
        }
        if let Some(key) = ctx_menu_trigger {
            let synthesized = {
                let (store, _, state) = self.split_store_and_state();
                state.scene.as_ref().is_some_and(|scene| {
                    scene.synthesize_context_menu_key(store, &key, &mut state.close_request_batch)
                })
            };
            if synthesized {
                disposition = merge_disposition(disposition, Disposition::Consumed);
                let ctx_batch = std::mem::take(&mut self.state.close_request_batch);
                if let Some(app) = self.app.as_mut() {
                    dirty |= app.dispatch_events(ctx_batch.as_validated());
                    let _ = app.take_close_request();
                    let _ = app.take_unconsumed_key();
                }
                self.state.close_request_batch = ctx_batch;
            }
        }
        (dirty, disposition)
    }

    /// Split-and-route funnel when dynamic `DefaultAction`s are registered:
    /// static `#0 CloseRequestAction` ALWAYS runs first on close-request keys (at most once per
    /// batch against the pre-layout scene snapshot) so dynamic `#1..N` actions never double-dismiss
    /// an open overlay ([INV:close-request-single-path]).
    fn dispatch_app_with_default_actions(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
        close_done: &mut bool,
    ) -> (bool, bool, Disposition, bool) {
        let da_mask = self.state.default_actions.kinds_mask();
        let da_scroll_mask = self.state.default_actions.scroll_kinds_mask();
        let mut dirty = false;
        let mut scene_dirty = false;
        let mut disposition = Disposition::PassThrough;
        let mut prevent_default = false;
        let mut close_dispatched = *close_done;
        let mut rest = events;

        loop {
            let end = rest
                .iter()
                .position(|ev| {
                    ev.is_close_request_key_down()
                        || ev.is_context_menu_key_down()
                        || ev.interaction().is_some_and(|k| da_mask.contains(k))
                        || ev.scroll_event().is_some_and(|k| da_scroll_mask.contains(k))
                })
                .map_or(rest.len(), |i| i + 1);
            let (part, tail) = rest.split_at(end);

            let (part_dirty, close_req, unconsumed_key) = {
                let Some(app) = self.app.as_mut() else {
                    break;
                };
                let d = app.dispatch_events(part);
                (d, app.take_close_request(), app.take_unconsumed_key())
            };
            dirty |= part_dirty;

            let boundary_ev = end.checked_sub(1).and_then(|last| part.get(last));
            let is_close_key = boundary_ev.is_some_and(|ev| ev.is_close_request_key_down());
            let is_key_down =
                boundary_ev.is_some_and(|ev| ev.interaction() == Some(InteractionEvent::KeyDown));
            let matches_da = boundary_ev.is_some_and(|ev| {
                ev.interaction().is_some_and(|k| da_mask.contains(k))
                    || ev.scroll_event().is_some_and(|k| da_scroll_mask.contains(k))
            });

            if part_dirty
                && !unconsumed_key
                && !close_req
                && (is_key_down
                    || part
                        .iter()
                        .any(|ev| ev.interaction() == Some(InteractionEvent::KeyDown)))
            {
                disposition = merge_disposition(disposition, Disposition::Consumed);
            }

            // Static #0 CloseRequestAction FIRST ([INV:close-request-single-path]): at most once
            // per batch because the scene is not re-laid out mid-batch; subsequent close keys in
            // the same batch neither double-close the same overlay nor prematurely trigger #1..N.
            let mut handled_by_close_request = false;
            if close_req && is_close_key && let Some(ev) = boundary_ev {
                if close_dispatched {
                    handled_by_close_request = true;
                } else if self.state.scene.is_some() {
                    let close_disp = {
                        let scene = self.state.scene.as_ref().expect("checked scene.is_some()");
                        CloseRequestAction(scene).run(&ev, &mut self.state.close_request_batch)
                    };
                    if close_disp.is_consumed() {
                        close_dispatched = true;
                        handled_by_close_request = true;
                        disposition = merge_disposition(disposition, close_disp);
                        let close_batch = std::mem::take(&mut self.state.close_request_batch);
                        if let Some(app) = self.app.as_mut() {
                            dirty |= app.dispatch_events(close_batch.as_validated());
                            let _ = app.take_close_request();
                            let _ = app.take_unconsumed_key();
                        }
                        self.state.close_request_batch = close_batch;
                    }
                }
            }

            // Built-in context-menu key (`ContextMenu` / `Shift+F10`): runs when unconsumed by the app.
            if !handled_by_close_request
                && (unconsumed_key || !part_dirty)
                && let Some(ev) = boundary_ev
                && ev.is_context_menu_key_down()
            {
                let synthesized = {
                    let (store, _, state) = self.split_store_and_state();
                    state.scene.as_ref().is_some_and(|scene| {
                        scene.synthesize_context_menu_key(store, &ev, &mut state.close_request_batch)
                    })
                };
                if synthesized {
                    handled_by_close_request = true;
                    disposition = merge_disposition(disposition, Disposition::Consumed);
                    let ctx_batch = std::mem::take(&mut self.state.close_request_batch);
                    if let Some(app) = self.app.as_mut() {
                        dirty |= app.dispatch_events(ctx_batch.as_validated());
                        let _ = app.take_close_request();
                        let _ = app.take_unconsumed_key();
                    }
                    self.state.close_request_batch = ctx_batch;
                }
            }

            // Dynamic DefaultActions #1..N AFTER #0 (non-KeyDown gated on `!part_dirty`).
            if !handled_by_close_request
                && matches_da
                && let Some(ev) = boundary_ev
            {
                let eligible = if is_key_down {
                    unconsumed_key || close_req
                } else {
                    !part_dirty
                };
                if eligible {
                    let (store, _, state) = self.split_store_and_state();
                    let mut cx = RuntimeInputCtx::new(
                        surface_id,
                        store,
                        state.scene.as_mut(),
                        &mut state.headless_focused,
                        &mut state.input_synthetic_scratch,
                    );
                    let d = state
                        .default_actions
                        .run(&ev, |hook| hook.run(&ev, &mut cx));
                    disposition = merge_disposition(disposition, d);
                    prevent_default |= cx.prevent_default;
                    scene_dirty |= cx.scene_dirty;
                    state.needs_publish |= cx.scene_dirty;
                }
            }

            if tail.is_empty() {
                break;
            }
            rest = tail;
        }

        *close_done = close_dispatched;
        (dirty, scene_dirty, disposition, prevent_default)
    }
}
