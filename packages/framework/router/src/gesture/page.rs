//! A continuous page coordinate shared by tab strips and two-stop panels.

use nativeview_physics::{DecaySpec, RubberBandSpec, SpringSpec, SpringState};

use super::{DragAxis, EdgeSwipeConfig, EdgeSwipeOutcome, PresentationDrag};

/// Horizontal, interruptible one-finger motion in page units. The same coordinate drives
/// the page transforms, indicator and scrim. All samples use logical pixels and microseconds.
#[derive(Clone, Copy)]
pub struct PageSwipe {
    drag: PresentationDrag,
    config: EdgeSwipeConfig,
    spring: SpringState,
    last: usize,
    origin: f32,
}

fn settling_spring() -> SpringSpec {
    SpringSpec::from_duration_bounce(0.32, 0.)
}

impl PageSwipe {
    /// Start settled at the selected index. Zero or one page disables tracking.
    pub fn new(count: usize, active: usize, config: EdgeSwipeConfig) -> Self {
        let last = count.saturating_sub(1);
        let origin = active.min(last) as f32;
        Self {
            drag: PresentationDrag::default(),
            config,
            spring: SpringState::settled(origin),
            last,
            origin,
        }
    }

    pub(crate) fn config(self) -> EdgeSwipeConfig {
        self.config
    }

    /// The elastic page position including any overscroll.
    pub fn position(&self) -> f32 {
        self.spring.value
    }

    /// Indicator position in the closed interval from zero to the last page.
    pub fn progress(&self) -> f32 {
        self.position().clamp(0., self.last as f32)
    }

    /// Resting destination, even during an animation.
    pub fn target(&self) -> usize {
        self.spring.target as usize
    }

    /// Is this pointer the owner of the sequence?
    pub fn owns(&self, id: u32) -> bool {
        self.drag.is_armed() && self.drag.pointer_id == id
    }

    /// Whether horizontal movement captured the pointer.
    pub fn dragging(&self) -> bool {
        self.drag.dragging
    }

    pub(crate) fn contact_drags(&self) -> Option<bool> {
        self.drag.contact_drags()
    }

    /// Arm one pointer. A second finger cannot take over an active or pending gesture.
    pub fn begin(&mut self, id: u32, x: f32, y: f32, width: f32, us: u64) -> bool {
        if id == nativeview_abi::NV_POINTER_ID_ALL {
            return false;
        }
        if self.owns(id) {
            self.drag.reset();
        }
        let outcome = self
            .drag
            .down(DragAxis::Horizontal, id, x, y, width, us, self.last > 0);
        if outcome != EdgeSwipeOutcome::Pending {
            return false;
        }
        let edge = self.progress();
        self.origin =
            edge + RubberBandSpec::apple().inverse((self.position() - edge) * width, width) / width;
        true
    }

    fn direction(&self) -> f32 {
        if self.config.rtl { 1. } else { -1. }
    }

    /// Bounded panels yield an outward pull before horizontal capture. During a
    /// flight both directions are valid until the panel reaches a stop.
    pub(crate) fn outward(&self, x: f32) -> bool {
        let delta = (x - self.drag.start_x) * self.direction();
        delta.abs() > self.config.drag_slop
            && ((self.origin <= 0. && delta < 0.)
                || (self.origin >= self.last as f32 && delta > 0.))
    }

    /// Update the position. Returns true only for captured horizontal motion.
    pub fn drag(&mut self, id: u32, x: f32, y: f32, us: u64) -> bool {
        matches!(
            self.drag.move_ptr(self.config, id, x, y, us),
            EdgeSwipeOutcome::Updated(_)
        ) && self.follow(x)
    }

    fn follow(&mut self, x: f32) -> bool {
        let delta = (x - self.drag.start_x) * self.direction();
        let width = self.drag.span;
        let raw = self.origin + delta / width;
        if !raw.is_finite() {
            return false;
        }
        // One gesture can reveal exactly one neighbor on either side.
        let raw = raw.clamp(self.spring.target - 1., self.spring.target + 1.);
        let edge = raw.clamp(0., self.last as f32);
        let elastic = RubberBandSpec::apple().forward((raw - edge) * width, width);
        self.spring.value = edge + elastic / width;
        self.spring.velocity = 0.;
        true
    }

    /// Release a horizontal drag and return the proposed destination. A cancelled gesture,
    /// vertical scroll, foreign pointer or invalid release cannot select a page.
    pub fn release(&mut self, id: u32, x: f32, y: f32, us: u64) -> Option<usize> {
        if !self.owns(id) {
            return None;
        }
        if !self.dragging() || !y.is_finite() || !self.follow(x) {
            self.cancel(id);
            return None;
        }
        self.drag.lift(x, y, us);
        let width = self.drag.span;
        let spec = DecaySpec::apple();
        let velocity = (self.direction() * self.drag.velocity_dp_s())
            .clamp(-spec.max_velocity, spec.max_velocity);
        let target = self.spring.target;
        let origin = self.origin.clamp(0., self.last as f32);
        let position = self.progress();
        let delta = position - origin;
        let projected = if self.config.commit_velocity > 0. {
            position + spec.projected_distance(velocity) / width
        } else {
            position
        };
        let flick = self.config.commit_velocity > 0.
            && velocity.abs() >= self.config.commit_velocity
            && velocity * delta > 0.;
        let distance = position - target;
        let next = if origin != target && (origin - target) * distance > 0. {
            // Between stops, a flick chooses the stop in the direction of the new
            // gesture. Otherwise let the projected midpoint decide.
            let toward_other = (origin - target).signum();
            let go_back = if flick {
                toward_other * velocity > 0.
            } else {
                (projected - target) * toward_other >= 0.5
            };
            if go_back {
                target + toward_other
            } else {
                target
            }
        } else if distance != 0.
            && distance * delta > 0.
            && (flick
                || (projected - target) * distance.signum()
                    >= self.config.commit_progress.clamp(0., 1.))
        {
            target + distance.signum()
        } else {
            target
        };
        let next = next.clamp(0., self.last as f32) as usize;
        self.spring.velocity = if velocity * (next as f32 - self.position()) > 0. {
            velocity / width
        } else {
            0.
        };
        self.settle_to(next);
        Some(next)
    }

    /// Give up the current drag and return to the last committed page.
    pub fn cancel(&mut self, id: u32) -> bool {
        if !self.drag.is_armed() || (id != nativeview_abi::NV_POINTER_ID_ALL && !self.owns(id)) {
            return false;
        }
        self.settle_to(self.target());
        true
    }

    /// Retarget from the current visual position, e.g. after a guard vetoes a proposed switch.
    pub fn settle_to(&mut self, index: usize) {
        self.drag.reset();
        self.spring.retarget(index.min(self.last) as f32);
        // At critical damping the fastest approach without overshoot is ω times
        // the remaining distance. Preserve slower finger velocities exactly.
        let distance = self.spring.target - self.spring.value;
        let max_speed = settling_spring().angular_frequency() * distance.abs();
        self.spring.velocity = self.spring.velocity.clamp(-max_speed, max_speed);
        if self.config.reduced_motion {
            self.spring.snap_to_target();
        }
    }

    /// Step the settling spring in seconds. Returns whether to request another frame.
    pub fn advance(&mut self, seconds: f32) -> bool {
        if self.drag.is_armed() {
            return false;
        }
        !self.spring.step(&settling_spring(), seconds)
    }
}
