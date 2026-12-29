//! Inertial coasting, spring settling, rubber-band projection, and detent sync for [`super::AngularDrag`].

use nativeview_physics::{DecayState, SpringState};

use super::config::{
    angular_rubber_forward, angular_rubber_inverse, signed_turns, wrap_angle_0_tau,
    AngularDetentIndex, DEFAULT_ANGULAR_MIN_RADIUS,
};
use super::{AngularDrag, AngularDragPhase, AngularDragSample};

impl AngularDrag {
    /// Advances inertial coasting or spring settling by `dt_s` seconds. Zero allocations.
    pub fn step(&mut self, dt_s: f32) -> AngularDragSample {
        if !self.is_animating() || !dt_s.is_finite() || dt_s <= 0.0 {
            return self.make_sample(0.0, None);
        }
        if self.config.reduced_motion {
            return self.snap_immediately();
        }
        let dt = dt_s.min(0.1);
        let prev = self.angle_rad;

        match self.phase {
            AngularDragPhase::Coasting => self.step_coasting(dt),
            AngularDragPhase::Settling => self.step_settling(dt),
            AngularDragPhase::Idle | AngularDragPhase::Dragging => {}
        }

        let delta = self.angle_rad - prev;
        let crossed = self.sync_detent();
        self.make_sample(delta, crossed)
    }

    fn step_coasting(&mut self, dt: f32) {
        let settled = self.decay.step(&self.config.decay, dt);
        let next_angle = self.decay.value;
        let next_vel = self.decay.velocity;

        if let Some((lo, hi)) = self.config.bounds.range()
            && (next_angle <= lo || next_angle >= hi)
        {
            let bound = if next_angle <= lo { lo } else { hi };
            let target = self.resting_target_for(bound);
            if self.config.bounds.rubber_band_params().is_some() && next_vel.abs() > 0.35 {
                let bounce_v = next_vel * 0.22;
                self.angle_rad = bound;
                self.raw_angle_rad = bound;
                self.overscroll_rad = 0.0;
                self.spring = SpringState::with_velocity(bound, bounce_v, target);
                self.velocity_rad_s = bounce_v;
                self.phase = AngularDragPhase::Settling;
            } else {
                self.angle_rad = target;
                self.raw_angle_rad = target;
                self.overscroll_rad = 0.0;
                self.velocity_rad_s = 0.0;
                self.decay = DecayState::settled(target);
                self.phase = AngularDragPhase::Idle;
            }
            return;
        }

        self.angle_rad = next_angle;
        self.raw_angle_rad = next_angle;
        self.overscroll_rad = 0.0;
        self.velocity_rad_s = next_vel;

        if let Some(detents) = self.config.detents.filter(|d| d.snap_on_release) {
            let handoff_v =
                (detents.spacing_rad * 2.5).max(self.config.decay.stop_velocity_eps * 2.0);
            if settled || next_vel.abs() <= handoff_v {
                let projected = next_angle + self.config.decay.projected_distance(next_vel);
                let (_, target) = detents.nearest_in_bounds(projected, self.config.bounds);
                if (target - next_angle).abs() <= self.config.spring.rest_displacement
                    && next_vel.abs() <= self.config.spring.rest_velocity
                {
                    self.angle_rad = target;
                    self.raw_angle_rad = target;
                    self.velocity_rad_s = 0.0;
                    self.phase = AngularDragPhase::Idle;
                } else {
                    self.spring = SpringState::with_velocity(next_angle, next_vel, target);
                    self.phase = AngularDragPhase::Settling;
                }
            }
        } else if settled {
            self.velocity_rad_s = 0.0;
            self.phase = AngularDragPhase::Idle;
        }
    }

    fn step_settling(&mut self, dt: f32) {
        let settled = self.spring.step(&self.config.spring, dt);
        if settled {
            let target = self.config.bounds.clamp(self.spring.target);
            self.angle_rad = target;
            self.raw_angle_rad = target;
            self.overscroll_rad = 0.0;
            self.velocity_rad_s = 0.0;
            self.phase = AngularDragPhase::Idle;
        } else {
            self.angle_rad = self.spring.value;
            self.raw_angle_rad = self.spring.value;
            self.velocity_rad_s = self.spring.velocity;
            self.overscroll_rad = self.overscroll_of(self.angle_rad);
        }
    }

    pub(super) fn start_detent_settle_or_idle(&mut self, launch_v: f32) -> AngularDragSample {
        let prev = self.angle_rad;
        if let Some(detents) = self.config.detents.filter(|d| d.snap_on_release) {
            let (_, target) = detents.nearest_in_bounds(self.angle_rad, self.config.bounds);
            if (target - self.angle_rad).abs() > self.config.spring.rest_displacement {
                self.spring = SpringState::with_velocity(self.angle_rad, launch_v, target);
                self.velocity_rad_s = launch_v;
                self.phase = AngularDragPhase::Settling;
                return self.make_sample(0.0, None);
            }
            self.angle_rad = target;
            self.raw_angle_rad = target;
        }
        self.overscroll_rad = 0.0;
        self.velocity_rad_s = 0.0;
        self.phase = AngularDragPhase::Idle;
        let crossed = self.sync_detent();
        self.make_sample(self.angle_rad - prev, crossed)
    }

    pub(super) fn snap_immediately(&mut self) -> AngularDragSample {
        let prev = self.angle_rad;
        let target = self.resting_target_for(self.angle_rad);
        self.angle_rad = target;
        self.raw_angle_rad = target;
        self.overscroll_rad = 0.0;
        self.velocity_rad_s = 0.0;
        self.decay = DecayState::settled(target);
        self.spring = SpringState::settled(target);
        self.phase = AngularDragPhase::Idle;
        let crossed = self.sync_detent();
        self.make_sample(target - prev, crossed)
    }

    #[inline]
    pub(super) fn resting_target_for(&self, angle_rad: f32) -> f32 {
        let clamped = self.config.bounds.clamp(angle_rad);
        match self.config.detents.filter(|d| d.snap_on_release) {
            Some(detents) => detents.nearest_in_bounds(clamped, self.config.bounds).1,
            None => clamped,
        }
    }

    pub(super) fn apply_raw_delta(&mut self, raw_delta: f32) {
        let mut raw = self.raw_angle_rad + raw_delta;
        match self.config.bounds.range() {
            None => {
                self.raw_angle_rad = raw;
                self.angle_rad = raw;
                self.overscroll_rad = 0.0;
            }
            Some((lo, hi)) => {
                if let Some((rb, range_rad)) = self.config.bounds.rubber_band_params() {
                    let max_raw_over = range_rad * 4.0;
                    if raw < lo {
                        raw = raw.max(lo - max_raw_over);
                        let over = angular_rubber_forward(rb, raw - lo, range_rad);
                        self.raw_angle_rad = raw;
                        self.overscroll_rad = over;
                        self.angle_rad = lo + over;
                    } else if raw > hi {
                        raw = raw.min(hi + max_raw_over);
                        let over = angular_rubber_forward(rb, raw - hi, range_rad);
                        self.raw_angle_rad = raw;
                        self.overscroll_rad = over;
                        self.angle_rad = hi + over;
                    } else {
                        self.raw_angle_rad = raw;
                        self.overscroll_rad = 0.0;
                        self.angle_rad = raw;
                    }
                } else {
                    let clamped = raw.clamp(lo, hi);
                    self.raw_angle_rad = clamped;
                    self.angle_rad = clamped;
                    self.overscroll_rad = 0.0;
                }
            }
        }
    }

    #[inline]
    pub(super) fn invert_visual_to_raw(&self, visual: f32) -> f32 {
        let Some((lo, hi)) = self.config.bounds.range() else {
            return visual;
        };
        let Some((rb, range_rad)) = self.config.bounds.rubber_band_params() else {
            return visual.clamp(lo, hi);
        };
        if visual < lo {
            lo + angular_rubber_inverse(rb, visual - lo, range_rad)
        } else if visual > hi {
            hi + angular_rubber_inverse(rb, visual - hi, range_rad)
        } else {
            visual
        }
    }

    #[inline]
    fn overscroll_of(&self, angle_rad: f32) -> f32 {
        match self.config.bounds.range() {
            Some((lo, _)) if angle_rad < lo => angle_rad - lo,
            Some((_, hi)) if angle_rad > hi => angle_rad - hi,
            _ => 0.0,
        }
    }

    #[inline]
    pub(super) fn effective_min_radius(&self) -> f32 {
        if self.config.min_radius.is_finite() && self.config.min_radius >= 0.0 {
            self.config.min_radius
        } else {
            DEFAULT_ANGULAR_MIN_RADIUS
        }
    }

    #[inline]
    pub(super) fn sync_detent(&mut self) -> Option<i32> {
        let next = self.config.detents.map(|d| AngularDetentIndex(d.index_for(self.angle_rad)));
        let crossed = if next != self.detent_index { next.map(AngularDetentIndex::raw) } else { None };
        self.detent_index = next;
        crossed
    }

    #[inline]
    pub(super) fn make_sample(&self, delta_rad: f32, detent_crossed: Option<i32>) -> AngularDragSample {
        AngularDragSample {
            phase: self.phase,
            angle_rad: self.angle_rad,
            raw_angle_rad: self.raw_angle_rad,
            delta_rad,
            wrapped_angle_rad: wrap_angle_0_tau(self.angle_rad),
            turns: signed_turns(self.angle_rad),
            radius: self.radius,
            velocity_rad_s: self.velocity_rad_s,
            in_dead_zone: self.in_dead_zone,
            overscroll_rad: self.overscroll_rad,
            detent_index: self.detent_index,
            detent_crossed,
            animating: self.is_animating(),
        }
    }
}
