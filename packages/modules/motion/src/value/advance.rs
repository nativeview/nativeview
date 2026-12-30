//! Topological motion graph advancement and timeline part handoff.

use super::{ActiveAnimation, MotionValueArena, MotionValueId, ValueKind, VelocityTrackerConfig};

/// Substep ceiling when advancing spring followers along an animated upstream source over a
/// coarse `dt` (clocked Web reads or long pauses), matching native 120 Hz stepping with zero
/// heap allocations.
const FOLLOWER_SUBSTEP_S: f32 = 1.0 / 120.0;
/// Maximum substepped tail window (10 s settles every damped spring onto its exact resting target
/// or periodic limit cycle before reaching the target timestamp, bounding CPU work even across
/// multi-minute backgrounded tabs).
const MAX_SUBSTEP_WINDOW_S: f32 = 10.0;
/// Hard ceiling on integer substeps per refresh/seek pass (`10.0 s * 120 Hz`).
const MAX_SUBSTEPS: usize = 1200;

impl MotionValueArena {
    /// The presentation layer finished playing animation `serial` of `id` (Web: the last
    /// track's `finish` event). Completes it now if it is still running (skipping spring
    /// followers whose upstream source is still animating), so completion never depends on the
    /// arena clock having reached the end exactly.
    pub fn finish_presented(&mut self, id: MotionValueId, serial: u32) {
        self.sync_clock();
        let src_still_animating = self
            .slots
            .get(id.index())
            .and_then(|s| s.kind.source())
            .and_then(|src| self.slots.get(src as usize))
            .is_some_and(|src| src.upstream_animating || src.anim.is_some());
        if src_still_animating {
            return;
        }
        if let Some(slot) = self.slots.get_mut(id.index()).filter(|s| s.live && s.anim_serial == serial)
            && let Some(anim) = slot.anim.as_mut()
        {
            anim.seek(anim.duration_s());
            self.refresh(0.0);
        }
    }

    /// Where `id`'s running animation, with every queued timeline part after it, comes to rest
    /// (`None`: at rest already, or repeating for ever).
    pub(crate) fn resting_value(&self, id: MotionValueId) -> Option<f32> {
        let slot = self.slots.get(id.index()).filter(|s| s.live)?;
        let preference = self.preference();
        slot.tail
            .as_slice()
            .iter()
            .fold(slot.anim.as_ref()?.final_value(), |at, (part, _)| part.start(at?, 0.0, preference).final_value())
    }

    /// Moves `id`'s running animation to the presentation layer's elapsed time, if reported.
    pub(super) fn sync_presentation(&mut self, id: MotionValueId) {
        let elapsed = self.with_observer(|o, arena| o.presentation_elapsed_s(arena, id)).flatten();
        if let Some(t) = elapsed {
            self.seek_slot_with_tail(id.index(), t);
        }
    }

    /// Queues slot `idx`'s completion callback with `finished`.
    pub(super) fn finish_callback(&mut self, idx: usize, finished: bool) {
        self.slots[idx].tail = Default::default();
        if let Some(cb) = self.callbacks.get_mut(idx).and_then(Option::take) {
            self.completions.push((cb, finished));
        }
    }

    pub(super) fn notify_observer(&mut self) {
        if self.notify.is_empty() {
            return;
        }
        // One notification per value, however many changes queued it (in place, no allocation).
        self.notify.sort_unstable();
        self.notify.dedup();
        let _ = self.with_observer(|o, arena| {
            for &id in &arena.notify {
                o.trajectory_changed(arena, MotionValueId(id));
            }
        });
        self.notify.clear();
    }

    /// Returns `true` when any `ValueKind::Spring` follower has an upstream slot that is
    /// actively animating (either a `Source`/`ColorSource` or a chained upstream `Spring`).
    fn has_animating_upstream_of_spring(&self) -> bool {
        self.order.iter().any(|&idx| {
            let s = &self.slots[idx as usize];
            if let ValueKind::Spring { source, .. } = s.kind {
                let src = &self.slots[source as usize];
                src.anim.is_some() || src.upstream_animating
            } else {
                false
            }
        })
    }

    /// Advances an animating `Source`/`ColorSource` slot by `anim_dt`, crossing queued `slot.tail`
    /// timeline seams with exact overshoot carryover and firing completion callbacks when done.
    /// Returns `(still_active, moved)`.
    fn advance_source_slot(&mut self, idx: usize, anim_dt: f32) -> (bool, bool) {
        let preference = self.preference;
        let slot = &mut self.slots[idx];
        let (prev_value, prev_color) = (slot.value, slot.color);
        let Some(anim) = slot.anim.as_mut() else {
            return (false, false);
        };
        let mut dt = anim_dt;
        let done = loop {
            if !anim.step(dt, preference) {
                break false;
            }
            let Some((next, color)) = slot.tail.next() else {
                slot.tail = Default::default();
                break true;
            };
            // Carry exact overshoot in animation seconds across MAX_ANIMATION_NODES seams within
            // the SAME tick (zero 1-frame stitch latency), before sampling any dependents.
            dt = anim.overshoot_s();
            *anim = if let Some(to) = color {
                let from = slot.kind.tint(anim.value(), slot.color);
                slot.kind = ValueKind::ColorSource { from, to };
                next.start(0.0, 0.0, preference)
            } else {
                next.start(anim.value(), anim.velocity(), preference)
            };
            self.next_serial = self.next_serial.wrapping_add(1);
            slot.anim_serial = self.next_serial;
            slot.traj_epoch = self.next_serial;
            self.notify.push(idx as u32);
        };
        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
        slot.color = slot.kind.tint(slot.value, slot.color);
        let still_active = if done {
            slot.anim = None;
            slot.upstream_animating = false;
            if let Some(cb) = self.callbacks[idx].take() {
                self.completions.push((cb, true));
            }
            self.notify.push(idx as u32);
            false
        } else {
            slot.upstream_animating = true;
            true
        };
        let moved = slot.value.to_bits() != prev_value.to_bits() || slot.color != prev_color;
        if moved {
            slot.changed_mask |= super::CHANGED_ALL;
        }
        (still_active, moved)
    }

    /// Fast-advances every animating source (both finite and infinite, including `slot.tail`
    /// handoffs and completions) by `skip` seconds before substepping the capped tail window.
    fn fast_advance_sources(&mut self, skip: f32) {
        let mut changed = false;
        for i in 0..self.order.len() {
            let idx = self.order[i] as usize;
            if matches!(self.slots[idx].kind, ValueKind::Source | ValueKind::ColorSource { .. })
                && self.slots[idx].anim.is_some()
            {
                let (_, moved) = self.advance_source_slot(idx, skip);
                changed |= moved;
            }
        }
        if changed {
            self.publish_dirty = true;
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
    }

    /// One topological pass: steps animations by `dt`, retargets followers, and maps derived
    /// values; then notifies the observer of changed trajectories.
    ///
    /// When spring followers track an actively animating source over a coarse `dt` (Web clocked
    /// mode or large tick deltas), caps substepping to [`MAX_SUBSTEP_WINDOW_S`] (fast-advancing
    /// all animating sources across the skipped prefix) and substeps the remaining window with a
    /// bounded integer step count at `<= 1/120 s`.
    pub(super) fn refresh(&mut self, dt: f32) {
        self.time_s += f64::from(dt);
        let anim_dt = crate::scale_dt(dt, self.time_scale);
        if !anim_dt.is_finite() || anim_dt <= 0.0 {
            self.step_once(0.0);
            self.notify_observer();
            return;
        }
        let need_substep = self.spring_follower_count > 0
            && anim_dt > FOLLOWER_SUBSTEP_S
            && (self.clocked || anim_dt > 1.0 / 30.0)
            && self.has_animating_upstream_of_spring();
        if !need_substep {
            self.step_once(anim_dt);
            self.notify_observer();
            return;
        }
        let mut remaining = anim_dt;
        if remaining > MAX_SUBSTEP_WINDOW_S {
            let skip = remaining - MAX_SUBSTEP_WINDOW_S;
            self.fast_advance_sources(skip);
            remaining = MAX_SUBSTEP_WINDOW_S;
        }
        let steps = ((remaining / FOLLOWER_SUBSTEP_S).ceil() as usize).clamp(1, MAX_SUBSTEPS);
        let h = remaining / steps as f32;
        for step in 0..steps {
            if !self.has_animating_upstream_of_spring() {
                self.step_once(h * (steps - step) as f32);
                break;
            }
            self.step_once(h);
        }
        self.notify_observer();
    }

    fn step_once(&mut self, anim_dt: f32) {
        let pause_s = VelocityTrackerConfig::DRAG.pause_reset_ms.as_u64() as f64 / 1000.0;
        let preference = self.preference;
        let mut active = false;
        let mut changed = false;
        for i in 0..self.order.len() {
            let idx = self.order[i] as usize;
            let kind = self.slots[idx].kind;
            if matches!(kind, ValueKind::Source | ValueKind::ColorSource { .. }) {
                if self.slots[idx].anim.is_some() {
                    let (still_active, moved) = self.advance_source_slot(idx, anim_dt);
                    active |= still_active;
                    changed |= moved;
                } else {
                    let slot = &mut self.slots[idx];
                    slot.upstream_animating = false;
                    if slot.velocity != 0.0 {
                        // Drag velocity decays to zero once `set` pauses (frame time, so it is
                        // deterministic under ticks and follows the clock on the Web).
                        if self.time_s - slot.set_at_s > pause_s {
                            slot.velocity = 0.0;
                        }
                        active |= slot.velocity != 0.0;
                    }
                }
                continue;
            }
            let upstream = kind.source().map(|s| {
                let src = &self.slots[s as usize];
                (src.value, src.velocity, src.traj_epoch, src.upstream_animating)
            });
            let slot = &mut self.slots[idx];
            let (prev_value, prev_color) = (slot.value, slot.color);
            match (kind, upstream) {
                (ValueKind::Spring { spec, .. }, Some((target, _, src_epoch, src_animating))) => {
                    let epoch_changed = slot.follow_source_epoch != src_epoch;
                    if epoch_changed {
                        slot.follow_source_epoch = src_epoch;
                        self.next_serial = self.next_serial.wrapping_add(1);
                        slot.anim_serial = self.next_serial;
                        slot.traj_epoch = self.next_serial;
                        self.notify.push(idx as u32);
                    }
                    if preference.is_reduced() {
                        slot.anim = None;
                        slot.follow_target = target;
                        slot.value = target;
                        slot.velocity = 0.0;
                        slot.upstream_animating = src_animating;
                        if src_animating {
                            active = true;
                        }
                    } else {
                        let moving = slot.anim.is_some() || slot.value.to_bits() != target.to_bits();
                        if (moving && slot.follow_target.to_bits() != target.to_bits())
                            || (slot.anim.is_none() && moving)
                        {
                            slot.follow_target = target;
                            slot.anim = Some(ActiveAnimation::follower(
                                target,
                                spec,
                                slot.value,
                                slot.velocity,
                                preference,
                            ));
                            if !self.clocked && !epoch_changed {
                                self.next_serial = self.next_serial.wrapping_add(1);
                                slot.anim_serial = self.next_serial;
                                slot.traj_epoch = self.next_serial;
                                self.notify.push(idx as u32);
                            }
                        }
                        if let Some(anim) = slot.anim.as_mut() {
                            let done = anim.step(anim_dt, preference);
                            (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                            if done {
                                slot.anim = None;
                                if !src_animating {
                                    self.notify.push(idx as u32);
                                }
                            } else {
                                active = true;
                            }
                        }
                        slot.upstream_animating = src_animating || slot.anim.is_some();
                        if src_animating {
                            active = true;
                        }
                    }
                }
                (kind, Some((v, vel, src_epoch, src_animating))) => {
                    slot.traj_epoch = src_epoch;
                    slot.upstream_animating = src_animating;
                    let color;
                    (slot.value, slot.velocity, color) = kind.derive_from(v, vel);
                    if kind.is_color() {
                        slot.color = color;
                    }
                }
                _ => {}
            }
            let moved = slot.value.to_bits() != prev_value.to_bits() || slot.color != prev_color;
            if moved {
                slot.changed_mask |= super::CHANGED_ALL;
            }
            changed |= moved;
        }
        self.needs_frame = active;
        self.publish_dirty |= changed;
        if changed {
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
    }

    /// Advances `slot`'s active animation to presentation elapsed `t_s`, crossing any queued
    /// multi-part `Timeline` seams within the same sync with exact overshoot carryover and
    /// bringing downstream spring followers forward to the exact same instant.
    pub(super) fn seek_slot_with_tail(&mut self, idx: usize, t_s: f32) {
        let preference = self.preference;
        let Some(old_elapsed) = self.slots.get(idx).and_then(|s| s.anim.as_ref()).map(|a| a.elapsed_s()) else {
            return;
        };
        let target_s = if t_s.is_finite() { t_s.max(0.0) } else { old_elapsed };
        let delta = (target_s - old_elapsed).max(0.0);
        if self.spring_follower_count > 0 && delta > 0.0 && delta <= MAX_SUBSTEP_WINDOW_S {
            self.advance_slot_and_dependents(idx, delta);
            return;
        }
        let Some(slot) = self.slots.get_mut(idx) else {
            return;
        };
        let Some(anim) = slot.anim.as_mut() else {
            return;
        };
        let mut finished = anim.seek(target_s);
        while finished {
            let Some((next, color)) = slot.tail.next() else {
                slot.tail = Default::default();
                break;
            };
            let leftover = anim.overshoot_s();
            *anim = if let Some(to) = color {
                let from = slot.kind.tint(anim.value(), slot.color);
                slot.kind = ValueKind::ColorSource { from, to };
                next.start(0.0, 0.0, preference)
            } else {
                next.start(anim.value(), anim.velocity(), preference)
            };
            finished = anim.step(leftover, preference);
        }
        let tint = slot.kind.tint(anim.value(), slot.color);
        let moved = slot.value.to_bits() != anim.value().to_bits() || tint != slot.color;
        slot.color = tint;
        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
        if moved {
            slot.changed_mask |= super::CHANGED_ALL;
            self.publish_dirty = true;
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
    }

    /// Substeps `root_idx` and its topological dependents by `delta` seconds (for presentation
    /// clock read-back before interruption) without touching unrelated animations.
    fn advance_slot_and_dependents(&mut self, root_idx: usize, delta: f32) {
        let preference = self.preference;
        let mut affected = vec![false; self.slots.len()];
        if root_idx >= affected.len() {
            return;
        }
        affected[root_idx] = true;
        for &o in &self.order {
            let i = o as usize;
            if let Some(src) = self.slots[i].kind.source()
                && affected.get(src as usize).copied().unwrap_or(false)
            {
                affected[i] = true;
            }
        }
        let steps = ((delta / FOLLOWER_SUBSTEP_S).ceil() as usize).clamp(1, MAX_SUBSTEPS);
        let h = delta / steps as f32;
        let mut any_moved = false;
        for _ in 0..steps {
            for pos in 0..self.order.len() {
                let i = self.order[pos] as usize;
                if !affected[i] {
                    continue;
                }
                let kind = self.slots[i].kind;
                let upstream = kind.source().map(|s| {
                    let src = &self.slots[s as usize];
                    (src.value, src.velocity)
                });
                let slot = &mut self.slots[i];
                let (prev_v, prev_c) = (slot.value, slot.color);
                if i == root_idx {
                    if let Some(anim) = slot.anim.as_mut() {
                        let mut step_dt = h;
                        loop {
                            if !anim.step(step_dt, preference) {
                                break;
                            }
                            let Some((next, color)) = slot.tail.next() else {
                                slot.tail = Default::default();
                                break;
                            };
                            step_dt = anim.overshoot_s();
                            *anim = if let Some(to) = color {
                                let from = slot.kind.tint(anim.value(), slot.color);
                                slot.kind = ValueKind::ColorSource { from, to };
                                next.start(0.0, 0.0, preference)
                            } else {
                                next.start(anim.value(), anim.velocity(), preference)
                            };
                        }
                        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                        slot.color = slot.kind.tint(slot.value, slot.color);
                    }
                } else if let (ValueKind::Spring { spec, .. }, Some((target, _))) = (kind, upstream) {
                    if preference.is_reduced() {
                        slot.anim = None;
                        slot.follow_target = target;
                        slot.value = target;
                        slot.velocity = 0.0;
                    } else {
                        let moving = slot.anim.is_some() || slot.value.to_bits() != target.to_bits();
                        if moving && (slot.follow_target.to_bits() != target.to_bits() || slot.anim.is_none()) {
                            slot.follow_target = target;
                            slot.anim = Some(ActiveAnimation::follower(
                                target,
                                spec,
                                slot.value,
                                slot.velocity,
                                preference,
                            ));
                        }
                        if let Some(anim) = slot.anim.as_mut() {
                            let done = anim.step(h, preference);
                            (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                            if done {
                                slot.anim = None;
                            }
                        }
                    }
                } else if let Some((v, vel)) = upstream {
                    let color;
                    (slot.value, slot.velocity, color) = kind.derive_from(v, vel);
                    if kind.is_color() {
                        slot.color = color;
                    }
                }
                if slot.value.to_bits() != prev_v.to_bits() || slot.color != prev_c {
                    slot.changed_mask |= super::CHANGED_ALL;
                    any_moved = true;
                }
            }
        }
        if any_moved {
            self.publish_dirty = true;
            self.override_epoch = self.override_epoch.wrapping_add(1);
        }
    }
}
