//! Velocity of a navigation drag along one axis, in logical pixels per second.

use nativeview_physics::VelocityTrackerConfig;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct DragVelocity {
    // Hosts can deliver many coordinates with one timestamp. Only elapsed time
    // advances the distance anchor, but every coordinate can reverse the drag.
    anchor: f32,
    anchor_us: u64,
    // If the whole flick arrived in one end-stamped batch, its first
    // coordinate alone cannot describe the travel since the press.
    first_interval_us: u64,
    pub(super) latest: f32,
    pub(super) speed: f32,
}

impl DragVelocity {
    pub(super) const fn new(position: f32, us: u64) -> Self {
        Self { anchor: position, latest: position, anchor_us: us, first_interval_us: 0, speed: 0. }
    }

    fn elapsed(&mut self, position: f32, us: u64) -> Option<u64> {
        let elapsed = us.checked_sub(self.anchor_us)?;
        if !position.is_finite() {
            return None;
        }
        if elapsed > VelocityTrackerConfig::DRAG.pause_reset_ms.as_u64() * 1_000 {
            *self = Self::new(position, us);
            return None;
        }
        Some(elapsed)
    }

    /// Measure a lift from the newest coordinate. Charging a coalesced
    /// batch to the short time since its end would invent a fling.
    pub(super) fn lift(&mut self, position: f32, us: u64, flipped: bool) {
        let Some(elapsed) = self.elapsed(position, us) else { return };
        let config = VelocityTrackerConfig::DRAG;
        let minimum = config.min_dt_ms.as_u64() * 1_000;
        let sign = if flipped { -1. } else { 1. };
        if self.first_interval_us > 0 && self.latest != self.anchor {
            let tail = (self.latest - self.anchor) * sign;
            self.speed = (self.speed + tail * 1_000_000. / self.first_interval_us as f32)
                .clamp(-config.max_velocity, config.max_velocity);
        }
        if self.speed != 0. {
            let step = (position - self.latest) * sign;
            // Less than one reliable sample of additional travel in the same
            // direction cannot replace the measured velocity. A reversal can.
            if step * self.speed >= 0. && step.abs() <= self.speed.abs() * minimum as f32 / 1_000_000. {
                return;
            }
            self.anchor = self.latest;
        }
        let interval = if elapsed == 0 { 0 } else { elapsed.max(minimum) };
        self.measure(position, us, flipped, interval);
    }

    pub(super) fn sample(&mut self, position: f32, us: u64, flipped: bool) {
        if let Some(elapsed) = self.elapsed(position, us) {
            self.measure(position, us, flipped, elapsed);
        }
    }

    fn measure(&mut self, position: f32, us: u64, flipped: bool, elapsed: u64) {
        let config = VelocityTrackerConfig::DRAG;
        let grouped = self.latest != self.anchor;
        // A stationary lift preserves measured momentum. If all the movement
        // shared the press timestamp, this can be the first measurable interval.
        if position == self.latest && (!grouped || self.speed != 0.) {
            return;
        }

        let sign = if flipped { -1. } else { 1. };
        let step = (position - self.latest) * sign;
        let reversed = step * self.speed < 0. || step * (self.latest - self.anchor) * sign < 0.;
        if reversed {
            // Start the new direction at the turning point, including when that
            // point and the reversal are in the same timestamp group.
            self.speed = 0.;
            self.first_interval_us = 0;
            self.anchor = self.latest;
        }
        self.latest = position;
        if elapsed == 0 {
            return;
        }
        self.first_interval_us = if !grouped && !reversed && self.speed == 0. { elapsed } else { 0 };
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
