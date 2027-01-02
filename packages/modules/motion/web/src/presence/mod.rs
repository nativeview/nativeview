//! Pure-WAAPI presence animations for [`crate::MotionWebSystem`] (`nv.res.presence`).
//!
//! Entering, exiting, and returning (an interrupted exit) each run one Web Animations API
//! animation (`element.animate(...)`, id [`PRESENCE_ANIMATION_ID`]) built by [`plan_presence`],
//! with non-overlapping in-flight entry channels preserved on a layered carry-over track
//! (`PRESENCE_CARRY_ANIMATION_ID`). No per-frame script runs: the browser plays every frame.

#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use nativeview_abi::hash::HashMap;
use nativeview_backend_web::WebSystemCommitCtx;
use nativeview_motion::engine::ChannelValues;
use nativeview_motion::{
    read_presence_motion, settle_exit, Animations, ExitToken, Motion, PresenceMotion, StartingPose,
};
use nativeview_store::{NodeId, NodeStore};

#[cfg(target_arch = "wasm32")]
mod dom;
mod plan;
#[cfg(target_arch = "wasm32")]
mod pop_pin;
#[cfg(test)]
mod tests;

pub use plan::{
    plan_presence, PresenceAction, PresenceFill, PresenceInputs, PresenceKeyframe, PresenceRecord,
    PresenceSegment, SAFETY_MARGIN_MS,
};
#[cfg(target_arch = "wasm32")]
use plan::active_end;
#[cfg(target_arch = "wasm32")]
pub(crate) use plan::css_color;
#[cfg(any(test, target_arch = "wasm32"))]
use plan::return_time;

/// `id` of every presence animation, so a later commit finds it with `getAnimations()`.
pub const PRESENCE_ANIMATION_ID: &str = "nv-presence";
/// `id` of the layered carry-over track that preserves non-overlapping in-flight entry channels
/// when an exit interrupts an entry on another channel.
pub const PRESENCE_CARRY_ANIMATION_ID: &str = "nv-presence-carry";
/// `id` of backdrop-routed ancestor `opacity: 1` holds so they never collide with `PRESENCE_ANIMATION_ID`.
pub const PRESENCE_ROUTED_ID: &str = "nv-presence-routed";

/// Total active time of `node`'s keyframe animations (finite iterations), in milliseconds.
fn keyframes_ms(store: &NodeStore, node: NodeId) -> f64 {
    let Some(anims) = store.try_row::<Motion>(node).and_then(|m| store.resource::<Animations>(m.animations())) else {
        return 0.0;
    };
    anims
        .iter()
        .map(|a| {
            let spec = a.to_spec();
            let n = f64::from(spec.iteration_count.as_f32());
            let n = if n.is_finite() { n } else { 1.0 };
            f64::from(spec.delay_ms.0) + f64::from(spec.duration_ms.0) * n
        })
        .fold(0.0, f64::max)
}

#[cfg(target_arch = "wasm32")]
struct PendingRoutedLaunch {
    node: NodeId,
    segment: PresenceSegment,
    fill: PresenceFill,
    settle: Option<ExitToken>,
    carry: Option<(PresenceSegment, f64)>,
}

/// Presence state of every element of one web renderer.
#[derive(Debug)]
pub struct WebPresence {
    /// Per-instance identity isolating multi-island thread-local pins and routed fades.
    #[cfg(target_arch = "wasm32")]
    id: u64,
    nodes: Mutex<HashMap<NodeId, PresenceRecord>>,
    /// Keyframe exits waiting for their element's `sync_connected`: `(node, token, timeout_ms)`.
    pending_keyframes: Mutex<Vec<(NodeId, ExitToken, f64)>>,
    /// Backdrop-routed presence launches deferred from `commit_node` until `after_live_commit`
    /// (same synchronous turn, before paint) so newly mounted descendants already exist.
    #[cfg(target_arch = "wasm32")]
    pending_routed: Mutex<Vec<PendingRoutedLaunch>>,
    /// Nodes awaiting `PopLayout` WAAPI pin application in `after_live_commit`.
    #[cfg(target_arch = "wasm32")]
    pending_pop_pins: Mutex<Vec<NodeId>>,
}

impl Default for WebPresence {
    fn default() -> Self {
        #[cfg(target_arch = "wasm32")]
        let id = {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            NEXT.fetch_add(1, Ordering::Relaxed)
        };
        #[cfg(not(target_arch = "wasm32"))]
        let id = 0;
        Self::with_surface_id(id)
    }
}

#[cfg(target_arch = "wasm32")]
impl std::fmt::Debug for PendingRoutedLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingRoutedLaunch").field("node", &self.node).finish_non_exhaustive()
    }
}

impl WebPresence {
    /// Creates a `WebPresence` bound to surface identity `id` so its backdrop-routed opacity
    /// fades compose cleanly with sibling drivers (`Declarative`, `MotionValue`) on the same
    /// surface while staying isolated from other islands.
    pub(crate) fn with_surface_id(_id: u64) -> Self {
        Self {
            #[cfg(target_arch = "wasm32")]
            id: _id,
            nodes: Mutex::default(),
            pending_keyframes: Mutex::default(),
            #[cfg(target_arch = "wasm32")]
            pending_routed: Mutex::default(),
            #[cfg(target_arch = "wasm32")]
            pending_pop_pins: Mutex::default(),
        }
    }
    /// Returns `true` while `WebPresence` actively drives opacity on `node` (an exit in flight
    /// or a running/pending enter/return opacity animation).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn is_controlling_opacity(
        &self,
        node: NodeId,
        live: &HashMap<NodeId, web_sys::Element>,
    ) -> bool {
        let Some(rec) = self.record(node) else {
            return false;
        };
        let has_op = rec
            .segment
            .is_some_and(|s| s.mask.contains(nativeview_motion::engine::Channel::Opacity))
            || rec
                .carry
                .is_some_and(|c| c.mask.contains(nativeview_motion::engine::Channel::Opacity));
        if rec.exiting.is_some() {
            // An exit controls opacity only when awaiting CSS keyframes (`segment.is_none()`)
            // or when its segment / carry actually animates `Channel::Opacity`.
            return rec.segment.is_none() || has_op;
        }
        has_op && live.get(&node).is_some_and(|el| dom::is_running(self.id, node, el))
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn before_live_commit(
        &self,
        store: &NodeStore,
        changes: &nativeview_store::ChangeSet,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        for &node in &changes.touched {
            if !store.is_live(node) {
                continue;
            }
            let presence = read_presence_motion(store, node);
            let prev = self.record(node);
            // Capture transform-free pre-exit layout box for newly `PopLayout`-pinned roots BEFORE
            // the commit applies layout mutations or reflows sibling layout.
            if presence.is_some_and(|p| p.pop_pinned)
                && !prev.is_some_and(|r| r.pop_pinned)
                && let Some(el) = live.get(&node)
            {
                pop_pin::capture_before_exit(self.id, store, node, el, live);
            } else if prev.is_some_and(|r| r.pop_pinned)
                && !presence.is_some_and(|p| p.pop_pinned)
            {
                pop_pin::unpin(self.id, node);
            }
            if let Some(record) = prev
                && let Some(token) = record.exiting
                && record.segment.is_none()
                && presence.is_none_or(|p| p.exiting.is_none())
                && let Some(el) = live.get(&node)
                && !dom::prefers_reduced_motion()
            {
                dom::reverse_exit(el, token);
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn after_live_commit(
        &self,
        store: &NodeStore,
        live: &HashMap<NodeId, web_sys::Element>,
    ) {
        let pins = std::mem::take(&mut *self.pending_pop_pins.lock().unwrap_or_else(|e| e.into_inner()));
        for node in pins {
            if store.is_live(node)
                && read_presence_motion(store, node).is_some_and(|p| p.pop_pinned)
                && let Some(el) = live.get(&node)
            {
                pop_pin::apply_pin(self.id, store, node, el, live);
            }
        }
        let launches = std::mem::take(&mut *self.pending_routed.lock().unwrap_or_else(|e| e.into_inner()));
        for launch in launches {
            let Some(el) = live.get(&launch.node) else {
                if let Some(token) = launch.settle {
                    settle_exit(token);
                }
                continue;
            };
            let plan = crate::backdrop::plan_backdrop_opacity_route(store, launch.node);
            dom::animate(
                self.id,
                launch.node,
                el,
                &launch.segment,
                launch.fill,
                launch.settle,
                launch.carry.as_ref(),
                plan.as_ref().map(|p| (p, live)),
            );
        }
    }

    /// Plans and starts `node`'s presence animation after its `nv.motion` row changed.
    pub fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId) {
        let presence = read_presence_motion(store, node);
        let mut nodes = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let prev = nodes.get(&node).copied();
        let Some(presence) = presence.or(prev.map(|_| PresenceMotion::default())) else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let (elapsed_ms, carry_elapsed_ms, reduced) = (
            ctx.live_element.and_then(|el| dom::elapsed_ms(self.id, node, el)),
            ctx.live_element.and_then(|el| dom::carry_elapsed_ms(self.id, node, el)),
            dom::prefers_reduced_motion(),
        );
        #[cfg(not(target_arch = "wasm32"))]
        let (elapsed_ms, carry_elapsed_ms, reduced) = (None, None, false);
        let inputs = PresenceInputs {
            presence,
            starting_pose: store
                .try_row::<Motion>(node)
                .and_then(|m| store.resource::<StartingPose>(m.starting_pose()))
                .filter(|_| !ctx.is_hydrating(node))
                .map(|p| p.pose()),
            authored: ChannelValues::authored(store, node),
            elapsed_ms,
            carry_elapsed_ms,
            keyframes_ms: keyframes_ms(store, node),
            reduced,
        };
        let (action, record) = plan_presence(prev, &inputs);
        nodes.insert(node, record);
        drop(nodes);
        #[cfg(target_arch = "wasm32")]
        if presence.pop_pinned {
            self.pending_pop_pins.lock().unwrap_or_else(|e| e.into_inner()).push(node);
        } else if prev.is_some_and(|p| p.pop_pinned) {
            pop_pin::unpin(self.id, node);
        }
        if let Some(old) = prev.and_then(|p| p.exiting).filter(|&t| record.exiting != Some(t)) {
            self.drop_exit(node, old);
        }
        match action {
            #[cfg(target_arch = "wasm32")]
            Some(PresenceAction::Animate { segment, fill, settle, carry }) => {
                use nativeview_motion::engine::Channel;
                let Some(el) = ctx.live_element else {
                    settle.into_iter().for_each(settle_exit);
                    return;
                };
                let needs_backdrop_route = (segment.mask.contains(Channel::Opacity)
                    || carry.as_ref().is_some_and(|(c, _)| c.mask.contains(Channel::Opacity)))
                    && crate::backdrop::plan_backdrop_opacity_route(store, node).is_some();
                if needs_backdrop_route {
                    let mut q = self.pending_routed.lock().unwrap_or_else(|e| e.into_inner());
                    q.retain(|p| p.node != node);
                    q.push(PendingRoutedLaunch { node, segment, fill, settle, carry });
                } else {
                    dom::animate(self.id, node, el, &segment, fill, settle, carry.as_ref(), None);
                }
            }
            #[cfg(target_arch = "wasm32")]
            Some(PresenceAction::AwaitKeyframes { token, timeout_ms }) => {
                if ctx.live_element.is_some_and(|el| el.is_connected()) {
                    self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).push((node, token, timeout_ms));
                    ctx.request_connected_sync(node);
                } else {
                    settle_exit(token);
                }
            }
            // No DOM (SSR): nothing animates, so the exit is over at once.
            #[cfg(not(target_arch = "wasm32"))]
            Some(PresenceAction::Animate { settle: Some(token), .. } | PresenceAction::AwaitKeyframes { token, .. }) => {
                settle_exit(token);
                let _ = ctx;
            }
            _ => {}
        }
    }

    /// Stops waiting for `node`'s exit `token` (replaced, cancelled, or the node is gone).
    fn drop_exit(&self, node: NodeId, token: ExitToken) {
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(n, t, _)| n != node || t != token);
        #[cfg(target_arch = "wasm32")]
        dom::cancel_wait(token);
    }

    /// Starts waiting for `node`'s keyframe exit once its element is connected and styled.
    #[cfg(target_arch = "wasm32")]
    pub fn sync_connected(&self, node: NodeId, el: &web_sys::Element, accepts: impl Fn(&str) -> bool) {
        loop {
            // Never hold the lock across the DOM calls (a settle may re-enter this system).
            let next = {
                let mut pending = self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner());
                pending.iter().position(|&(n, _, _)| n == node).map(|i| pending.swap_remove(i))
            };
            let Some((_, token, timeout_ms)) = next else {
                return;
            };
            dom::await_keyframes(el, token, timeout_ms, &accepts);
        }
    }

    /// Forgets `node` (removed or its `nv.motion` row detached).
    pub fn remove_node(
        &self,
        node: NodeId,
        #[cfg(target_arch = "wasm32")] live_el: Option<&web_sys::Element>,
    ) {
        let record = self.nodes.lock().unwrap_or_else(|e| e.into_inner()).remove(&node);
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).retain(|&(n, _, _)| n != node);
        #[cfg(target_arch = "wasm32")]
        {
            self.pending_routed.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p.node != node);
            self.pending_pop_pins.lock().unwrap_or_else(|e| e.into_inner()).retain(|&n| n != node);
            pop_pin::unpin(self.id, node);
            dom::cancel_routed(self.id, node);
            if let Some(el) = live_el {
                dom::cancel_element_animations(el);
            }
            if let Some(token) = record.and_then(|r| r.exiting) {
                dom::cancel_wait(token);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = record;
    }

    /// The record of `node` (tests and diagnostics).
    pub fn record(&self, node: NodeId) -> Option<PresenceRecord> {
        self.nodes.lock().unwrap_or_else(|e| e.into_inner()).get(&node).copied()
    }

    /// Number of exits of this thread still holding a safety timer (tests and diagnostics).
    #[cfg(target_arch = "wasm32")]
    pub fn pending_safety_timers() -> usize {
        dom::pending_safety_timers()
    }

    /// Clears every record owned by this instance (renderer reset or drop), without perturbing
    /// sibling islands' active pins or routed animations.
    pub fn reset(&self) {
        let nodes = core::mem::take(&mut *self.nodes.lock().unwrap_or_else(|e| e.into_inner()));
        #[cfg(target_arch = "wasm32")]
        {
            for rec in nodes.values() {
                if let Some(token) = rec.exiting {
                    dom::cancel_wait(token);
                }
            }
            pop_pin::unpin_instance(self.id);
            dom::cancel_routed_instance(self.id);
            self.pending_routed.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.pending_pop_pins.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
        drop(nodes);
        self.pending_keyframes.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebPresence {
    fn drop(&mut self) {
        self.reset();
    }
}
