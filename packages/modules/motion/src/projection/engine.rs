//! [`ProjectionEngine`]: the FLIP layout-projection and shared-element state machine shared by
//! `DeclarativeMotionTickHook` (native hosts) and the Skia `MotionDriver`.
//!
//! Adapters call [`ProjectionEngine::on_commit`] with the committed node changes,
//! [`ProjectionEngine::on_layout`] with fresh layout rects (before the frame is published or
//! painted, so frame 0 already shows the inverted pose), [`ProjectionEngine::set_scroll_offset`]
//! when scroll containers move, and [`ProjectionEngine::tick`] once per frame. The engine keeps
//! one [`ProjectedPose`] per node, which adapters compose with the node's own transform, radius,
//! and opacity. Flights live in canonical viewport coordinates; a node's pose maps the flying
//! rectangle back through its ancestors' live matrix (scroll, authored transforms, and the poses
//! of projecting ancestors), so nested and reparented nodes land exactly.

use nativeview_abi::NodeId;
use nativeview_engine::LayoutRect;
use nativeview_physics::{FlipFlight4D, HeroRect};
use nativeview_tables::transform::Transform2D;

use super::resolve::ProjectedPose;
use super::scale_correct::IDENTITY;
use super::shared::{Departed, SharedRegistry};
use super::table::{LayoutProjection, REDUCED_MOTION_FADE_MS};
use crate::spring::MotionPreference;

/// Commit-time reads the engine needs from the store (or a C-ABI commit view).
pub trait ProjectionSource {
    /// Sparse text owners for automatic scale correction.
    fn text_owners(&self) -> &[NodeId] { &[] }
    /// Parent of a box, excluding inline paragraph runs.
    fn box_parent(&self, _id: NodeId) -> Option<NodeId> { None }
    /// `true` when `id` is live.
    fn is_live(&self, id: NodeId) -> bool;
    /// `id`'s non-empty layout projection spec.
    fn projection(&self, id: NodeId) -> Option<LayoutProjection>;
    /// `id`'s authored corner radius (`0.0` when unset).
    fn border_radius(&self, id: NodeId) -> f32;
    /// `id`'s authored opacity (`1.0` when unset).
    fn opacity(&self, id: NodeId) -> f32;
    /// `id`'s authored transform.
    fn transform(&self, id: NodeId) -> Option<Transform2D>;
}

/// Layout-time tree reads: absolute (unscrolled) layout rects of visible boxes, parents, and
/// authored transforms.
pub trait ProjectionLayout {
    /// `id`'s laid-out box when it is visible.
    fn rect(&self, id: NodeId) -> Option<LayoutRect>;
    /// `id`'s parent.
    fn parent(&self, id: NodeId) -> Option<NodeId>;
    /// `id`'s authored transform.
    fn transform(&self, id: NodeId) -> Option<Transform2D>;
    /// `id`'s current scroll offset when the layout pass knows it (renderers that own scrolling);
    /// `None` keeps the offset last given to [`ProjectionEngine::set_scroll_offset`].
    #[inline] fn scroll_offset(&self, _id: NodeId) -> Option<[f32; 2]> { None }
    /// CSS `position: sticky` offset `(dx, dy)` applied to `id` in logical points.
    #[inline] fn sticky_offset(&self, _id: NodeId) -> [f32; 2] { [0.0; 2] }
    /// Overlay-origin delta `Some([origin_x - rect.x, origin_y - rect.y])` when `id` is an open
    /// hoisted top-layer overlay root (replacing ancestor scroll/transforms above `id`).
    #[inline] fn overlay_origin_delta(&self, _id: NodeId) -> Option<[f32; 2]> { None }
    /// Combined `(sticky_offset, overlay_origin_delta)` lookup avoiding duplicate per-node queries.
    #[inline] fn layout_offsets(&self, id: NodeId) -> ([f32; 2], Option<[f32; 2]>) {
        (self.sticky_offset(id), self.overlay_origin_delta(id))
    }
}

pub(crate) const NO_SLOT: u32 = u32::MAX;

/// One running projection animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Flight {
    pub f: FlipFlight4D,
    /// Painted in the top layer (shared elements escape ancestor clips and z-order).
    pub promote: bool,
    /// Shared-element flight (content mode and cross-fade apply).
    pub shared: bool,
    /// Still-mounted source flying along (`CrossFade`).
    pub partner: NodeId,
    /// Reduced-motion cross-fade: elapsed seconds (no movement).
    pub fade: Option<f32>,
    /// Settled away from the laid-out box (a cancelled scrub): held, not stepped.
    pub hold: bool,
}

impl Flight {
    #[inline]
    pub(crate) fn progress(&self) -> f32 {
        match self.fade {
            Some(t) => (t * 1000.0 / REDUCED_MOTION_FADE_MS as f32).clamp(0.0, 1.0),
            None => self.f.sample().progress.clamp(0.0, 1.0),
        }
    }
}

/// Per-node projection state.
#[derive(Debug, Clone)]
pub(crate) struct PNode {
    pub id: NodeId,
    pub spec: LayoutProjection,
    pub radius: f32,
    pub opacity: f32,
    pub base_tf: Transform2D,
    pub owner_seq: u64,
    pub auto_text: bool,
    pub pending_match: bool,
    /// Reparented since the last layout (a shared node then flies in the top layer).
    pub transfer: bool,
    /// Seen by at least one layout pass.
    pub observed: bool,
    pub layout: Option<LayoutRect>,
    pub parent_layout: Option<LayoutRect>,
    pub parent: NodeId,
    pub depth: u16,
    pub anc_start: u32,
    pub anc_len: u16,
    pub seg_len: u16,
    pub proj_parent: u32,
    pub chain: [f32; 6],
    pub scroll_all: [f32; 2],
    pub viewport_scroll: [f32; 2],
    pub scroll_seg: [f32; 2],
    pub own_sticky: [f32; 2],
    pub overlay_delta: Option<[f32; 2]>,
    pub anc_sticky_raw: [f32; 2],
    pub anc_sticky: [f32; 2],
    pub anc_sticky_seg: [f32; 2],
    pub flight: Option<Flight>,
    /// Lead slot whose cross-fade this covered owner follows.
    pub follow: u32,
    pub view: Option<HeroRect>,
    /// Layout space -> viewport through ancestors' current poses and this node's pose.
    pub live: [f32; 6],
    /// Layout space -> viewport once every pose has settled (flight destinations).
    pub rest: [f32; 6],
    pub acc_scale: (f32, f32),
    pub pose: ProjectedPose,
}

impl PNode {
    fn new(id: NodeId, spec: LayoutProjection) -> Self {
        Self {
            id,
            spec,
            radius: 0.0,
            opacity: 1.0,
            base_tf: Transform2D::IDENTITY,
            owner_seq: 0,
            auto_text: false,
            pending_match: false,
            transfer: false,
            observed: false,
            layout: None,
            parent_layout: None,
            parent: NodeId::NULL,
            depth: 0,
            anc_start: 0,
            anc_len: 0,
            seg_len: 0,
            proj_parent: NO_SLOT,
            chain: IDENTITY,
            scroll_all: [0.0; 2],
            viewport_scroll: [0.0; 2],
            scroll_seg: [0.0; 2],
            own_sticky: [0.0; 2],
            overlay_delta: None,
            anc_sticky_raw: [0.0; 2],
            anc_sticky: [0.0; 2],
            anc_sticky_seg: [0.0; 2],
            flight: None,
            follow: NO_SLOT,
            view: None,
            live: IDENTITY,
            rest: IDENTITY,
            acc_scale: (1.0, 1.0),
            pose: ProjectedPose::NONE,
        }
    }
}

/// Zero-allocation (once warm) FLIP layout-projection and shared-element engine.
#[derive(Debug, Clone, Default)]
pub struct ProjectionEngine {
    pub(crate) nodes: Vec<Option<PNode>>,
    pub(crate) tracked: Vec<u32>,
    /// Ancestor chain entries: `(ancestor_id, linear_2x2_matrix, sticky_or_overlay_delta)`.
    pub(crate) anc: Vec<(NodeId, [f32; 4], [f32; 2])>,
    pub(crate) shared: SharedRegistry,
    pub(crate) offsets: Vec<(NodeId, [f32; 2])>,
    pub(crate) settled: Vec<NodeId>,
    pub(crate) changed: Vec<NodeId>,
    pub(crate) promotions_changed: bool,
    pub(crate) reduced: bool,
    pub(crate) now_s: f64,
}

impl ProjectionEngine {
    /// Creates an empty engine.
    pub fn new() -> Self { Self::default() }

    /// Creates an empty engine under `preference`.
    pub fn with_preference(preference: MotionPreference) -> Self {
        Self { reduced: preference.is_reduced(), ..Self::default() }
    }

    /// `true` while settle notifications wait in [`Self::drain_settled`].
    #[inline] pub fn has_settled(&self) -> bool { !self.settled.is_empty() }

    /// Number of nodes carrying a projection spec.
    #[inline] pub fn tracked_len(&self) -> usize { self.tracked.len() }

    /// `true` when no node carries a projection spec and nothing is pending.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tracked.is_empty() && !self.shared.has_departed() && self.settled.is_empty()
    }

    /// `true` while a flight moves, a fade runs, a visible owner waits for its match, or a
    /// departed snapshot's TTL clock runs.
    pub fn needs_tick(&self) -> bool {
        self.shared.has_departed()
            || self.tracked.iter().any(|&s| self.node(s).is_some_and(|n| n.flight.is_some_and(|f| !f.hold)))
            || self.has_pending_match()
    }

    /// A laid-out shared owner waits for [`Self::tick`] / [`Self::on_layout`] to match it.
    pub(crate) fn has_pending_match(&self) -> bool {
        self.tracked.iter().any(|&s| self.node(s).is_some_and(|n| n.pending_match && n.layout.is_some()))
    }

    /// `true` when a tracked node has not been through a layout pass yet.
    pub fn needs_layout(&self) -> bool {
        self.tracked.iter().any(|&s| self.node(s).is_some_and(|n| !n.observed))
    }

    /// `true` when some node currently has a non-identity pose or a settle notification waits.
    pub fn has_poses(&self) -> bool {
        !self.settled.is_empty() || self.tracked.iter().any(|&s| self.node(s).is_some_and(|n| !n.pose.is_none()))
    }

    #[inline] pub(crate) fn node(&self, slot: u32) -> Option<&PNode> { self.nodes.get(slot as usize).and_then(Option::as_ref) }
    #[inline] pub(crate) fn node_mut(&mut self, slot: u32) -> Option<&mut PNode> { self.nodes.get_mut(slot as usize).and_then(Option::as_mut) }

    #[inline]
    pub(crate) fn slot_of(&self, id: NodeId) -> Option<u32> {
        let slot = id.index() as u32;
        self.node(slot).is_some_and(|n| n.id == id).then_some(slot)
    }

    /// `id`'s current pose (`None` when it has none).
    #[inline]
    pub fn pose(&self, id: NodeId) -> Option<&ProjectedPose> {
        self.node(self.slot_of(id)?).map(|n| &n.pose).filter(|p| !p.is_none())
    }

    /// `id`'s current pose with its authored transform and opacity.
    #[inline]
    pub fn pose_with_base(&self, id: NodeId) -> Option<(ProjectedPose, Transform2D, f32)> {
        let n = self.node(self.slot_of(id)?)?;
        (!n.pose.is_none()).then_some((n.pose, n.base_tf, n.opacity))
    }

    /// Calls `f` for every tracked node (parents first after a layout).
    pub fn for_each_tracked(&self, mut f: impl FnMut(NodeId)) {
        for &slot in &self.tracked {
            if let Some(n) = self.node(slot) { f(n.id); }
        }
    }

    /// `id`'s last observed layout box (`None` when hidden or untracked).
    #[inline] pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> { self.node(self.slot_of(id)?)?.layout }

    /// `true` while `id` has a flight (running, scrubbed, fading, or held).
    #[inline]
    pub fn is_flying(&self, id: NodeId) -> bool {
        self.slot_of(id).and_then(|s| self.node(s)).is_some_and(|n| n.flight.is_some())
    }

    /// `id`'s authored `(transform, corner radius, opacity)`.
    #[inline]
    pub fn authored(&self, id: NodeId) -> Option<(Transform2D, f32, f32)> {
        let n = self.node(self.slot_of(id)?)?;
        Some((n.base_tf, n.radius, n.opacity))
    }

    /// Seconds until every running flight and fade settles (`0.0` when none runs).
    pub fn remaining_s(&self) -> f32 {
        self.tracked
            .iter()
            .filter_map(|&s| self.node(s)?.flight.filter(|f| !f.hold))
            .map(|f| match f.fade {
                Some(t) => (REDUCED_MOTION_FADE_MS as f32 / 1000.0 - t).max(0.0),
                None => f.f.settle_duration_s(),
            })
            .fold(0.0, f32::max)
    }

    /// Calls `f(id, pose, authored_transform, authored_opacity)` for every node with a pose,
    /// parents before children.
    pub fn for_each_pose_with_base(&self, mut f: impl FnMut(NodeId, &ProjectedPose, Transform2D, f32)) {
        for &slot in &self.tracked {
            if let Some(n) = self.node(slot)
                && !n.pose.is_none()
            {
                f(n.id, &n.pose, n.base_tf, n.opacity);
            }
        }
    }

    /// Drains nodes whose pose ended since the last call (their authored values must be
    /// republished).
    #[inline]
    pub fn drain_settled(&mut self, mut f: impl FnMut(NodeId)) {
        for id in self.settled.drain(..) {
            f(id);
        }
    }

    /// Drains nodes whose pose changed since the last call; returns whether the set of top-layer
    /// promoted nodes changed.
    pub fn drain_changed(&mut self, mut f: impl FnMut(NodeId)) -> bool {
        for id in self.changed.drain(..) {
            f(id);
        }
        core::mem::take(&mut self.promotions_changed)
    }

    /// `true` when any node is currently promoted into the top layer.
    pub fn has_promotions(&self) -> bool {
        self.tracked.iter().any(|&s| self.node(s).is_some_and(|n| n.pose.promote))
    }

    /// Applies `prefers-reduced-motion`: reduced snaps every running flight to its target.
    pub fn set_preference(&mut self, pref: MotionPreference) {
        let reduced = pref.is_reduced();
        if reduced == self.reduced {
            return;
        }
        self.reduced = reduced;
        if reduced {
            for i in 0..self.tracked.len() {
                let slot = self.tracked[i];
                if let Some(n) = self.nodes[slot as usize].as_mut()
                    && n.flight.is_some_and(|f| f.fade.is_none())
                {
                    self.end_flight(slot);
                }
            }
            self.resolve();
        }
    }

    pub(super) fn track(&mut self, id: NodeId, spec: LayoutProjection) -> u32 {
        let slot = id.index() as u32;
        if self.nodes.len() <= slot as usize {
            self.nodes.resize_with(slot as usize + 1, || None);
        }
        if self.nodes[slot as usize].as_ref().is_some_and(|n| n.id != id) {
            self.untrack(slot, false);
        }
        if self.nodes[slot as usize].is_none() {
            self.nodes[slot as usize] = Some(PNode::new(id, spec));
            self.tracked.push(slot);
        }
        slot
    }

    /// Stops tracking `slot`. A leading shared owner departs (stays matchable for its TTL) and a
    /// covered owner it revealed is scheduled to fly back from it.
    pub(super) fn untrack(&mut self, slot: u32, emit_settled: bool) {
        let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::take) else {
            return;
        };
        if let Some(pos) = self.tracked.iter().position(|&s| s == slot) {
            self.tracked.swap_remove(pos);
        }
        if emit_settled && !n.pose.is_none() {
            self.settled.push(n.id);
        }
        if n.pose.promote {
            self.promotions_changed = true;
        }
        if n.follow != NO_SLOT {
            self.clear_partner(n.follow, n.id);
        }
        if let Some(f) = n.flight
            && !f.partner.is_null()
        {
            self.release_follower(f.partner);
        }
        self.release_owner(&n);
    }

    fn release_owner(&mut self, n: &PNode) {
        let key = n.spec.layout_id;
        if n.owner_seq == 0 || key.0 == 0 {
            return;
        }
        let was_lead = self.shared.lead(key).is_some_and(|o| o.id == n.id);
        self.shared.unmount(n.id);
        if !was_lead {
            return;
        }
        if let Some(view) = n.view {
            let flight = n.flight.filter(|f| !f.hold && f.fade.is_none()).map(|f| f.f);
            self.shared.depart(Departed {
                key,
                rect: view,
                flight,
                opacity: 1.0,
                expires_s: self.now_s + f64::from(n.spec.shared.departed_ttl_ms.raw()) / 1000.0,
            });
        }
        if let Some(next) = self.shared.lead(key)
            && let Some(slot) = self.slot_of(next.id)
            && let Some(m) = self.nodes[slot as usize].as_mut()
        {
            m.pending_match = true;
        }
    }

    fn clear_partner(&mut self, lead: u32, follower: NodeId) {
        if let Some(l) = self.nodes.get_mut(lead as usize).and_then(Option::as_mut)
            && let Some(f) = l.flight.as_mut()
            && f.partner == follower
        {
            f.partner = NodeId::NULL;
        }
    }

    pub(crate) fn release_follower(&mut self, follower: NodeId) {
        if let Some(slot) = self.slot_of(follower)
            && let Some(n) = self.nodes[slot as usize].as_mut()
        {
            n.follow = NO_SLOT;
        }
    }

    /// Ends `slot`'s flight (the node returns to its laid-out box).
    pub(crate) fn end_flight(&mut self, slot: u32) {
        let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else {
            return;
        };
        if let Some(f) = n.flight.take()
            && !f.partner.is_null()
        {
            self.release_follower(f.partner);
        }
    }

    /// Reconciles committed changes: `touched` / `created` nodes (re)read their spec, authored
    /// radius, and transform; `removed` and `detached` (projection or `nv.motion` row removed)
    /// nodes stop being tracked, a leading shared owner departing into the TTL slab.
    pub fn on_commit<S: ProjectionSource>(
        &mut self,
        src: &S,
        created: &[NodeId],
        touched: &[NodeId],
        removed: &[NodeId],
        detached: &[NodeId],
    ) {
        if !removed.is_empty() {
            let mut i = 0;
            while i < self.tracked.len() {
                let slot = self.tracked[i];
                if self.node(slot).is_some_and(|n| !src.is_live(n.id)) {
                    self.untrack(slot, false);
                } else {
                    i += 1;
                }
            }
        }
        for &id in detached.iter().chain(created).chain(touched) {
            self.sync_node(src, id);
        }
        self.sync_text(src);
    }

    fn sync_node<S: ProjectionSource>(&mut self, src: &S, id: NodeId) {
        let spec = src.is_live(id).then(|| src.projection(id)).flatten();
        let Some(spec) = spec else {
            if let Some(slot) = self.slot_of(id) && self.node(slot).is_some_and(|n| !n.auto_text) {
                self.untrack(slot, true);
            }
            return;
        };
        let slot = self.track(id, spec);
        let (radius, opacity) = (src.border_radius(id), src.opacity(id));
        let base_tf = src.transform(id).unwrap_or(Transform2D::IDENTITY);
        let Some(n) = self.node_mut(slot) else { return };
        let old = n.spec;
        n.auto_text = false;
        n.spec = spec;
        n.radius = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        n.opacity = super::resolve::opacity(opacity);
        n.base_tf = base_tf;
        // A new shared key must be claimed (and matched) by a layout pass.
        if old.layout_id != spec.layout_id && spec.is_shared() {
            n.observed = false;
        }
        // Ownership is claimed at the first visible layout (`claim_owner`), so a hidden owner
        // never covers a visible one.
        if old.layout_id != spec.layout_id && n.owner_seq != 0 {
            let mut prev = n.clone();
            prev.spec = old;
            self.release_owner(&prev);
            let Some(n) = self.node_mut(slot) else { return };
            n.owner_seq = 0;
            n.pending_match = false;
        }
        if old.layout_id != spec.layout_id {
            // A shared flight or cross-fade of the old key does not continue under the new one.
            let Some(n) = self.node_mut(slot) else { return };
            let (follow, shared) = (core::mem::replace(&mut n.follow, NO_SLOT), n.flight.is_some_and(|f| f.shared));
            if follow != NO_SLOT {
                self.clear_partner(follow, id);
            }
            if shared {
                self.end_flight(slot);
            }
            self.resolve();
        }
    }

    /// Makes the visible `slot` the newest owner of its `layout_id` (it will look for a source).
    pub(crate) fn claim_owner(&mut self, slot: u32) {
        let Some(n) = self.node(slot) else {
            return;
        };
        if !n.spec.is_shared() || n.owner_seq != 0 {
            return;
        }
        let (key, id) = (n.spec.layout_id, n.id);
        let seq = self.shared.mount(key, id);
        let Some(n) = self.node_mut(slot) else { return };
        n.owner_seq = seq;
        n.pending_match = true;
    }

    /// Gives up `slot`'s ownership while it is hidden (it departs if it led, revealing the next
    /// owner); it claims again once visible.
    pub(crate) fn release_hidden_owner(&mut self, slot: u32) {
        let Some(n) = self.node(slot).filter(|n| n.owner_seq != 0).cloned() else {
            return;
        };
        self.release_owner(&n);
        let Some(n) = self.node_mut(slot) else { return };
        n.owner_seq = 0;
        n.pending_match = false;
    }

    /// Advances every flight and fade by `dt_s` seconds and the departed TTL clock; returns
    /// whether any pose changed.
    pub fn tick(&mut self, dt_s: f32) -> bool {
        let dt = if dt_s.is_finite() { dt_s.max(0.0) } else { 0.0 };
        self.now_s += f64::from(dt);
        self.shared.expire(self.now_s);
        if dt <= 0.0 && !self.has_pending_match() {
            return false;
        }
        let mut any = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let Some(n) = self.nodes[slot as usize].as_mut() else {
                continue;
            };
            let Some(f) = n.flight.as_mut().filter(|f| !f.hold) else {
                continue;
            };
            any = true;
            let done = match f.fade.as_mut() {
                Some(t) => {
                    *t += dt;
                    *t * 1000.0 >= REDUCED_MOTION_FADE_MS as f32
                }
                None => {
                    if self.reduced {
                        true
                    } else {
                        f.f.step(dt);
                        f.f.is_settled()
                    }
                }
            };
            if !done {
                continue;
            }
            if f.fade.is_some() || f.f.is_forward() {
                self.end_flight(slot);
            } else {
                f.hold = true;
            }
        }
        // `match_revealed` resolves the poses of the flights it starts.
        if self.match_revealed() {
            return true;
        }
        if any {
            self.resolve();
        }
        any
    }

    /// Starts the flights of laid-out owners waiting for their match (revealed since the last
    /// layout) and resolves every pose; `true` when any waited.
    pub fn match_revealed(&mut self) -> bool {
        if !self.has_pending_match() {
            return false;
        }
        self.resolve();
        self.match_pending();
        self.resolve();
        true
    }

    /// Immediately snaps all active projection flights and cross-fades to their laid-out boxes,
    /// recording settled notifications (used during single-frame `suppress_transitions` switches).
    pub fn snap_all(&mut self) -> bool {
        let mut any = false;
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            if self.nodes[slot as usize].as_ref().is_some_and(|n| n.flight.is_some()) {
                self.end_flight(slot);
                any = true;
            }
        }
        if any {
            self.resolve();
        }
        any
    }

    /// Drops all state (scene reset).
    pub fn reset(&mut self) {
        for &slot in &self.tracked {
            self.nodes[slot as usize] = None;
        }
        self.tracked.clear();
        self.anc.clear();
        self.shared.clear();
        self.offsets.clear();
        self.settled.clear();
        self.changed.clear();
        self.promotions_changed = false;
    }
}
