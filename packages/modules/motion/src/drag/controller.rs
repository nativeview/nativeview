//! [`DragController`]: drives two [`MotionValue`]s from a drag's translation and settles them on
//! release with springs, momentum, and snap points.

use std::rc::Rc;

use super::config::{DragConfig, DragRange};
use crate::value::{with_decay, with_spring, MotionAnimation, MotionValue};

/// Where a dragged pair of values is, how fast it moves, and where it will rest.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DragState {
    /// True for a cancelled drag, including lost contacts and unmounts.
    /// A release at rest has zero velocity but is still a deliberate release.
    pub cancelled: bool,
    /// Current x, sampled before any instant release snap.
    pub x: f32,
    /// Current y, sampled before any instant release snap.
    pub y: f32,
    /// Release velocity x (units/s; `0` while dragging).
    pub velocity_x: f32,
    /// Release velocity y (units/s; `0` while dragging).
    pub velocity_y: f32,
    /// Where x rests once the release animation settles (`x` while dragging).
    pub target_x: f32,
    /// Where y rests once the release animation settles (`y` while dragging).
    pub target_y: f32,
}

/// A drag callback.
pub type DragCallback = Rc<dyn Fn(&DragState)>;

/// The callbacks one drag step owes (`on_start` then `on_move`, or `on_end`), taken out of the
/// controller so a caller holding it in a `RefCell` runs them unborrowed: a callback may then
/// dispose the dragged node (its finalizer cancels the drag) without re-entering a borrow.
#[must_use]
pub(crate) struct DragCalls {
    calls: [Option<DragCallback>; 2],
    state: DragState,
}

impl DragCalls {
    fn none() -> Self {
        Self { calls: [None, None], state: DragState::default() }
    }

    /// Runs the calls in order; a later one runs only while `still_dragging()` (an earlier one
    /// may have ended the drag).
    pub(crate) fn run(self, still_dragging: impl Fn() -> bool) {
        let [first, second] = self.calls;
        let ran = first.inspect(|f| f(&self.state)).is_some();
        if let Some(f) = second
            && (!ran || still_dragging())
        {
            f(&self.state);
        }
    }
}

/// Moves two [`MotionValue`]s with a drag and settles them on release (see [`DragConfig`]).
///
/// Feed it [`Self::begin`] when a contact goes down (a running settle stops where it is, so the
/// contact catches it), [`Self::update`] with the translation since then, and [`Self::release`]
/// with the release velocity, or let `handle_pan` (feature `gestures`) dispatch a `PanEvent`. Values are
/// written with [`MotionValue::set`] while dragging (no re-render, no allocation) and animated
/// with [`MotionValue::animate`] on release.
///
/// ```rust
/// use nativeview_motion::{DragAxis, DragConfig, DragController, MotionValues};
///
/// let values = MotionValues::new();
/// let (x, y) = (values.create(0.0), values.create(0.0));
/// let mut drag = DragController::new(DragConfig::new().axis(DragAxis::X).bounds_x(0.0, 300.0), x, y);
/// drag.begin();
/// drag.update(120.0, 40.0);
/// assert_eq!((x.get(), y.get()), (120.0, 0.0)); // y is not dragged
/// drag.update(-100.0, 0.0);
/// assert!(x.get() < 0.0 && x.get() > -100.0); // rubber-banded past the bound
/// drag.release(0.0, 0.0);
/// while values.tick(1.0 / 120.0) {}
/// assert_eq!(x.get(), 0.0); // sprang back into its bounds
/// ```
pub struct DragController {
    config: DragConfig,
    values: [MotionValue<f32>; 2],
    /// Unresisted ("finger") position where the drag began.
    origin: [f32; 2],
    /// Unresisted position of the last update.
    raw: [f32; 2],
    active: bool,
    started: bool,
    /// Set when an active drag was cancelled programmatically (`cancel()` / `cancel_deferred()`)
    /// so trailing `PanEvent::{Active, Update}` samples from that same contact are ignored until
    /// `Began`, `End`, `Failed`, or `Cancelled` terminates it.
    cancelled_contact: bool,
    on_start: Option<DragCallback>,
    on_move: Option<DragCallback>,
    on_end: Option<DragCallback>,
}

impl std::fmt::Debug for DragController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragController")
            .field("config", &self.config)
            .field("values", &self.values)
            .field("origin", &self.origin)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

impl DragController {
    /// Drags `x` and `y` per `config` (an axis the config does not move is never written).
    pub fn new(config: DragConfig, x: MotionValue<f32>, y: MotionValue<f32>) -> Self {
        Self {
            config,
            values: [x, y],
            origin: [0.0; 2],
            raw: [0.0; 2],
            active: false,
            started: false,
            cancelled_contact: false,
            on_start: None,
            on_move: None,
            on_end: None,
        }
    }

    /// Runs `f` when the drag first moves.
    #[must_use]
    pub fn on_start(mut self, f: impl Fn(&DragState) + 'static) -> Self {
        self.on_start = Some(Rc::new(f));
        self
    }

    /// Runs `f` on every move.
    #[must_use]
    pub fn on_move(mut self, f: impl Fn(&DragState) + 'static) -> Self {
        self.on_move = Some(Rc::new(f));
        self
    }

    /// Runs `f` on release (or cancellation) of a drag that moved, with the release velocity and
    /// the resting targets.
    #[must_use]
    pub fn on_end(mut self, f: impl Fn(&DragState) + 'static) -> Self {
        self.on_end = Some(Rc::new(f));
        self
    }

    /// The configuration.
    #[inline]
    pub fn config(&self) -> &DragConfig {
        &self.config
    }

    /// The dragged x value.
    #[inline]
    pub fn x(&self) -> MotionValue<f32> {
        self.values[0]
    }

    /// The dragged y value.
    #[inline]
    pub fn y(&self) -> MotionValue<f32> {
        self.values[1]
    }

    /// Whether a contact is down.
    #[inline]
    pub fn is_dragging(&self) -> bool {
        self.active
    }

    /// A contact went down: if a prior drag is still active, cancels it (`on_end(cancelled: true)`)
    /// first, then stops any running settle at its current value (catching it) and records where
    /// the drag starts. Starting from an overscrolled value continues from its unresisted position,
    /// so the value does not jump.
    pub fn begin(&mut self) {
        self.begin_deferred().run(|| false);
    }

    /// [`Self::begin`] returning any `on_end(cancelled: true)` owed by an interrupted active drag.
    pub(crate) fn begin_deferred(&mut self) -> DragCalls {
        let calls = if self.active { self.cancel_deferred() } else { DragCalls::none() };
        for i in self.axes() {
            let mv = self.values[i];
            mv.cancel();
            self.origin[i] = self.axis_range(i).raw(mv.get());
            self.raw[i] = self.origin[i];
        }
        self.active = true;
        self.started = false;
        self.cancelled_contact = false;
        calls
    }

    /// The drag moved to `(translation_x, translation_y)` since [`Self::begin`] (which runs
    /// first when it has not). Past the bounds the values resist (rubber band) or stop.
    pub fn update(&mut self, translation_x: f32, translation_y: f32) {
        self.update_deferred(translation_x, translation_y).run(|| true);
    }

    /// [`Self::update`] returning its callbacks instead of running them.
    pub(crate) fn update_deferred(&mut self, translation_x: f32, translation_y: f32) -> DragCalls {
        if !self.active {
            self.begin();
        }
        let t = [translation_x, translation_y];
        for i in self.axes() {
            if t[i].is_finite() {
                self.raw[i] = self.origin[i] + t[i];
                self.values[i].set(self.axis_range(i).shown(self.raw[i]));
            }
        }
        let start = if std::mem::replace(&mut self.started, true) { None } else { self.on_start.clone() };
        DragCalls { calls: [start, self.on_move.clone()], state: self.state([0.0; 2], false) }
    }

    /// The contact lifted with `(velocity_x, velocity_y)` units/s: every dragged axis settles
    /// (see [`DragConfig`]). Ignored without a contact down.
    pub fn release(&mut self, velocity_x: f32, velocity_y: f32) {
        self.release_deferred(velocity_x, velocity_y).run(|| true);
    }

    /// [`Self::release`] returning its callback instead of running it.
    pub(crate) fn release_deferred(&mut self, velocity_x: f32, velocity_y: f32) -> DragCalls {
        self.finish([velocity_x, velocity_y], false)
    }

    pub(crate) fn cancel_deferred(&mut self) -> DragCalls {
        self.finish([0.0; 2], true)
    }

    fn finish(&mut self, velocity: [f32; 2], cancelled: bool) -> DragCalls {
        if !self.active {
            return DragCalls::none();
        }
        self.active = false;
        self.cancelled_contact = cancelled;
        let v = velocity.map(|v| if v.is_finite() { v } else { 0.0 });
        let mut state = self.state(v, cancelled);
        let mut target = [state.x, state.y];
        for i in self.axes() {
            target[i] = self.settle(i, v[i]);
        }
        [state.target_x, state.target_y] = target;
        let end = if std::mem::take(&mut self.started) { self.on_end.clone() } else { None };
        DragCalls { calls: [end, None], state }
    }

    /// The drag was cancelled (another gesture won, the OS took the contact): settles without
    /// momentum, like a release at rest.
    #[inline]
    pub fn cancel(&mut self) {
        self.cancel_deferred().run(|| false);
    }

    /// Dispatches a pan event: `Began` → [`Self::begin`] (cancelling any still-active drag first),
    /// `Active` → [`Self::update`] (auto-beginning only when idle and not cancelled), `Update` →
    /// [`Self::update`] while active, `End` → [`Self::release`] with its velocity, `Failed` /
    /// `Cancelled` → [`Self::cancel`].
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_pan(&mut self, ev: &nativeview_gestures::PanEvent) {
        self.pan_deferred(ev).run(|| true);
    }

    /// [`Self::handle_pan`] returning its callbacks instead of running them.
    #[cfg(feature = "gestures")]
    pub(crate) fn pan_deferred(&mut self, ev: &nativeview_gestures::PanEvent) -> DragCalls {
        use nativeview_abi::NvGesturePhase as P;
        match ev.common.phase {
            P::Began => self.begin_deferred(),
            P::Active => {
                if self.cancelled_contact {
                    DragCalls::none()
                } else {
                    self.update_deferred(ev.translation_x, ev.translation_y)
                }
            }
            P::Update => {
                if self.active && !self.cancelled_contact {
                    self.update_deferred(ev.translation_x, ev.translation_y)
                } else {
                    DragCalls::none()
                }
            }
            P::End => {
                self.cancelled_contact = false;
                self.release_deferred(ev.velocity_x, ev.velocity_y)
            }
            P::Failed | P::Cancelled => {
                let calls = self.cancel_deferred();
                self.cancelled_contact = false;
                calls
            }
            P::Undetermined => DragCalls::none(),
        }
    }

    fn axes(&self) -> impl Iterator<Item = usize> + use<> {
        let enabled = self.config.drag_axis().enabled();
        (0..2).filter(move |&i| enabled[i])
    }

    fn state(&self, v: [f32; 2], cancelled: bool) -> DragState {
        let at = [self.values[0].get(), self.values[1].get()];
        DragState {
            cancelled,
            x: at[0],
            y: at[1],
            velocity_x: v[0],
            velocity_y: v[1],
            target_x: at[0],
            target_y: at[1],
        }
    }

    fn range(&self, i: usize) -> (f32, f32) {
        self.config.drag_bounds().ranges()[i]
    }

    fn axis_range(&self, i: usize) -> DragRange {
        DragRange {
            bounds: self.range(i),
            band: self.config.elastic_spec(),
            viewport: self.config.elastic_viewport_dp(),
        }
    }

    /// Starts axis `i`'s release animation for finger velocity `v`; returns its resting value.
    fn settle(&self, i: usize, v: f32) -> f32 {
        let c = &self.config;
        let mv = self.values[i];
        let pos = mv.get();
        let (lo, hi) = self.range(i);
        let spring = |target: f32, v: f32| (target, Some(with_spring(target, c.spring_spec()).with_velocity(v)));
        let snaps = c.snap_points()[i];
        let project = |v: f32| pos + c.momentum_spec().map_or(0.0, |d| d.projected_distance(v));
        let (target, anim): (f32, Option<MotionAnimation>) = if pos < lo || pos > hi {
            // Back from overscroll, with the velocity the resisted value moved at, to the
            // detent that velocity carries it to (the nearest bound without detents).
            let v = v * self.band_slope(i);
            let target = if snaps.is_empty() { pos } else { nearest(snaps, project(v)) };
            spring(target.clamp(lo, hi), v)
        } else if !snaps.is_empty() {
            spring(nearest(snaps, project(v)).clamp(lo, hi), v)
        } else if let Some(decay) = c.momentum_spec().filter(|d| d.projected_distance(v) != 0.0) {
            let end = pos + decay.projected_distance(v);
            if (end < lo || end > hi) && c.elastic_spec().is_some() {
                // Flung past a bound: spring into it, overshooting with the remaining momentum.
                spring(end.clamp(lo, hi), v)
            } else {
                (end.clamp(lo, hi), Some(with_decay(decay, v).clamp(lo, hi)))
            }
        } else {
            (pos, None)
        };
        if let Some(anim) = anim {
            mv.animate(anim.reduced_motion_instant(c.is_reduced_motion_instant()));
        }
        target
    }

    /// d(shown) / d(unresisted) at axis `i`'s last unresisted position (`1` inside the bounds).
    fn band_slope(&self, i: usize) -> f32 {
        const H: f32 = 0.5;
        let raw = self.raw[i];
        let range = self.axis_range(i);
        let slope = (range.shown(raw + H) - range.shown(raw - H)) / (2.0 * H);
        if slope.is_finite() { slope } else { 0.0 }
    }
}

/// The entry of sorted, non-empty `points` nearest to `x`.
fn nearest(points: &[f32], x: f32) -> f32 {
    let i = points.partition_point(|&p| p < x);
    match (i.checked_sub(1).map(|j| points[j]), points.get(i)) {
        (Some(a), Some(&b)) => {
            if x - a <= b - x {
                a
            } else {
                b
            }
        }
        (Some(a), None) => a,
        (None, Some(&b)) => b,
        (None, None) => x,
    }
}
