//! Topological motion graph advancement and timeline part handoff.

use super::{ActiveAnimation, MotionValueArena, ValueKind, VelocityTrackerConfig};

impl MotionValueArena {
    /// One topological pass: steps animations by `dt`, retargets followers, and maps derived
    /// values; then notifies the observer of changed trajectories.
    pub(super) fn refresh(&mut self, dt: f32) {
        self.time_s += f64::from(dt);
        let anim_dt = crate::scale_dt(dt, self.time_scale);
        let pause_s = VelocityTrackerConfig::DRAG.pause_reset_ms.as_u64() as f64 / 1000.0;
        let preference = self.preference;
        let mut active = false;
        let mut changed = false;
        for i in 0..self.order.len() {
            let idx = self.order[i] as usize;
            let kind = self.slots[idx].kind;
            let upstream = kind.source().map(|s| {
                let src = &self.slots[s as usize];
                let target = match (&src.anim, self.clocked) {
                    (Some(anim), true) => anim.final_value().unwrap_or(src.value),
                    _ => src.value,
                };
                (src.value, src.velocity, target)
            });
            let slot = &mut self.slots[idx];
            let (prev_value, prev_color) = (slot.value, slot.color);
            match (kind, upstream) {
                (ValueKind::Source | ValueKind::ColorSource { .. }, _) => {
                    if let Some(anim) = slot.anim.as_mut() {
                        let mut dt = anim_dt;
                        let done = loop {
                            if !anim.step(dt, preference) {
                                break false;
                            }
                            let Some((next, color)) = slot.tail.next() else {
                                slot.tail = Default::default();
                                break true;
                            };
                            // Carry exact overshoot in animation seconds across MAX_ANIMATION_NODES
                            // seams within the SAME tick (zero 1-frame stitch latency), before
                            // sampling any dependents or publishing this frame.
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
                            self.notify.push(idx as u32);
                        };
                        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                        slot.color = slot.kind.tint(slot.value, slot.color);
                        if done {
                            slot.anim = None;
                            if let Some(cb) = self.callbacks[idx].take() {
                                self.completions.push((cb, true));
                            }
                            self.notify.push(idx as u32);
                        } else {
                            active = true;
                        }
                    } else if slot.velocity != 0.0 {
                        // Drag velocity decays to zero once `set` pauses (frame time, so it is
                        // deterministic under ticks and follows the clock on the Web).
                        if self.time_s - slot.set_at_s > pause_s {
                            slot.velocity = 0.0;
                        }
                        active |= slot.velocity != 0.0;
                    }
                }
                (ValueKind::Spring { spec, .. }, Some((_, _, target))) => {
                    let moving = slot.anim.is_some() || slot.value.to_bits() != target.to_bits();
                    if moving && slot.follow_target.to_bits() != target.to_bits() || slot.anim.is_none() && moving {
                        self.next_serial = self.next_serial.wrapping_add(1);
                        slot.anim_serial = self.next_serial;
                        slot.follow_target = target;
                        slot.anim = Some(ActiveAnimation::follower(target, spec, slot.value, slot.velocity, preference));
                        self.notify.push(idx as u32);
                    }
                    if let Some(anim) = slot.anim.as_mut() {
                        let done = anim.step(anim_dt, preference);
                        (slot.value, slot.velocity) = (anim.value(), anim.velocity());
                        if done {
                            slot.anim = None;
                            self.notify.push(idx as u32);
                        } else {
                            active = true;
                        }
                    }
                }
                (kind, Some((v, vel, _))) => {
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
        self.notify_observer();
    }

    /// Advances `slot`'s active animation to presentation elapsed `t_s`, crossing any queued
    /// multi-part `Timeline` seams within the same sync with exact overshoot carryover.
    pub(super) fn seek_slot_with_tail(&mut self, idx: usize, t_s: f32) {
        let preference = self.preference;
        let Some(slot) = self.slots.get_mut(idx) else {
            return;
        };
        let Some(anim) = slot.anim.as_mut() else {
            return;
        };
        let mut finished = anim.seek(t_s);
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
}
