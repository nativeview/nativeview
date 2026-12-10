//! The trackpad stage: an untargeted OS `Magnify` / `Rotate` sample (`RAW_POINTER`, see
//! `nativeview_abi::EventBatchBuf::push_magnify_raw`) is hit-tested at its focal point, fed to
//! the installed gesture engine, and delivered to the hit as a targeted interaction event when it
//! or an ancestor listens. A sample outside the topmost modal reaches nothing, not even the
//! engine ([`PointerOutcomeFlags::MODAL_BARRIER`]). Like pointer
//! resolution it is split into a read-only [`TrackpadProbe`] and the mutating
//! [`LaidOutScene::apply_trackpad`]; zero heap allocations.

use nativeview_abi::{EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, ValidatedEvent};
use nativeview_engine::ext::gesture::TrackpadSample;
use nativeview_engine::ext::input::has_ancestor_listener;
use nativeview_store::NodeStore;

use super::engine::GestureEngineCx;
use super::{HitOverrides, PointerHitTest, PointerOutcomeFlags, PointerResolution, SceneOverridesHit};
use crate::scene::LaidOutScene;
use crate::StoreLayoutEngine;

/// The read-only half of trackpad resolution.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackpadProbe {
    /// The deepest interaction target under the focal point (`None` behind a modal).
    pub hit: Option<NodeId>,
    /// The deepest painted node under the focal point (`None` behind a modal).
    pub painted: Option<NodeId>,
    /// The focal point lies outside the topmost modal: the sample reaches nothing.
    pub modal_barrier: bool,
}

impl TrackpadProbe {
    /// Probes raw trackpad sample `ev` (`None` for any other event) against `hit`.
    pub fn new<L: StoreLayoutEngine>(
        scene: &LaidOutScene<L>,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        hit: &impl PointerHitTest,
    ) -> Option<Self> {
        if !ev.is_raw_trackpad() {
            return None;
        }
        let (x, y) = (ev.x(), ev.y());
        let painted = hit.hit_painted(store, x, y);
        if scene.topmost_modal().is_some()
            && scene.top_layer_press_at(store, painted, |ro| hit.overlay_contains(store, ro, x, y)).modal_barrier
        {
            return Some(Self { modal_barrier: true, ..Self::default() });
        }
        Some(Self { hit: hit.hit_interaction(store, x, y), painted, modal_barrier: false })
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Resolves raw trackpad sample `ev` against the scene's own hit test, appending the engine's
    /// gesture events and the targeted `Magnify` / `Rotate` to `out` (`None` when `ev` is not a
    /// raw trackpad sample). `extra_emit` kinds are delivered even without a listener.
    pub fn resolve_trackpad(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: EventSet<InteractionEvent>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = TrackpadProbe::new(self, store, ev, self)?;
        Some(self.apply_trackpad(store, ev, &probe, extra_emit, out))
    }

    /// [`Self::resolve_trackpad`] hit-testing through live animated transforms, layout rect
    /// overrides and top-layer promotion ([`HitOverrides`], `SurfaceRuntime`'s publish overrides).
    pub fn resolve_trackpad_with_overrides(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: EventSet<InteractionEvent>,
        ov: impl HitOverrides,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = TrackpadProbe::new(self, store, ev, &SceneOverridesHit { scene: &*self, ov: &ov })?;
        Some(self.apply_trackpad(store, ev, &probe, extra_emit, out))
    }

    /// Applies probed raw trackpad sample `ev`: the installed engine sees it (and may arbitrate),
    /// then the hit receives the targeted event when it or an ancestor listens. A sample the
    /// modal barrier blocked does neither.
    pub fn apply_trackpad(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        probe: &TrackpadProbe,
        extra_emit: EventSet<InteractionEvent>,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let mut r = PointerResolution { painted: probe.painted, ..PointerResolution::default() };
        if probe.modal_barrier {
            r.outcome = PointerOutcomeFlags::MODAL_BARRIER;
            return r;
        }
        if let Some(engine) = self.gesture_engine.as_mut()
            && let Some(sample) = TrackpadSample::from_event(ev)
        {
            let mut cx = GestureEngineCx::new(store, ev.surface(), self.gesture, self.viewport, &self.gestures);
            cx.hit = probe.hit;
            cx.painted = probe.painted;
            engine.on_trackpad(&mut cx, &sample, out);
            let requests = cx.requests;
            self.apply_engine_requests(store, ev.surface(), ev.timestamp(), &requests, out, &mut r);
        }
        let (Some(target), Some(kind)) = (probe.hit, ev.interaction()) else {
            return r;
        };
        if extra_emit.contains(kind) || has_ancestor_listener(store, target, kind) {
            match out.try_push_resolved_trackpad(ev, target, EventFlags::EMPTY) {
                Ok(()) => r.outcome.insert(PointerOutcomeFlags::TARGETED),
                Err(_) => r.truncated = true,
            }
        }
        r
    }
}
