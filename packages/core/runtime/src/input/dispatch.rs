//! Zero-allocation 4-stage input dispatch funnel on [`RuntimeInner`].

use nativeview_abi::{EventBatchBuf, InteractionEvent, NodeId, SurfaceId, ValidatedEvents};
use nativeview_engine::ext::input::{
    annotate_pointer_norms, needs_pointer_norms, DefaultAction, Disposition,
};
use nativeview_layout::{CloseRequestAction, DynLayoutEngine, LaidOutScene};
use nativeview_store::NodeStore;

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
        changed |= sync_incoming_focus_event(store, scene.as_deref_mut(), headless_focused, &ev);
    }
    changed
}

impl RuntimeInner {
    /// Dispatches `events` through the complete runtime input funnel (pointer norms,
    /// `InputInterceptor`s, attached app, static #0 `CloseRequestAction`, dynamic
    /// `DefaultAction`s #1..N, and non-recursive synthetic follow-up). Zero steady-state
    /// allocations once scratch buffers are warm.
    pub(crate) fn dispatch_app_events_with_outcome(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
    ) -> InputDispatchOutcome {
        if self.app.is_none() {
            return InputDispatchOutcome::default();
        }
        if self.state.scene.is_none() || !needs_pointer_norms(events) {
            return self.dispatch_normed_events_with_outcome(surface_id, events);
        }
        let mut scratch = std::mem::take(&mut self.state.pointer_norm_scratch);
        scratch.clear();
        scratch.extend_from_validated(events);
        {
            let (store, _, state) = self.split_store_and_state();
            if let Some(scene) = state.scene.as_ref() {
                annotate_pointer_norms(store, &mut scratch, &scene.pointer_geometry(store));
            }
        }
        let outcome = self.dispatch_normed_events_with_outcome(surface_id, scratch.as_validated());
        self.state.pointer_norm_scratch = scratch;
        outcome
    }

    fn dispatch_normed_events_with_outcome(
        &mut self,
        surface_id: SurfaceId,
        events: ValidatedEvents<'_>,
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
            let mask = self.state.input_interceptors.kinds_mask();
            let any_match = events
                .iter()
                .any(|ev| ev.interaction().is_some_and(|k| mask.contains(k)));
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
                    let matched = ev.interaction().is_some_and(|k| mask.contains(k));
                    if matched {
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
                let (app_dirty, app_disp) = self.dispatch_app_fast_no_default_actions(app_events);
                dirty |= app_dirty;
                disposition = merge_disposition(disposition, app_disp);
            } else {
                let (app_dirty, da_scene_dirty, app_disp, da_prevent) =
                    self.dispatch_app_with_default_actions(surface_id, app_events);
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
        }
    }

    /// Fast path when `default_actions` is empty: splits only on close-request keys and runs
    /// static `#0 CloseRequestAction` at most once per batch against the last unconsumed close key
    /// (matching [`LaidOutScene::dispatch_routing_close_request`]).
    fn dispatch_app_fast_no_default_actions(
        &mut self,
        events: ValidatedEvents<'_>,
    ) -> (bool, Disposition) {
        let Some(app) = self.app.as_mut() else {
            return (false, Disposition::PassThrough);
        };
        let state = &mut self.state;
        let Some(scene) = state.scene.as_ref() else {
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
        };

        let mut dirty = false;
        let mut disposition = Disposition::PassThrough;
        let mut trigger = None;
        let mut rest = events;
        loop {
            let end = rest
                .iter()
                .position(|ev| ev.is_close_request_key_down())
                .map_or(rest.len(), |i| i + 1);
            let (part, tail) = rest.split_at(end);
            let part_dirty = app.dispatch_events(part);
            let close_req = app.take_close_request();
            let unconsumed_key = app.take_unconsumed_key();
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
            if close_req
                && let Some(key) = end.checked_sub(1).and_then(|last| part.get(last))
                && key.is_close_request_key_down()
            {
                trigger = Some(key);
            }
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        if let Some(trigger) = trigger {
            let close_disp = CloseRequestAction(scene).run(&trigger, &mut state.close_request_batch);
            if close_disp.is_consumed() {
                disposition = merge_disposition(disposition, close_disp);
                dirty |= app.dispatch_events(state.close_request_batch.as_validated());
                let _ = app.take_close_request();
                let _ = app.take_unconsumed_key();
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
    ) -> (bool, bool, Disposition, bool) {
        let da_mask = self.state.default_actions.kinds_mask();
        let mut dirty = false;
        let mut scene_dirty = false;
        let mut disposition = Disposition::PassThrough;
        let mut prevent_default = false;
        let mut close_dispatched = false;
        let mut rest = events;

        loop {
            let end = rest
                .iter()
                .position(|ev| {
                    ev.is_close_request_key_down()
                        || ev.interaction().is_some_and(|k| da_mask.contains(k))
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
            let matches_da =
                boundary_ev.is_some_and(|ev| ev.interaction().is_some_and(|k| da_mask.contains(k)));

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

        (dirty, scene_dirty, disposition, prevent_default)
    }
}
