//! Stage 0 (pointer resolution), stage 1 (pointer norms) and stage 5 (app capture requests) of
//! the runtime input funnel, plus the live OS gesture settings.

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs, ValidatedEvents};
use nativeview_engine::ext::input::{annotate_pointer_norms, needs_pointer_norms};
use nativeview_engine::tracker::{PointerCaptureRequest, MAX_ACTIVE_POINTERS};
use nativeview_layout::PointerOutcomeFlags;

use crate::builder::RuntimeError;
use crate::state::RuntimeInner;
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

impl RuntimeInner {
    /// Resolves `events`' raw pointer samples against the scene (dropped on headless surfaces)
    /// and annotates target-local norms. Zero-copy when the batch has neither raw samples nor
    /// pointer events lacking a norm.
    pub(crate) fn prepare_pointer_batch(&mut self, events: ValidatedEvents<'_>) -> PreparedPointers {
        let raw = events.iter().any(|ev| ev.is_raw_pointer());
        let has_scene = self.state.scene.is_some();
        let mut prepared = PreparedPointers {
            batch: None,
            outcome: PointerOutcomeFlags::empty(),
            scene_dirty: false,
            gesture_pending: false,
        };
        if !raw && !(has_scene && needs_pointer_norms(events)) {
            return prepared;
        }
        let mut out = std::mem::take(&mut self.state.pointer_scratch);
        out.clear();
        let (store, _, state) = self.split_store_and_state();
        if raw {
            for ev in events.iter() {
                if !ev.is_raw_pointer() {
                    out.push_validated(ev);
                } else if let Some(scene) = state.scene.as_mut()
                    && let Some(r) = scene.resolve_pointer(store, &ev, &mut out)
                {
                    prepared.outcome.insert(r.outcome);
                    prepared.scene_dirty |= r.changed || r.scrolled;
                    prepared.gesture_pending |= r.animating;
                }
            }
            prepared.gesture_pending |= state.scene.as_ref().is_some_and(|s| !s.gesture_demand(0).is_idle());
        } else {
            out.extend_from_validated(events);
        }
        if let Some(scene) = state.scene.as_ref()
            && needs_pointer_norms(out.as_validated())
        {
            annotate_pointer_norms(store, &mut out, &scene.pointer_geometry(store));
        }
        state.needs_publish |= prepared.scene_dirty;
        prepared.batch = Some(out);
        prepared
    }

    /// Fires due core gesture deadlines (long press → `pointercancel` + `ContextMenu`) and, after
    /// a physics step (`stepped`), reports momentum `ScrollEvent::Scroll`s; both reach the app
    /// like input. Zero allocations once the scratch batch is warm.
    pub(crate) fn tick_gesture_events(&mut self, surface_id: SurfaceId, now_ms: u64, stepped: bool) {
        if self.app.is_none() || self.state.scene.is_none() {
            return;
        }
        let mut out = std::mem::take(&mut self.state.gesture_scratch);
        out.clear();
        let (store, _, state) = self.split_store_and_state();
        if let Some(scene) = state.scene.as_mut() {
            let r = scene.tick_gestures(store, surface_id, now_ms, &mut out);
            state.needs_publish |= r.changed || r.scrolled;
            if stepped {
                let scene = &*scene;
                let ts = TimestampUs(now_ms.saturating_mul(1_000));
                scene.push_scroll_events(store, surface_id, ts, scene.last_physics_clamped_changed(), &mut out);
            }
        }
        if !out.is_empty() {
            let outcome = self.dispatch_app_events_with_outcome(surface_id, out.as_validated());
            self.state.needs_render |= outcome.dirty;
            self.state.needs_publish |= outcome.scene_dirty;
        }
        self.state.gesture_scratch = out;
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
        let mut reqs = [PointerCaptureRequest::default(); MAX_ACTIVE_POINTERS];
        let mut n = 0;
        app.drain_pointer_capture_requests(&mut |r| {
            if n < reqs.len() {
                reqs[n] = r;
                n += 1;
            }
        });
        if n == 0 {
            return;
        }
        let (store, _, state) = self.split_store_and_state();
        if let Some(scene) = state.scene.as_mut() {
            for r in &reqs[..n] {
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
