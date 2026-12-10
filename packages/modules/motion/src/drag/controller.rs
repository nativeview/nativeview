//! [`DragController`]: drives two [`MotionValue`]s from a drag's translation and settles them on
//! release with springs, momentum, and snap points.

use std::rc::Rc;

use nativeview_physics::RubberBandSpec;

use super::config::DragConfig;
use crate::value::{with_decay, with_spring, MotionAnimation, MotionValue};

/// Where a dragged pair of values is, how fast it moves, and where it will rest.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DragState {
    /// Current x.
    pub x: f32,
    /// Current y.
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

    /// A contact went down: stops any running settle at its current value (catching it) and
    /// records where the drag starts. Starting from an overscrolled value continues from its
    /// unresisted position, so the value does not jump.
    pub fn begin(&mut self) {
        for i in self.axes() {
            let mv = self.values[i];
            mv.cancel();
            self.origin[i] = self.unresisted(i, mv.get());
            self.raw[i] = self.origin[i];
        }
        self.active = true;
        self.started = false;
    }

    /// The drag moved to `(translation_x, translation_y)` since [`Self::begin`] (which runs
    /// first when it has not). Past the bounds the values resist (rubber band) or stop.
    pub fn update(&mut self, translation_x: f32, translation_y: f32) {
        if !self.active {
            self.begin();
        }
        let t = [translation_x, translation_y];
        for i in self.axes() {
            if t[i].is_finite() {
                self.raw[i] = self.origin[i] + t[i];
                self.values[i].set(self.resisted(i, self.raw[i]));
            }
        }
        let state = self.state([0.0; 2], None);
        if !self.started {
            self.started = true;
            if let Some(f) = &self.on_start {
                f(&state);
            }
        }
        if let Some(f) = &self.on_move {
            f(&state);
        }
    }

    /// The contact lifted with `(velocity_x, velocity_y)` units/s: every dragged axis settles
    /// (see [`DragConfig`]). Ignored without a contact down.
    pub fn release(&mut self, velocity_x: f32, velocity_y: f32) {
        if !self.active {
            return;
        }
        self.active = false;
        let v = [velocity_x, velocity_y].map(|v| if v.is_finite() { v } else { 0.0 });
        let mut target = [self.values[0].get(), self.values[1].get()];
        for i in self.axes() {
            target[i] = self.settle(i, v[i]);
        }
        if std::mem::take(&mut self.started)
            && let Some(f) = &self.on_end
        {
            f(&self.state(v, Some(target)));
        }
    }

    /// The drag was cancelled (another gesture won, the OS took the contact): settles without
    /// momentum, like a release at rest.
    #[inline]
    pub fn cancel(&mut self) {
        self.release(0.0, 0.0);
    }

    /// Dispatches a pan event: `Began` → [`Self::begin`], `Active` / `Update` →
    /// [`Self::update`], `End` → [`Self::release`] with its velocity, `Failed` / `Cancelled` →
    /// [`Self::cancel`].
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_pan(&mut self, ev: &nativeview_gestures::PanEvent) {
        use nativeview_abi::NvGesturePhase as P;
        match ev.common.phase {
            P::Began => self.begin(),
            P::Active | P::Update => self.update(ev.translation_x, ev.translation_y),
            P::End => self.release(ev.velocity_x, ev.velocity_y),
            P::Failed | P::Cancelled => self.cancel(),
            P::Undetermined => {}
        }
    }

    fn axes(&self) -> impl Iterator<Item = usize> + use<> {
        let enabled = self.config.drag_axis().enabled();
        (0..2).filter(move |&i| enabled[i])
    }

    fn state(&self, v: [f32; 2], target: Option<[f32; 2]>) -> DragState {
        let at = [self.values[0].get(), self.values[1].get()];
        let target = target.unwrap_or(at);
        DragState {
            x: at[0],
            y: at[1],
            velocity_x: v[0],
            velocity_y: v[1],
            target_x: target[0],
            target_y: target[1],
        }
    }

    fn range(&self, i: usize) -> (f32, f32) {
        self.config.drag_bounds().ranges()[i]
    }

    fn band(&self) -> Option<RubberBandSpec> {
        self.config.elastic_spec()
    }

    /// The value shown for unresisted position `raw`.
    fn resisted(&self, i: usize, raw: f32) -> f32 {
        let (lo, hi) = self.range(i);
        let bound = raw.clamp(lo, hi);
        match self.band() {
            Some(rb) if raw != bound => bound + rb.forward(raw - bound, self.config.elastic_viewport_dp()),
            _ => bound,
        }
    }

    /// Exact inverse of [`Self::resisted`] for a shown `value`.
    fn unresisted(&self, i: usize, value: f32) -> f32 {
        let (lo, hi) = self.range(i);
        let bound = value.clamp(lo, hi);
        match self.band() {
            Some(rb) if value != bound => bound + rb.inverse(value - bound, self.config.elastic_viewport_dp()),
            _ => value,
        }
    }

    /// Starts axis `i`'s release animation for finger velocity `v`; returns its resting value.
    fn settle(&self, i: usize, v: f32) -> f32 {
        let c = &self.config;
        let mv = self.values[i];
        let pos = mv.get();
        let (lo, hi) = self.range(i);
        let spring = |target: f32, v: f32| (target, Some(with_spring(target, c.spring_spec()).with_velocity(v)));
        let (target, anim): (f32, Option<MotionAnimation>) = if pos < lo || pos > hi {
            // Back from overscroll, with the velocity the resisted value moved at.
            spring(pos.clamp(lo, hi), v * self.band_slope(i))
        } else if !c.snap_points()[i].is_empty() {
            let projected = pos + c.momentum_spec().map_or(0.0, |d| d.projected_distance(v));
            spring(nearest(c.snap_points()[i], projected).clamp(lo, hi), v)
        } else if let Some(decay) = c.momentum_spec().filter(|d| v.abs() > d.stop_velocity_eps) {
            let end = pos + decay.projected_distance(v);
            if (end < lo || end > hi) && self.band().is_some() {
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
        let slope = (self.resisted(i, raw + H) - self.resisted(i, raw - H)) / (2.0 * H);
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
