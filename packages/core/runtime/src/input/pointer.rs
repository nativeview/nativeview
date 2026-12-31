//! Stage 0 (pointer and trackpad resolution), stage 1 (what events lack) and stage 5 (app capture requests) of
//! the runtime input funnel, plus the live OS gesture settings.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    EventBatchBuf, InteractionEvent, ScrollEvent, SurfaceId, TimestampUs, ValidatedEvent, ValidatedEvents,
};
use nativeview_engine::ext::input::{
    annotate_focus_visible, annotate_pointer_norms, has_ancestor_listener, needs_focus_visible, needs_pointer_norms,
};
use nativeview_engine::tracker::PointerCaptureRequests;
use nativeview_layout::{PointerOutcomeFlags, ScrollInputKind, ScrollTouchPhase};
use nativeview_store::NodeStore;

use super::focus::observe_modality;
use crate::builder::RuntimeError;
use crate::publish::PublishHitOverrides;
use crate::state::{RuntimeInner, SurfaceState};
use crate::surface::SurfaceRuntime;

/// What stages 0 and 1 produced for one batch.
pub(crate) struct PreparedPointers {
    /// The batch to dispatch (raw samples resolved, norms annotated); `None`: dispatch as is.
    pub(crate) batch: Option<EventBatchBuf>,
    pub(crate) outcome: PointerOutcomeFlags,
    /// A pseudo-state (`:hover` / `:active`) or a core scroll drag changed the scene: republish.
    pub(crate) scene_dirty: bool,
    /// A core gesture needs frames (a long press to arm, a fling to animate).
    pub(crate) gesture_pending: bool,
}

impl SurfaceState {
    /// Whether `ev` says that something hidden scrolled. Nobody did that: the system resets a scroll view without a size.
    fn is_hidden_scroll(&self, store: &NodeStore, ev: &ValidatedEvent<'_>) -> bool {
        ev.scroll_event().is_some() && self.scene.as_ref().is_some_and(|scene| scene.is_hidden(store, ev.node()))
    }
}

impl RuntimeInner {
    /// Resolves `events`' raw pointer and scrub samples against the scene (dropped on headless surfaces)
    /// and annotates target-local norms and focus that came from keys. Leaves out that something hidden scrolled.
    /// Zero-copy when the batch has neither of these nor events that lack an annotation.
    pub(crate) fn prepare_pointer_batch(&mut self, events: ValidatedEvents<'_>) -> PreparedPointers {
        let raw = events.iter().any(|ev| ev.is_raw_pointer());
        let has_scrub = events.iter().any(|ev| ev.is_scrub_pointer());
        let has_wheel = events
            .iter()
            .any(|ev| ev.interaction() == Some(InteractionEvent::Wheel) && !ev.node().is_null());
        let has_scene = self.state.scene.is_some();
        let mut prepared = PreparedPointers {
            batch: None,
            outcome: PointerOutcomeFlags::empty(),
            scene_dirty: false,
            gesture_pending: false,
        };
        let (store, _, state) = self.split_store_and_state();
        let scrolls_hidden = events.iter().any(|ev| state.is_hidden_scroll(store, &ev));
        let marked_after = state
            .scene
            .as_mut()
            .map(|scene| observe_modality(scene, events))
            .filter(|&before| needs_focus_visible(before, events));
        if !raw
            && !has_scrub
            && !has_wheel
            && !scrolls_hidden
            && marked_after.is_none()
            && !(has_scene && needs_pointer_norms(events))
        {
            return prepared;
        }
        let mut out = std::mem::take(&mut state.pointer_scratch);
        out.clear();
        if raw || has_scrub || has_wheel || scrolls_hidden {
            let extra_emit = state.input_interceptors.kinds_mask();
            let watch_snap = state
                .input_interceptors
                .scroll_kinds_mask()
                .contains(ScrollEvent::Snap);
            let hit_overrides = PublishHitOverrides::of(
                &state.publish_overrides,
                &state.override_buffers,
                &state.top_layer_shadow,
                state.hit_overrides_source_id,
                state.hit_overrides_epoch,
            );
            for ev in events.iter() {
                if scrolls_hidden && state.is_hidden_scroll(store, &ev) {
                    continue;
                }
                if ev.is_raw_trackpad() {
                    if let Some(scene) = state.scene.as_mut() {
                        let r = match &hit_overrides {
                            Some(ov) => scene.resolve_trackpad_with_overrides(store, &ev, extra_emit, ov, &mut out),
                            None => scene.resolve_trackpad(store, &ev, extra_emit, &mut out),
                        };
                        if let Some(r) = r {
                            prepared.outcome.insert(r.outcome);
                            prepared.scene_dirty |= r.changed || r.scrolled;
                            prepared.gesture_pending |= r.animating;
                        }
                    }
                } else if ev.is_raw_pointer() {
                    if let Some(scene) = state.scene.as_mut() {
                        let res = match &hit_overrides {
                            Some(ov) => {
                                scene.resolve_pointer_with_overrides(store, &ev, extra_emit, ov, &mut out)
                            }
                            None => scene.resolve_pointer_with_extra(store, &ev, extra_emit, &mut out),
                        };
                        if let Some(r) = res {
                            prepared.outcome.insert(r.outcome);
                            prepared.scene_dirty |= r.changed || r.scrolled;
                            prepared.gesture_pending |= r.animating;
                            if !scene.last_physics_snapped_nodes().is_empty() {
                                scene.push_scroll_snap_events(
                                    store,
                                    ev.surface(),
                                    ev.timestamp(),
                                    scene.last_physics_snapped_nodes(),
                                    watch_snap,
                                    &mut out,
                                );
                                scene.clear_physics_snapped_nodes();
                            }
                        }
                    }
                } else if ev.is_scrub_pointer() {
                    if let Some(scene) = state.scene.as_mut() {
                        let r = scene.resolve_scrub_pointer(store, &ev, extra_emit, &mut out);
                        prepared.outcome.insert(r.outcome);
                        prepared.scene_dirty |= r.changed;
                    }
                } else if ev.interaction() == Some(InteractionEvent::Wheel) && !ev.node().is_null() {
                    let has_wheel_listener = extra_emit.contains(InteractionEvent::Wheel)
                        || has_ancestor_listener(store, ev.node(), InteractionEvent::Wheel);
                    if has_wheel_listener {
                        // Let app/interceptor `Wheel` listeners run first in Stage 3; native
                        // `apply_scroll_chain` runs right after only if `prevent_default()` was
                        // not called, avoiding double-scrolling or leaking vertical scroll.
                        out.push_validated(ev);
                    } else if let Some(scene) = state.scene.as_mut() {
                        let o = scene.apply_scroll_chain(
                            store,
                            ev.node(),
                            ev.delta_x(),
                            ev.delta_y(),
                            ScrollInputKind::SmoothPixels {
                                phase: ScrollTouchPhase::None,
                                timestamp_ms: ev.timestamp().0 / 1_000,
                            },
                        );
                        if o.consumed_x || o.consumed_y || o.any_visual_changed {
                            prepared.outcome.insert(PointerOutcomeFlags::CONSUMED);
                        }
                        prepared.scene_dirty |= o.any_visual_changed;
                        prepared.gesture_pending |= o.active_physics;
                        scene.push_scroll_events(
                            store,
                            ev.surface(),
                            ev.timestamp(),
                            scene.last_scroll_chain_clamped_changed(),
                            &mut out,
                        );
                        if !scene.last_physics_snapped_nodes().is_empty() {
                            scene.push_scroll_snap_events(
                                store,
                                ev.surface(),
                                ev.timestamp(),
                                scene.last_physics_snapped_nodes(),
                                watch_snap,
                                &mut out,
                            );
                            scene.clear_physics_snapped_nodes();
                        }
                    }
                } else {
                    out.push_validated(ev);
                }
            }
            if raw {
                prepared.gesture_pending |= state.scene.as_ref().is_some_and(|s| !s.gesture_demand(0).is_idle());
            }
        } else {
            out.extend_from_validated(events);
        }
        if let Some(before) = marked_after {
            annotate_focus_visible(before, &mut out);
        }
        if let Some(scene) = state.scene.as_ref()
            && needs_pointer_norms(out.as_validated())
        {
            if state.top_layer_shadow.is_active()
                || state.override_buffers.rects_active()
                || state.publish_overrides.has_transform_overrides()
            {
                let (overrides, buf) = (&state.publish_overrides, &state.override_buffers);
                let geo = scene.pointer_geometry_with_overrides(
                    store,
                    |id, base| overrides.resolve_transform(id, base),
                    |id, base| buf.resolve_rect(id, base),
                    |id| state.top_layer_shadow.promoted_box(id),
                );
                annotate_pointer_norms(store, &mut out, &geo);
            } else {
                annotate_pointer_norms(store, &mut out, &scene.pointer_geometry(store));
            }
        }
        state.needs_publish |= prepared.scene_dirty;
        prepared.batch = Some(out);
        prepared
    }

    /// Fires due core gesture deadlines (long press → `pointercancel` + `ContextMenu`) and, after
    /// a physics step (`stepped`), reports momentum `ScrollEvent::Scroll`s; both reach the app
    /// like input. Returns `true` when dispatched events dirtied app state. Zero allocations once
    /// the scratch batch is warm.
    pub(crate) fn tick_gesture_events(&mut self, surface_id: SurfaceId, now_ms: u64, stepped: bool) -> bool {
        if self.app.is_none() || self.state.scene.is_none() {
            return false;
        }
        let mut out = std::mem::take(&mut self.state.gesture_scratch);
        out.clear();
        let (store, _, state) = self.split_store_and_state();
        if let Some(scene) = state.scene.as_mut() {
            let r = scene.tick_gestures(store, surface_id, now_ms, &mut out);
            state.needs_publish |= r.changed || r.scrolled;
            let ts = TimestampUs(now_ms.saturating_mul(1_000));
            if stepped {
                scene.push_scroll_events(store, surface_id, ts, scene.last_physics_clamped_changed(), &mut out);
            }
            if !scene.last_physics_snapped_nodes().is_empty() {
                let watch_snap = state
                    .input_interceptors
                    .scroll_kinds_mask()
                    .contains(ScrollEvent::Snap);
                scene.push_scroll_snap_events(
                    store,
                    surface_id,
                    ts,
                    scene.last_physics_snapped_nodes(),
                    watch_snap,
                    &mut out,
                );
                scene.clear_physics_snapped_nodes();
            }
        }
        let mut dirtied = false;
        if !out.is_empty() {
            let outcome = self.dispatch_app_events_with_outcome(surface_id, out.as_validated());
            self.state.needs_render |= outcome.dirty;
            self.state.needs_publish |= outcome.scene_dirty;
            dirtied = outcome.dirty;
        }
        self.state.gesture_scratch = out;
        dirtied
    }

    /// Drains any pending `LaidOutScene::last_physics_snapped_nodes()` (for example after
    /// `set_scroll_reduced_motion(true)`) and dispatches them immediately through the input
    /// funnel so `ScrollEvent::Snap` and Stage 2 interceptors fire without waiting for a tick.
    pub(crate) fn dispatch_pending_scroll_snaps(
        &mut self,
        surface_id: SurfaceId,
        now_ms: u64,
    ) -> bool {
        let has_snaps = self
            .state
            .scene
            .as_ref()
            .is_some_and(|s| !s.last_physics_snapped_nodes().is_empty());
        if !has_snaps {
            return false;
        }
        if self.app.is_none() {
            if let Some(scene) = self.state.scene.as_mut() {
                scene.clear_physics_snapped_nodes();
            }
            return false;
        }
        let mut out = std::mem::take(&mut self.state.gesture_scratch);
        out.clear();
        let (store, _, state) = self.split_store_and_state();
        if let Some(scene) = state.scene.as_mut() {
            let ts = TimestampUs(now_ms.saturating_mul(1_000));
            let watch_snap = state
                .input_interceptors
                .scroll_kinds_mask()
                .contains(ScrollEvent::Snap);
            scene.push_scroll_snap_events(
                store,
                surface_id,
                ts,
                scene.last_physics_snapped_nodes(),
                watch_snap,
                &mut out,
            );
            scene.clear_physics_snapped_nodes();
        }
        let mut changed = false;
        if !out.is_empty() {
            let outcome = self.dispatch_app_events_with_outcome(surface_id, out.as_validated());
            self.state.needs_render |= outcome.dirty;
            self.state.needs_publish |= outcome.scene_dirty;
            changed = outcome.dirty || outcome.scene_dirty;
        }
        self.state.gesture_scratch = out;
        changed
    }

    /// Returns a prepared batch's buffer for reuse.
    #[inline]
    pub(crate) fn recycle_pointer_batch(&mut self, batch: EventBatchBuf) {
        self.state.pointer_scratch = batch;
    }

    /// Stage 5: the app's W3C `setPointerCapture` / `releasePointerCapture` calls become pending
    /// captures (applied before each pointer's next sample; invalid requests are dropped, as W3C
    /// throws on them).
    pub(crate) fn apply_pointer_capture_requests(&mut self) {
        let Some(app) = self.app.as_mut() else {
            return;
        };
        let reqs = PointerCaptureRequests::collect(|sink| app.drain_pointer_capture_requests(sink));
        if reqs.is_empty() {
            return;
        }
        let (store, _, state) = self.split_store_and_state();
        if let Some(scene) = state.scene.as_mut() {
            for r in reqs.as_slice() {
                let _ = scene.request_pointer_capture(store, *r);
            }
        }
    }
}

impl SurfaceRuntime {
    /// Installs the host's live OS gesture settings (`0` fields keep the `GESTURE_POLICY`
    /// defaults; `None` restores every default). Hosts call it once and on every OS change.
    pub fn set_gesture_settings(&self, settings: Option<NvGestureSettings>) -> Result<(), RuntimeError> {
        let resolved = settings.unwrap_or_default().resolved();
        self.with_write(|inner| {
            inner.state.gesture = resolved;
            if let Some(app) = inner.app.as_mut() {
                app.set_gesture_settings(resolved);
            }
            if let Some(scene) = inner.state.scene.as_mut() {
                scene.set_gesture_settings(resolved);
            }
            Ok(())
        })
    }

    /// The resolved gesture settings in effect.
    pub fn gesture_settings(&self) -> Result<NvGestureSettings, RuntimeError> {
        self.with_write(|inner| Ok(inner.state.gesture))
    }
}
