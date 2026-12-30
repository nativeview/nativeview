//! Velocity of a navigation drag along one axis, in logical pixels per second.

use nativeview_physics::VelocityTrackerConfig;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    // Hosts can deliver many coordinates with one timestamp. Only elapsed time
    // advances the distance anchor, but every coordinate can reverse the drag.
    anchor: f32,
    anchor_us: u64,
    pub(super) latest: f32,
    pub(super) speed: f32,
}

impl DragVelocity {
    pub(super) const fn new(position: f32, us: u64) -> Self {
        Self { anchor: position, latest: position, anchor_us: us, speed: 0. }
    }

    pub(super) fn sample(&mut self, position: f32, us: u64, flipped: bool) {
        let Some(elapsed) = us.checked_sub(self.anchor_us) else { return };
        if !position.is_finite() {
            return;
        }
        let config = VelocityTrackerConfig::DRAG;
        if elapsed > config.pause_reset_ms.as_u64() * 1_000 {
            *self = Self::new(position, us);
            return;
        }
        let grouped = self.latest != self.anchor;
        // A stationary lift preserves measured momentum. If all the movement
        // shared the press timestamp, this can be the first measurable interval.
        if position == self.latest && (!grouped || self.speed != 0.) {
            return;
        }

        let sign = if flipped { -1. } else { 1. };
        let step = (position - self.latest) * sign;
        if step * self.speed < 0. || step * (self.latest - self.anchor) * sign < 0. {
            // Start the new direction at the turning point, including when that
            // point and the reversal are in the same timestamp group.
            self.speed = 0.;
            self.anchor = self.latest;
        }
        self.latest = position;
        if elapsed == 0 {
            return;
        }
        let distance = (position - self.anchor) * sign;
        let instantaneous = (distance * 1_000_000. / elapsed as f32)
            .clamp(-config.max_velocity, config.max_velocity);
        // A host can stamp a group at its end, making that first sample
        // only a fraction of a complete interval. The next interval has
        // the complete displacement between two distinct timestamp anchors.
        self.speed = if self.speed == 0. || grouped {
            instantaneous
        } else {
            config.alpha * instantaneous + (1. - config.alpha) * self.speed
        };
        self.anchor = position;
        self.anchor_us = us;
    }
}
