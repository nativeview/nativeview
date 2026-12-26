//! A rigid body hanging on an elastic strap ([`Tether`]): a badge on a lanyard, a tag on a cord, a
//! lamp pull.
//!
//! Unlike the closed-form solvers of this crate, a strap that can go slack, fold and swing over its
//! anchor has no analytical solution. [`Tether`] integrates position-based dynamics at a fixed
//! 240 Hz, so its motion does not depend on the frame rate.

use crate::{finite_or, StretchResistance};

/// Fixed integration step in seconds.
const STEP_S: f64 = 1.0 / 240.0;
/// Longest frame that is simulated in full; a stalled frame continues where it was.
const MAX_FRAME_S: f64 = 0.05;
const ITERATIONS: usize = 18;
/// Inverse masses: a strap node, the pivot, and each of the two far corners of the body.
const STRAP_W: f64 = 14.0;
const PIVOT_W: f64 = 1.0;
const CORNER_W: f64 = 1.7;
const BODY_MASS: f64 = 1.0 / PIVOT_W + 2.0 / CORNER_W;
const MAX_SPEED: f64 = 4_200.0;
/// How long everything has to be still before the simulation sleeps.
const SLEEP_AFTER_S: f64 = 0.4;

type Vec2 = [f64; 2];

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(v: Vec2) -> f64 {
    v[0].hypot(v[1])
}

/// Geometry and material of a [`Tether`]. Lengths are logical pixels, `y` points down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TetherSpec {
    /// Strap length from the anchor to the pivot with the body hanging at rest.
    pub length: f32,
    /// Width of the body.
    pub width: f32,
    /// Height of the body, from the pivot at its top centre to its lower edge.
    pub height: f32,
    /// Downward acceleration in px/s².
    pub gravity: f32,
    /// Strap stiffness per unit of body mass in 1/s².
    pub stiffness: f32,
    /// Stretch in px at which the strap has become twice as stiff.
    pub stiffening: f32,
    /// How far the body follows a pointer beyond the reach of the strap.
    pub resistance: StretchResistance,
}

impl TetherSpec {
    /// A woven strap of `length` holding a body of `width` × `height`.
    #[must_use]
    pub const fn new(length: f32, width: f32, height: f32) -> Self {
        Self {
            length,
            width,
            height,
            gravity: 2_300.0,
            stiffness: 900.0,
            stiffening: 220.0,
            resistance: StretchResistance::STRAP,
        }
    }
}

/// Where the body of a [`Tether`] is: its pivot relative to the anchor, and its rotations in the
/// order a transform applies them (`rotate`, `rotate_x`, `rotate_y`, around the pivot).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TetherPose {
    /// Horizontal offset of the pivot from the anchor.
    pub x: f32,
    /// Vertical offset of the pivot from the anchor.
    pub y: f32,
    /// Clockwise swing in degrees.
    pub rotate_deg: f32,
    /// Forward tilt in degrees.
    pub rotate_x_deg: f32,
    /// Twist around the strap in degrees (`180` shows the back).
    pub rotate_y_deg: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Particle {
    at: Vec2,
    before: Vec2,
}

impl Particle {
    fn resting(at: Vec2) -> Self {
        Self { at, before: at }
    }

    fn shift(&mut self, by: Vec2, k: f64) {
        self.at[0] += by[0] * k;
        self.at[1] += by[1] * k;
    }

    /// One Verlet step: keeps `damping` of the velocity, capped at [`MAX_SPEED`].
    fn integrate(&mut self, damping: f64, gravity: f64) {
        let mut v = sub(self.at, self.before);
        v = [v[0] * damping, v[1] * damping + gravity * STEP_S * STEP_S];
        let k = (MAX_SPEED * STEP_S / len(v).max(1e-9)).min(1.0);
        self.before = self.at;
        self.shift(v, k);
    }
}

/// Moves `a` and `b` towards the distance `target`, sharing the correction by inverse mass.
fn link((a, wa): (&mut Particle, f64), (b, wb): (&mut Particle, f64), target: f64, stiffness: f64) {
    let d = sub(b.at, a.at);
    let dist = len(d).max(1e-6);
    let k = stiffness * (dist - target) / dist / (wa + wb);
    a.shift(d, k * wa);
    b.shift(d, -k * wb);
}

#[derive(Debug, Clone, Copy)]
struct Hold {
    pointer: Vec2,
    /// The held point as weights on the pivot and the two far corners.
    weights: [f64; 3],
    /// Signed distance of the held point from the centre line, in body widths.
    side: f64,
}

/// A rotation that springs to a target (radians).
#[derive(Debug, Clone, Copy, Default)]
struct Turn {
    at: f64,
    velocity: f64,
}

impl Turn {
    fn step(&mut self, target: f64, stiffness: f64, damping: f64, push: f64) {
        self.velocity += (stiffness * (target - self.at) - damping * self.velocity + push) * STEP_S;
        self.at += self.velocity * STEP_S;
    }
}

/// A rigid body on an elastic strap of `N` segments, anchored at the origin.
///
/// The strap folds when it is slack. Pulled past its reach it stretches without an end stop, with
/// every further pixel of pull moving the body less, and slings the body back on release.
///
/// ```
/// use nativeview_physics::{Tether, TetherSpec};
///
/// let mut badge = Tether::<7>::new(TetherSpec::new(60.0, 164.0, 240.0));
/// badge.grab(0.0, 180.0);
/// badge.drag(0.0, 900.0);
/// for _ in 0..60 {
///     badge.step(1.0 / 60.0);
/// }
/// assert!(badge.stretch() > 4.0);
///
/// badge.release();
/// while badge.step(1.0 / 60.0) {}
/// assert!((badge.pose().y - 60.0).abs() < 1.0);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Tether<const N: usize> {
    spec: TetherSpec,
    /// Strap nodes after the anchor; the last one is the pivot.
    strap: [Particle; N],
    /// Lower left and lower right corner of the body.
    corners: [Particle; 2],
    twist: Turn,
    tilt: Turn,
    turned: bool,
    hold: Option<Hold>,
    pending_s: f64,
    still_s: f64,
}

impl<const N: usize> Tether<N> {
    const PIVOT: usize = N - 1;

    /// A tether hanging at rest.
    #[must_use]
    pub fn new(spec: TetherSpec) -> Self {
        const { assert!(N >= 1, "a strap needs a segment") };
        let length = f64::from(spec.length);
        let half = f64::from(spec.width) / 2.0;
        let bottom = length + f64::from(spec.height);
        Self {
            spec,
            strap: core::array::from_fn(|i| Particle::resting([0.0, length * (i + 1) as f64 / N as f64])),
            corners: [Particle::resting([-half, bottom]), Particle::resting([half, bottom])],
            twist: Turn::default(),
            tilt: Turn::default(),
            turned: false,
            hold: None,
            pending_s: 0.0,
            still_s: 0.0,
        }
    }

    /// The geometry and material.
    #[must_use]
    pub const fn spec(&self) -> &TetherSpec {
        &self.spec
    }

    /// Hangs still, showing the side it was last turned to.
    pub fn settle(&mut self) {
        let turned = self.turned;
        *self = Self::new(self.spec);
        self.turned = turned;
        self.twist.at = self.twist_target();
    }

    /// Changes the geometry and hangs still.
    pub fn resize(&mut self, spec: TetherSpec) {
        self.spec = spec;
        self.settle();
    }

    /// Takes hold of the body at the anchor-relative point (`x`, `y`).
    pub fn grab(&mut self, x: f32, y: f32) {
        let pointer = [f64::from(x), f64::from(y)];
        let (sin, cos) = self.swing().sin_cos();
        let d = sub(pointer, self.strap[Self::PIVOT].at);
        let side = (d[0] * cos + d[1] * sin) / f64::from(self.spec.width).max(1.0);
        let down = (d[1] * cos - d[0] * sin) / f64::from(self.spec.height).max(1.0);
        self.hold = Some(Hold { pointer, side, weights: [1.0 - down, down / 2.0 - side, down / 2.0 + side] });
        self.wake();
    }

    /// Moves the hand to the anchor-relative point (`x`, `y`). Does nothing unless held.
    pub fn drag(&mut self, x: f32, y: f32) {
        if let Some(hold) = &mut self.hold {
            hold.pointer = [f64::from(x), f64::from(y)];
            self.wake();
        }
    }

    /// Lets go: the body keeps its velocity, and a sideways throw makes it spin.
    pub fn release(&mut self) {
        if self.hold.take().is_some() {
            self.twist.velocity += (self.velocity()[0] / 160.0).clamp(-9.0, 9.0);
            self.wake();
        }
    }

    /// Whether the body is held.
    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.hold.is_some()
    }

    /// Pushes the lower end of the body by a velocity in px/s.
    pub fn push(&mut self, x: f32, y: f32) {
        for corner in &mut self.corners {
            corner.before = sub(corner.before, [f64::from(x) * STEP_S, f64::from(y) * STEP_S]);
        }
        self.wake();
    }

    /// Turns the body around its strap to show its back (`true`) or its front.
    pub fn turn(&mut self, turned: bool) {
        self.turned = turned;
        self.wake();
    }

    /// Whether the body shows, or is turning to, its back.
    #[must_use]
    pub const fn is_turned(&self) -> bool {
        self.turned
    }

    /// Current distance between anchor and pivot as a multiple of the strap length, at least `1`.
    #[must_use]
    pub fn stretch(&self) -> f32 {
        ((self.reach() / f64::from(self.spec.length).max(1.0)) as f32).max(1.0)
    }

    /// Where the body is.
    #[must_use]
    pub fn pose(&self) -> TetherPose {
        let pivot = self.strap[Self::PIVOT].at;
        TetherPose {
            x: pivot[0] as f32,
            y: pivot[1] as f32,
            rotate_deg: self.swing().to_degrees() as f32,
            rotate_x_deg: self.tilt.at.to_degrees() as f32,
            rotate_y_deg: self.twist.at.to_degrees() as f32,
        }
    }

    /// The strap from the anchor to the pivot (`N + 1` points).
    pub fn strap(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        core::iter::once((0.0, 0.0)).chain(self.strap.iter().map(|p| (p.at[0] as f32, p.at[1] as f32)))
    }

    /// Advances by `dt_s` seconds and returns whether it still moves (`false`: at rest until the
    /// next [`grab`](Self::grab), [`push`](Self::push) or [`turn`](Self::turn)).
    pub fn step(&mut self, dt_s: f32) -> bool {
        let dt = f64::from(finite_or(dt_s, 0.0)).clamp(0.0, MAX_FRAME_S);
        self.pending_s = (self.pending_s + dt).min(MAX_FRAME_S);
        while self.pending_s >= STEP_S {
            self.integrate();
            self.pending_s -= STEP_S;
        }
        let pivot = &self.strap[Self::PIVOT];
        // Two joints swing against each other: one of them can stand still for a while.
        let moving = self.hold.is_some()
            || len(self.velocity()) > 1.2
            || len(sub(pivot.at, pivot.before)) / STEP_S > 1.2
            || pivot.at[0].abs() > 0.25
            || self.swing().abs() > 0.004
            || self.twist.velocity.abs() > 0.01
            || (self.twist.at - self.twist_target()).abs() > 0.004
            || self.tilt.velocity.abs() > 0.01;
        self.still_s = if moving { 0.0 } else { self.still_s + dt };
        self.still_s < SLEEP_AFTER_S
    }

    fn wake(&mut self) {
        self.still_s = 0.0;
    }

    fn twist_target(&self) -> f64 {
        if self.turned { core::f64::consts::PI } else { 0.0 }
    }

    fn reach(&self) -> f64 {
        len(self.strap[Self::PIVOT].at)
    }

    /// Clockwise angle of the body from hanging straight down.
    fn swing(&self) -> f64 {
        let [l, r] = self.corners;
        let pivot = self.strap[Self::PIVOT].at;
        let down = sub([(l.at[0] + r.at[0]) / 2.0, (l.at[1] + r.at[1]) / 2.0], pivot);
        (-down[0]).atan2(down[1])
    }

    /// Velocity of the lower end of the body in px/s.
    fn velocity(&self) -> Vec2 {
        let [l, r] = self.corners.map(|c| sub(c.at, c.before));
        [(l[0] + r[0]) / 2.0 / STEP_S, (l[1] + r[1]) / 2.0 / STEP_S]
    }

    fn held_point(&self, hold: &Hold) -> Vec2 {
        let [p, l, r] = [self.strap[Self::PIVOT].at, self.corners[0].at, self.corners[1].at];
        let [a, b, c] = hold.weights;
        [a * p[0] + b * l[0] + c * r[0], a * p[1] + b * l[1] + c * r[1]]
    }

    /// Where the hand takes the held point: to the pointer within reach, and beyond it only as far
    /// as the strap gives.
    fn hand(&self, hold: &Hold) -> Vec2 {
        let held = self.held_point(hold);
        let reach = f64::from(self.spec.length) + len(sub(held, self.strap[Self::PIVOT].at));
        let dist = len(hold.pointer);
        if dist <= reach {
            return hold.pointer;
        }
        let k = (reach + f64::from(self.spec.resistance.forward((dist - reach) as f32))) / dist;
        [hold.pointer[0] * k, hold.pointer[1] * k]
    }

    fn integrate(&mut self) {
        let gravity = f64::from(self.spec.gravity);
        let hand = self.hold.as_ref().map(|h| self.hand(h));
        let heavy = (-(if hand.is_some() { 7.0 } else { 1.25 }) * STEP_S).exp();
        let light = (-5.0 * STEP_S).exp();
        let (nodes, pivot) = self.strap.split_at_mut(Self::PIVOT);
        nodes.iter_mut().for_each(|p| p.integrate(light, gravity));
        pivot.iter_mut().chain(&mut self.corners).for_each(|p| p.integrate(heavy, gravity));
        self.tension(gravity);

        for _ in 0..ITERATIONS {
            if let (Some(hold), Some(hand)) = (self.hold, hand) {
                self.pull(&hold, hand);
            }
            self.keep_rigid();
            self.keep_strap();
        }
        self.keep_rigid();
        self.turn_body();
    }

    /// Elastic pull of a stretched strap on the pivot. It grows faster than the stretch.
    fn tension(&mut self, gravity: f64) {
        let stiffness = f64::from(self.spec.stiffness).max(1.0);
        // Unloaded length, so the hanging body rests at exactly `length`.
        let unloaded = f64::from(self.spec.length) - gravity / stiffness;
        let held = self.hold.is_some();
        let pivot = &mut self.strap[Self::PIVOT];
        let dist = len(pivot.at).max(1e-6);
        let stretch = dist - unloaded;
        if stretch <= 0.0 {
            return;
        }
        let v = sub(pivot.at, pivot.before);
        let outward = (v[0] * pivot.at[0] + v[1] * pivot.at[1]) / dist / STEP_S;
        let elastic = stiffness * stretch * (1.0 + stretch / f64::from(self.spec.stiffening).max(1.0));
        // A hand already feels the strap through `hand`; here it only has to keep the body aligned.
        let pull = if held { elastic.min(6e4) } else { elastic + 9.0 * outward };
        if pull > 0.0 {
            let k = (pull * BODY_MASS * STEP_S * STEP_S).min(stretch) / dist;
            pivot.shift(pivot.at, -k);
        }
    }

    fn pull(&mut self, hold: &Hold, hand: Vec2) {
        let error = sub(hand, self.held_point(hold));
        let [a, b, c] = hold.weights;
        let k = 0.09 / (a * a * PIVOT_W + (b * b + c * c) * CORNER_W);
        self.strap[Self::PIVOT].shift(error, k * a * PIVOT_W);
        self.corners[0].shift(error, k * b * CORNER_W);
        self.corners[1].shift(error, k * c * CORNER_W);
    }

    fn keep_rigid(&mut self) {
        let (width, height) = (f64::from(self.spec.width), f64::from(self.spec.height));
        let side = (width / 2.0).hypot(height);
        let pivot = &mut self.strap[Self::PIVOT];
        let [l, r] = &mut self.corners;
        link((&mut *pivot, PIVOT_W), (&mut *l, CORNER_W), side, 1.0);
        link((pivot, PIVOT_W), (&mut *r, CORNER_W), side, 1.0);
        link((l, CORNER_W), (r, CORNER_W), width, 1.0);
    }

    /// Keeps the strap together, and resists sharp folds.
    fn keep_strap(&mut self) {
        let segment = self.reach().max(f64::from(self.spec.length)) / N as f64;
        let weight = |i: usize| if i == Self::PIVOT { PIVOT_W } else { STRAP_W };
        for i in (1..N).rev() {
            let (a, b) = self.strap.split_at_mut(i);
            if len(sub(b[0].at, a[i - 1].at)) > segment {
                link((&mut a[i - 1], STRAP_W), (&mut b[0], weight(i)), segment, 0.9);
            }
        }
        let mut anchor = Particle::default();
        if len(self.strap[0].at) > segment {
            link((&mut anchor, 0.0), (&mut self.strap[0], weight(0)), segment, 0.9);
        }
        let fold = segment * 1.75;
        if N > 1 && len(self.strap[1].at) < fold {
            link((&mut Particle::default(), 0.0), (&mut self.strap[1], weight(1)), fold, 0.35);
        }
        for i in 2..N {
            let (a, b) = self.strap.split_at_mut(i);
            if len(sub(b[0].at, a[i - 2].at)) < fold {
                link((&mut a[i - 2], STRAP_W), (&mut b[0], weight(i)), fold, 0.35);
            }
        }
    }

    /// The two rotations out of the plane follow the motion in it.
    fn turn_body(&mut self) {
        let [vx, vy] = self.velocity().map(|v| v.clamp(-1_800.0, 1_800.0));
        let side = self.hold.map_or(0.0, |h| h.side);
        self.twist.step(self.twist_target(), 58.0, 4.6, vx * 0.035 + side * 26.0);
        self.tilt.step(0.0, 90.0, 9.0, -vy * 0.022);
    }
}
