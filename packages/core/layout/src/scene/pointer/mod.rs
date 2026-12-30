//! Core pointer resolution: one host-agnostic stage that turns untargeted raw pointer samples
//! (`EventFlags::RAW_POINTER`, see `nativeview_abi::EventBatchBuf::push_pointer_raw`) into the
//! targeted W3C Pointer Events stream every app sees, on every host.
//!
//! Per sample the stage runs, in order:
//! 1. **Top-layer press** (primary `PointerDown`): the HTML "hide popovers until" walk
//!    ([`super::top_layer_press`]) emits the light-dismiss `close` events; a press outside the
//!    topmost modal is swallowed ([`PointerOutcomeFlags::MODAL_BARRIER`]) until it ends.
//! 2. **Hit-test / capture**: a captured pointer targets its capture node; otherwise the deepest
//!    interaction target ([`PointerHitTest`]). Captures are W3C: pending targets
//!    (`InteractionTracker::pointers_mut`) switch before the pointer's next sample, emitting
//!    `LostPointerCapture` / `GotPointerCapture`; touch and pen capture their down target
//!    implicitly; a `capture_on_primary_down` owner ([`nativeview_engine::ext::input::capture_owner`])
//!    claims the pointer ([`PointerOutcomeFlags::CLAIMED`]).
//! 3. **`PointerTable` + tracker**: `:hover` follows the primary hover-capable pointer, `:active`
//!    and `Press` the primary pointer only; a contact beyond the table's capacity is refused
//!    ([`PointerOutcomeFlags::REFUSED`]) with a `PointerCancel`.
//! 4. **Synthesis**: non-bubbling `PointerLeave` / `PointerEnter` transitions, the targeted
//!    pointer event, capture changes, and `Press` on a primary release over the press chain.
//!
//! Resolution is split in two so a hit tester may borrow the scene (or the backend owning it):
//! [`PointerProbe::new`] reads (hits, top-layer decision, capture owner) and
//! [`LaidOutScene::apply_pointer`] mutates the tracker. [`LaidOutScene::resolve_pointer`] runs
//! both against the scene's own hit test (`SurfaceRuntime`); the Skia backend probes with its
//! paint-accurate hit test. Zero heap allocations in steady state.

mod arbitration;
mod capture;
mod engine;
mod geometry;
mod gesture;
mod resolve;
mod scrub;
mod scrollbar;
mod trackpad;

pub(crate) use scrollbar::ScrollbarDrag;
use scrollbar::ScrollbarHit;

use nativeview_abi::{
    is_raw_pointer_kind, EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvEvent,
    PointerEventInput, SurfaceId, TimestampUs, ValidatedEvent, ValidatedEvents,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::transform::Transform2D;

pub use engine::{CoreArenaView, GestureEngine, GestureEngineCx};
pub use trackpad::TrackpadProbe;
pub use geometry::{SceneGeometry, SceneGeometryWithOverrides, SceneGeometryWithTransform};
pub use nativeview_abi::runtime::PointerOutcomeFlags;

use super::{HitOverrides, LaidOutScene, ResolvedOverlay, TopLayerPress, TransformOverrides};
use crate::StoreLayoutEngine;

/// The geometry queries the stage needs. Backends with paint-accurate state (live animated
/// transforms, the painted stacking plan) implement it over their own hit test.
pub trait PointerHitTest {
    /// The deepest interaction target at `(x, y)`.
    fn hit_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    /// The deepest painted node at `(x, y)`, unfiltered (the top-layer press hit).
    fn hit_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId>;
    /// Single-walk combined probe returning `(painted, interaction)` in one reverse paint-order
    /// traversal when both are needed (e.g. `PointerDown`).
    #[inline]
    fn hit_painted_and_interaction(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> (Option<NodeId>, Option<NodeId>) {
        (self.hit_painted(store, x, y), self.hit_interaction(store, x, y))
    }
    /// Whether `(x, y)` lies inside the (transform-aware) box of open overlay `ro`.
    fn overlay_contains(&self, store: &NodeStore, ro: ResolvedOverlay, x: f32, y: f32) -> bool;
    /// Resolves live animated / publish-time `Transform2D` overrides for `id` (defaults to `base`).
    #[inline]
    fn resolve_transform(&self, _id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        base
    }
    /// Resolves live animated / publish-time layout rect overrides for `id` (defaults to `base`).
    #[inline]
    fn resolve_rect(&self, _id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        base
    }
}

/// [`PointerHitTest`] adapter over [`LaidOutScene`] resolving live publish-time overrides
/// ([`HitOverrides`]: `nv.motion` transforms and rects, promotions, clip overrides).
struct SceneOverridesHit<'a, L: StoreLayoutEngine, O> {
    scene: &'a LaidOutScene<L>,
    ov: O,
}

impl<L: StoreLayoutEngine, O: HitOverrides> PointerHitTest for SceneOverridesHit<'_, L, O> {
    #[inline]
    fn hit_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.scene
            .hit_test_where_with_overrides(store, x, y, &self.ov, |id| {
                self.scene.is_interaction_target(store, id)
            })
    }

    #[inline]
    fn hit_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.scene.hit_test_where_with_overrides(store, x, y, &self.ov, |_| true)
    }

    #[inline]
    fn hit_painted_and_interaction(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> (Option<NodeId>, Option<NodeId>) {
        let first_painted = core::cell::Cell::new(None);
        let hit = self
            .scene
            .hit_test_where_with_overrides(store, x, y, &self.ov, |id| {
                if first_painted.get().is_none() {
                    first_painted.set(Some(id));
                }
                self.scene.is_interaction_target(store, id)
            });
        (first_painted.get(), hit)
    }

    #[inline]
    fn overlay_contains(&self, store: &NodeStore, ro: ResolvedOverlay, x: f32, y: f32) -> bool {
        self.scene.overlay_contains_point_with_transform(store, ro, x, y, |id, base| {
            self.ov.resolve_transform(id, base)
        })
    }

    #[inline]
    fn resolve_transform(&self, id: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        self.ov.resolve_transform(id, base)
    }

    #[inline]
    fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.ov.resolve_rect(id, base)
    }
}

impl<L: StoreLayoutEngine> PointerHitTest for LaidOutScene<L> {
    #[inline]
    fn hit_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_interaction(store, x, y)
    }

    #[inline]
    fn hit_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_painted(store, x, y)
    }

    #[inline]
    fn hit_painted_and_interaction(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> (Option<NodeId>, Option<NodeId>) {
        let first_painted = core::cell::Cell::new(None);
        let hit = self.hit_test_where(store, x, y, |id| {
            if first_painted.get().is_none() {
                first_painted.set(Some(id));
            }
            self.is_interaction_target(store, id)
        });
        (first_painted.get(), hit)
    }

    #[inline]
    fn overlay_contains(&self, store: &NodeStore, ro: ResolvedOverlay, x: f32, y: f32) -> bool {
        self.overlay_contains_point(store, ro, x, y)
    }
}

/// What one raw sample resolved to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PointerResolution {
    /// `NV_POINTER_OUTCOME_*` bits for the host.
    pub outcome: PointerOutcomeFlags,
    /// A pseudo-state (`:hover`, `:active`) changed: republish / repaint.
    pub changed: bool,
    /// The change re-ran layout (state rules patching the box).
    pub relayout: bool,
    /// Primary release over the press chain: the `Press` target.
    pub clicked: Option<NodeId>,
    /// Primary press or release W3C click count (`detail`, `>= 1` when set; `0` otherwise).
    pub click_count: u32,
    /// The sample's pointer is captured after it (the capture target).
    pub capture: Option<NodeId>,
    /// Primary button-0 `Down`: the deepest painted node (hosts reuse it for press focus).
    pub painted: Option<NodeId>,
    /// A core scroll drag moved a scroll container: republish / repaint.
    pub scrolled: bool,
    /// Scroll physics (fling, rubber band) is animating after the sample: keep ticking.
    pub animating: bool,
    /// A resolved event did not fit the output batch (past its `u32` limits): `out` is
    /// incomplete.
    pub truncated: bool,
}

/// The read-only half of resolution (see the module docs).
#[derive(Debug, Clone, Copy)]
pub struct PointerProbe {
    /// Active pointer identity (device type + pointer ID).
    pub key: PointerKey,
    /// The sample's kind: one of [`is_raw_pointer_kind`].
    pub phase: InteractionEvent,
    /// The pointer button of a `Down` / `Up` (`0` = primary).
    pub button: u8,
    /// Sample horizontal viewport coordinate in logical points.
    pub x: f32,
    /// Sample vertical viewport coordinate in logical points.
    pub y: f32,
    /// Monotonic microsecond event timestamp.
    pub timestamp: TimestampUs,
    /// The deepest interaction target (`None` while captured, for `Cancel` / `Leave`).
    pub hit: Option<NodeId>,
    /// Primary `Down`: the deepest painted node (hosts reuse it for press focus).
    pub painted: Option<NodeId>,
    /// Any `Down` while a gesture engine is installed: the deepest painted node, where the engine
    /// looks for gesture nodes (a second finger, a secondary button).
    pub engine_painted: Option<NodeId>,
    /// The valid capture the sample routes to (pending capture applied, invalid targets dropped).
    pub capture: Option<NodeId>,
    /// `Down`: the declarative `capture_on_primary_down` owner of the hit.
    pub owner: Option<NodeId>,
    /// Primary `Down`: the top-layer decision (its closes are already in the output batch); any
    /// other `Down` while a modal is open: the modal-barrier decision (no closes).
    pub press: Option<TopLayerPress>,
    /// Primary `Down` on an overlay scrollbar thumb/track when `overlay_scrollbars` is enabled.
    pub(super) scrollbar_hit: Option<ScrollbarHit>,
}

impl PointerProbe {
    /// Probes raw sample `ev` (`None` when it is not a raw pointer sample) against `scene`'s
    /// tracker and `hit`, appending the top-layer light-dismiss `close` events to `out`.
    pub fn new<L: StoreLayoutEngine>(
        scene: &LaidOutScene<L>,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        hit: &impl PointerHitTest,
        out: &mut EventBatchBuf,
    ) -> Option<Self> {
        if !ev.is_raw_pointer() {
            return None;
        }
        let phase = ev.interaction().filter(|&k| is_raw_pointer_kind(k))?;
        let key = PointerKey::new(PointerType::try_from_u8(ev.pointer_type())?, ev.pointer_id());
        let (x, y) = (ev.x(), ev.y());
        let mut probe = Self {
            key,
            phase,
            button: ev.pointer_button(),
            x,
            y,
            timestamp: ev.timestamp(),
            hit: None,
            painted: None,
            engine_painted: None,
            capture: None,
            owner: None,
            press: None,
            scrollbar_hit: None,
        };
        let owns_scrollbar = scene.scrollbar_drag.is_some_and(|d| d.key == key);
        let uncaptured_mouse_release = owns_scrollbar
            && phase == InteractionEvent::PointerMove
            && key.kind == PointerType::Mouse
            && (ev.pointer_buttons() & 1) == 0;
        let held_scrub = scene.scrub_trigger.is_some() && scene.interaction.scrub().owns(key);
        if phase != InteractionEvent::PointerDown
            && ((owns_scrollbar && !uncaptured_mouse_release)
                || scene.gestures.get(key).is_some_and(|a| a.taken_over())
                || held_scrub)
        {
            // On hovering scrollbar drag release, resolve `hit` so `:hover` re-syncs immediately.
            if owns_scrollbar && phase == InteractionEvent::PointerUp && probe.button == 0 && key.kind.hovers() {
                probe.hit = hit.hit_interaction(store, x, y);
            }
            // A long press or secondary button-down that opened a menu scrubs it with the same contact.
            if held_scrub {
                probe.hit = hit.hit_interaction(store, x, y);
            }
            // An overlay scrollbar drag, core gesture, or held menu scrub owns the contact.
            return Some(probe);
        }
        let tracker = &scene.interaction;
        probe.capture = tracker
            .pointers()
            .get(key)
            .map(|s| s.pending_capture)
            .filter(|&n| scene.is_capture_target(store, n));
        let begins = phase == InteractionEvent::PointerDown && probe.button == 0;
        let hits = match phase {
            InteractionEvent::PointerDown => begins || probe.capture.is_none(),
            InteractionEvent::PointerMove => probe.capture.is_none(),
            InteractionEvent::PointerUp => true,
            _ => false,
        };
        let down = phase == InteractionEvent::PointerDown;
        let primary = begins && tracker.pointers().would_be_primary(key);
        let modal = down && scene.topmost_modal().is_some();
        let secondary_ctx = probe.button == 2
            && scene.menu_trigger.is_some()
            && (down || (!scene.context_menu_on_secondary_down && phase == InteractionEvent::PointerUp));
        let need_painted = primary || modal || secondary_ctx || (down && scene.gesture_engine.is_some());
        // One combined walk serves both `hit` and `painted` (focus, top layer, gesture engine).
        let painted = if hits && need_painted {
            let (p, h) = hit.hit_painted_and_interaction(store, x, y);
            probe.hit = h;
            p
        } else if hits {
            probe.hit = hit.hit_interaction(store, x, y);
            None
        } else if need_painted {
            hit.hit_painted(store, x, y)
        } else {
            None
        };
        if begins {
            probe.owner = probe
                .hit
                .and_then(|h| nativeview_engine::ext::input::capture_owner(store, h))
                .filter(|&o| !scene.is_subtree_disabled(store, o));
        }
        if primary {
            probe.painted = painted;
            let press = scene.top_layer_press_at(store, painted, |ro| hit.overlay_contains(store, ro, x, y));
            for node in press.light_dismissed(scene.open_overlays()) {
                out.push_custom_with_flags(ev.surface(), node, ev.timestamp(), "close", &[], EventFlags::NO_BUBBLE);
            }
            probe.press = Some(press);
            if scene.overlay_scrollbars && !press.modal_barrier {
                probe.scrollbar_hit = scene.probe_scrollbar_hit_with_overrides(
                    store,
                    painted,
                    x,
                    y,
                    |id, base| hit.resolve_transform(id, base),
                    |id, base| hit.resolve_rect(id, base),
                );
            }
        } else {
            if secondary_ctx {
                probe.painted = painted;
            }
            if modal {
                // A second contact or another button behind a modal is barred too (no light dismiss:
                // only the primary press dismisses).
                probe.press = Some(scene.top_layer_press_at(store, painted, |ro| hit.overlay_contains(store, ro, x, y)));
            }
        }
        if down && scene.gesture_engine.is_some() {
            probe.engine_painted = painted;
        }
        Some(probe)
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Whether `node` may hold pointer capture: connected and not in a disabled subtree.
    #[inline]
    pub fn is_capture_target(&self, store: &NodeStore, node: NodeId) -> bool {
        !node.is_null() && store.is_connected(node) && !self.is_subtree_disabled(store, node)
    }

    /// The top-layer press decision over the open overlays for press hit `painted`.
    pub fn top_layer_press_at(
        &self,
        store: &NodeStore,
        painted: Option<NodeId>,
        contains: impl Fn(ResolvedOverlay) -> bool,
    ) -> TopLayerPress {
        super::top_layer_press(
            self.open_overlays(),
            self.topmost_modal(),
            painted,
            |node, ancestor| nativeview_engine::is_within_subtree(store, node, ancestor),
            |&ro| contains(ro),
        )
    }

    /// Resolves raw sample `ev` against the scene's own hit test, appending the targeted events
    /// to `out` (`None` when `ev` is not a raw pointer sample).
    pub fn resolve_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        self.resolve_pointer_with_extra(store, ev, nativeview_abi::EventSet::EMPTY, out)
    }

    /// [`Self::resolve_pointer`] also emitting any interaction kinds in `extra_emit` (such as
    /// those watched by pre-dispatch runtime `InputInterceptor`s).
    pub fn resolve_pointer_with_extra(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: nativeview_abi::EventSet<InteractionEvent>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = PointerProbe::new(self, store, ev, self, out)?;
        Some(self.apply_pointer_with_extra(store, ev, &probe, extra_emit, out))
    }

    /// [`Self::resolve_pointer_with_extra`] resolving live animated / publish-time transforms
    /// through `resolve_transform` (e.g. `SurfaceRuntime`'s active `nv.motion` overrides).
    pub fn resolve_pointer_with_transform(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: nativeview_abi::EventSet<InteractionEvent>,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        self.resolve_pointer_with_overrides(store, ev, extra_emit, TransformOverrides(resolve_transform), out)
    }

    /// [`Self::resolve_pointer_with_extra`] resolving every live publish-time override of `ov`
    /// ([`HitOverrides`]; e.g. `SurfaceRuntime`'s `RectShadow` glides and promoted top-layer
    /// nodes).
    pub fn resolve_pointer_with_overrides(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        extra_emit: nativeview_abi::EventSet<InteractionEvent>,
        ov: impl HitOverrides,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = PointerProbe::new(self, store, ev, &SceneOverridesHit { scene: &*self, ov: &ov }, out)?;
        Some(self.apply_pointer_with_overrides(
            store,
            ev,
            &probe,
            extra_emit,
            |id, base| ov.resolve_transform(id, base),
            |id, base| ov.resolve_rect(id, base),
            out,
        ))
    }

    /// [`Self::resolve_pointer`] of a [`with_mouse_sample`] sample.
    pub fn resolve_mouse(
        &mut self,
        store: &NodeStore,
        kind: InteractionEvent,
        x: f32,
        y: f32,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        with_mouse_sample(kind, x, y, |ev| self.resolve_pointer(store, ev, out)).unwrap_or_default()
    }
}

/// Hands `f` the raw sample a host's `push_pointer_raw` carries for the mouse (pointer id 1, no
/// modifiers) pressing / releasing its primary button (`Down` / `Up`), hovering (`Move`),
/// leaving or cancelling at finite `(x, y)`, validated in place (no batch, zero allocations):
/// test drivers, benches and headless tools resolve it through the same stage as every host.
pub fn with_mouse_sample<R>(kind: InteractionEvent, x: f32, y: f32, f: impl FnOnce(&ValidatedEvent<'_>) -> R) -> R {
    let buttons = u16::from(kind == InteractionEvent::PointerDown);
    let ev = NvEvent::pointer(PointerEventInput {
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SurfaceId::ROOT, NodeId::NULL, TimestampUs::ZERO, kind, x, y)
    });
    let rec = [ev.with_flags(ev.flags.union(EventFlags::RAW_POINTER))];
    #[expect(clippy::expect_used, reason = "a finite mouse sample of a raw pointer kind always validates")]
    let batch = ValidatedEvents::validate(&rec, &[]).expect("valid raw mouse sample");
    #[expect(clippy::expect_used, reason = "the batch holds the one sample")]
    f(&batch.get(0).expect("one sample"))
}
