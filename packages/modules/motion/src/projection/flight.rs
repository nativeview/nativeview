//! Shared-element flights for [`super::ProjectionEngine`]: matching a new lead owner to its
//! source (a still-mounted previous owner or a departed snapshot), carrying a live flight across
//! owners with its velocity, cross-fade partners, and interactive scrubbing
//! ([`ProjectionCommand`], [`ProjectionHandle`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{Key64, NodeId};
use nativeview_physics::{FlipFlight4D, HeroRect, SpringSpec};

use super::engine::{Flight, ProjectionEngine};
use super::observe::hero_differs;
use super::shared::Source;
use super::table::{ReducedMotionSharedMode, SharedLayer, SharedTransitionMode, REDUCED_MOTION_FADE_MS};

impl ProjectionEngine {
    /// Starts shared-element flights for owners that became lead (mounts, reveals) this frame.
    pub(crate) fn match_pending(&mut self) {
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let Some(n) = self.node(slot) else {
                continue;
            };
            if !n.pending_match || n.layout.is_none() {
                continue;
            }
            let (id, key, seq) = (n.id, n.spec.layout_id, n.owner_seq);
            let Some(n) = self.node_mut(slot) else { continue };
            n.pending_match = false;
            if self.shared.lead(key).is_none_or(|o| o.id != id) {
                continue;
            }
            let source = match self.shared.previous(key, seq) {
                Some(prev) => Some(Source::Mounted(prev.id)),
                None => self.shared.take_departed(key, self.now_s).map(Source::Departed),
            };
            if let Some(source) = source {
                self.start_shared(slot, source);
            }
        }
    }

    fn start_shared(&mut self, slot: u32, source: Source) {
        let Some(to) = self.static_view(slot) else {
            return;
        };
        let (from, carried, partner) = match source {
            Source::Mounted(src) => {
                let Some(ss) = self.slot_of(src) else {
                    return;
                };
                let Some(s) = self.node_mut(ss) else { return };
                let taken = s.flight.take();
                if let Some(partner) = taken.map(|f| f.partner).filter(|p| !p.is_null()) {
                    self.release_follower(partner);
                }
                let Some(s) = self.node_mut(ss) else { return };
                let carried = taken.filter(|f| !f.hold && f.fade.is_none()).map(|f| f.f);
                let Some(view) = s.view else {
                    return;
                };
                (view, carried, src)
            }
            Source::Departed(d) => (d.rect, d.flight, NodeId::NULL),
        };
        let Some(n) = self.nodes.get_mut(slot as usize).and_then(Option::as_mut) else { return };
        let cfg = n.spec.shared;
        let crossfade = cfg.transition == SharedTransitionMode::CrossFade && !partner.is_null();
        let fade = self.reduced.then_some(());
        if fade.is_some() && cfg.reduced_motion == ReducedMotionSharedMode::Instant {
            return;
        }
        let partner = if crossfade || (fade.is_some() && !partner.is_null()) { partner } else { NodeId::NULL };
        let f = match (fade, carried) {
            (Some(()), _) => FlipFlight4D::new(to, to, n.spec.spring_or_default()),
            (None, Some(mut f)) => {
                f.retarget_to(to);
                f
            }
            (None, None) => {
                if !hero_differs(from, to) && partner.is_null() {
                    return;
                }
                FlipFlight4D::new(from, to, n.spec.spring_or_default())
            }
        };
        n.flight = Some(Flight {
            f,
            promote: fade.is_none() && cfg.layer == SharedLayer::TopLayer,
            shared: true,
            partner,
            fade: fade.map(|()| 0.0),
            hold: false,
        });
        if !partner.is_null()
            && let Some(ps) = self.slot_of(partner)
            && let Some(p) = self.node_mut(ps)
        {
            p.follow = slot;
        }
    }

    /// Lead owner slot of `key` with a flight.
    fn flying_lead(&self, key: Key64) -> Option<u32> {
        let slot = self.slot_of(self.shared.lead(key)?.id)?;
        self.node(slot)?.flight.is_some().then_some(slot)
    }

    /// Poses the shared element `key` at `progress` along its flight plus a free `drag_offset`
    /// (interactive scrubbing). Returns `false` when `key` has no flight.
    pub fn scrub_shared(&mut self, key: Key64, progress: f32, drag_offset: (f32, f32)) -> bool {
        let Some(slot) = self.flying_lead(key) else {
            return false;
        };
        let Some(f) = self.node_mut(slot).and_then(|n| n.flight.as_mut()) else { return false };
        match f.fade.as_mut() {
            // A reduced-motion cross-fade scrubs its opacity and pauses until released.
            Some(t) => {
                *t = progress.clamp(0.0, 1.0) * REDUCED_MOTION_FADE_MS as f32 / 1000.0;
                f.hold = true;
            }
            None => {
                f.hold = false;
                f.f.scrub(progress, drag_offset);
            }
        }
        self.resolve();
        true
    }

    /// Ends `key`'s flight at once: the element shows its laid-out box (e.g. dropping a flight
    /// held at its source after a cancelled [`Self::release_shared`]).
    pub fn drop_shared(&mut self, key: Key64) -> bool {
        let Some(slot) = self.flying_lead(key) else {
            return false;
        };
        self.end_flight(slot);
        self.resolve();
        true
    }

    /// Hands a scrubbed flight back to its springs with finger velocity `(vel_x, vel_y)` dp/s,
    /// toward the laid-out box (`commit`) or back to the source. A flight that settles at its
    /// source keeps showing the element there (still in the top layer) until the next layout
    /// change of the element or [`Self::drop_shared`].
    pub fn release_shared(&mut self, key: Key64, vel_x: f32, vel_y: f32, commit: bool) -> bool {
        self.with_flight(key, commit, |f| f.release(vel_x, vel_y, commit))
    }

    /// Like [`Self::release_shared`] with a velocity in progress per second.
    pub fn release_shared_progress(&mut self, key: Key64, progress_per_s: f32, commit: bool) -> bool {
        self.with_flight(key, commit, |f| f.release_with_progress_velocity(progress_per_s, commit))
    }

    fn with_flight(&mut self, key: Key64, commit: bool, act: impl FnOnce(&mut FlipFlight4D)) -> bool {
        let Some(slot) = self.flying_lead(key) else {
            return false;
        };
        let Some(f) = self.node_mut(slot).and_then(|n| n.flight.as_mut()) else { return false };
        if let Some(t) = f.fade.as_mut() {
            // Cross-fade: resume toward the target, or hold at the source.
            if !commit {
                *t = 0.0;
            }
            f.hold = !commit;
            self.resolve();
            return true;
        }
        f.hold = false;
        act(&mut f.f);
        if f.f.is_settled() && f.f.is_forward() {
            self.end_flight(slot);
        }
        self.resolve();
        true
    }

    /// `true` while the shared element `key` has a flight [`Self::apply`] can address.
    #[inline]
    pub fn has_shared_flight(&self, key: Key64) -> bool {
        self.flying_lead(key).is_some()
    }

    /// Spring of the running flight that settles last (`None` when only fades or holds run):
    /// adapters that pre-sample flights place their stops along it.
    pub fn longest_flight_spring(&self) -> Option<SpringSpec> {
        self.tracked
            .iter()
            .filter_map(|&s| self.node(s)?.flight.filter(|f| !f.hold && f.fade.is_none()))
            .map(|f| (f.f.settle_duration_s(), f.f.spec()))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, spec)| spec)
    }

    /// Ends every running flight and fade as if it settled now: forward flights and fades end on
    /// the laid-out box, flights released back to their source hold where they are. Adapters that
    /// pre-sample flights apply it at their last stop, where a very soft spring may still be
    /// moving at its capped settle duration. Scrubbed flights are left alone.
    pub fn settle_running(&mut self) {
        for i in 0..self.tracked.len() {
            let slot = self.tracked[i];
            let Some(f) = self.nodes[slot as usize].as_mut().and_then(|n| n.flight.as_mut()) else {
                continue;
            };
            if f.hold || f.f.is_scrubbing() {
                continue;
            }
            if f.fade.is_some() || f.f.is_forward() {
                self.end_flight(slot);
            } else {
                f.hold = true;
            }
        }
        self.resolve();
    }

    /// Starts or re-seeds a shared-element flight on `key`'s leading owner directly from `from`
    /// to `to` with initial pointer velocity `(vel_x, vel_y)` in dp/s (including when `from == to`,
    /// so high-velocity zero-displacement flings overshoot cleanly along the exact velocity vector).
    pub fn launch_shared_with_velocity(
        &mut self,
        key: Key64,
        from: HeroRect,
        to: HeroRect,
        vel_x: f32,
        vel_y: f32,
    ) -> bool {
        let Some(slot) = self.shared.lead(key).and_then(|o| self.slot_of(o.id)) else {
            return false;
        };
        let Some(n) = self.nodes[slot as usize].as_mut() else {
            return false;
        };
        let vx = if vel_x.is_finite() { vel_x } else { 0.0 };
        let vy = if vel_y.is_finite() { vel_y } else { 0.0 };
        let has_vel = vx.abs() > 1e-3 || vy.abs() > 1e-3;
        if self.reduced || (!hero_differs(from, to) && !has_vel) {
            return false;
        }
        let spring = n.spec.spring_or_default();
        let cfg = n.spec.shared;
        let mut f = FlipFlight4D::new(from, to, spring);
        if has_vel {
            let _ = f.scrub(0.0, (0.0, 0.0));
            f.release(vx, vy, true);
        }
        n.flight = Some(Flight {
            f,
            promote: cfg.layer == SharedLayer::TopLayer,
            shared: true,
            partner: NodeId::NULL,
            fade: None,
            hold: false,
        });
        self.resolve();
        true
    }

    /// Live flight of `id` (viewport coordinates), for adapters that compile it elsewhere.
    pub fn flight_of(&self, id: NodeId) -> Option<&FlipFlight4D> {
        self.node(self.slot_of(id)?)?.flight.as_ref().map(|f| &f.f)
    }
}

/// Interactive control of a shared-element flight, addressed by its (group-resolved) `layout_id`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProjectionCommand {
    /// [`ProjectionEngine::scrub_shared`].
    Scrub {
        /// Shared-element key.
        layout_id: Key64,
        /// Progress along the flight, `0.0..=1.0`.
        progress: f32,
        /// Free finger offset in dp.
        drag_offset: (f32, f32),
    },
    /// [`ProjectionEngine::release_shared`].
    Release {
        /// Shared-element key.
        layout_id: Key64,
        /// Finger velocity in dp/s.
        velocity: (f32, f32),
        /// `true` flies on to the laid-out box, `false` back to the source.
        commit: bool,
    },
    /// [`ProjectionEngine::release_shared_progress`].
    ReleaseProgress {
        /// Shared-element key.
        layout_id: Key64,
        /// Gesture velocity in progress per second.
        progress_per_s: f32,
        /// `true` flies on to the laid-out box, `false` back to the source.
        commit: bool,
    },
    /// [`ProjectionEngine::drop_shared`].
    Drop {
        /// Shared-element key.
        layout_id: Key64,
    },
}

impl ProjectionCommand {
    /// The shared-element key the command addresses.
    #[inline]
    pub fn layout_id(&self) -> Key64 {
        match *self {
            Self::Scrub { layout_id, .. }
            | Self::Release { layout_id, .. }
            | Self::ReleaseProgress { layout_id, .. }
            | Self::Drop { layout_id } => layout_id,
        }
    }
}

impl ProjectionEngine {
    /// Applies `cmd`; returns `false` when its element has no flight.
    pub fn apply(&mut self, cmd: ProjectionCommand) -> bool {
        match cmd {
            ProjectionCommand::Scrub { layout_id, progress, drag_offset } => {
                self.scrub_shared(layout_id, progress, drag_offset)
            }
            ProjectionCommand::Release { layout_id, velocity, commit } => {
                self.release_shared(layout_id, velocity.0, velocity.1, commit)
            }
            ProjectionCommand::ReleaseProgress { layout_id, progress_per_s, commit } => {
                self.release_shared_progress(layout_id, progress_per_s, commit)
            }
            ProjectionCommand::Drop { layout_id } => self.drop_shared(layout_id),
        }
    }
}

#[derive(Debug, Default)]
struct Queue {
    commands: Mutex<Vec<ProjectionCommand>>,
    pending: AtomicBool,
}

/// Cloneable, thread-safe queue of [`ProjectionCommand`]s for an engine owned by a renderer
/// (e.g. the Skia `MotionDriver`), applied on its next frame.
#[derive(Debug, Clone, Default)]
pub struct ProjectionHandle(Arc<Queue>);

impl ProjectionHandle {
    /// Queues `cmd`.
    pub fn send(&self, cmd: ProjectionCommand) {
        self.0.commands.lock().unwrap_or_else(|e| e.into_inner()).push(cmd);
        self.0.pending.store(true, Ordering::Release);
    }

    /// Queues a [`ProjectionCommand::Scrub`].
    pub fn scrub_shared(&self, layout_id: Key64, progress: f32, drag_offset: (f32, f32)) {
        self.send(ProjectionCommand::Scrub { layout_id, progress, drag_offset });
    }

    /// Queues a [`ProjectionCommand::Release`].
    pub fn release_shared(&self, layout_id: Key64, vel_x: f32, vel_y: f32, commit: bool) {
        self.send(ProjectionCommand::Release { layout_id, velocity: (vel_x, vel_y), commit });
    }

    /// Queues a [`ProjectionCommand::Drop`].
    pub fn drop_shared(&self, layout_id: Key64) {
        self.send(ProjectionCommand::Drop { layout_id });
    }

    /// Queues a [`ProjectionCommand::ReleaseProgress`].
    pub fn release_shared_progress(&self, layout_id: Key64, progress_per_s: f32, commit: bool) {
        self.send(ProjectionCommand::ReleaseProgress { layout_id, progress_per_s, commit });
    }

    /// `true` while commands wait.
    #[inline]
    pub fn has_pending(&self) -> bool {
        self.0.pending.load(Ordering::Acquire)
    }

    /// Applies every queued command to `engine` in order (no allocation); returns whether any
    /// applied.
    pub fn apply_to(&self, engine: &mut ProjectionEngine) -> bool {
        if !self.0.pending.swap(false, Ordering::AcqRel) {
            return false;
        }
        let mut cmds = self.0.commands.lock().unwrap_or_else(|e| e.into_inner());
        let mut any = false;
        for cmd in cmds.drain(..) {
            any |= engine.apply(cmd);
        }
        any
    }
}
