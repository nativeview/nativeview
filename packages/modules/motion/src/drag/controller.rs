//! [`DragController`]: drives two [`MotionValue`]s from a drag's translation and settles them on
//! release with springs, momentum, and snap points.

use std::cell::RefCell;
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
pub type DragCallback = Callback<DragState>;

/// A callback that reads the state `S` of a gesture.
type Callback<S> = Rc<dyn Fn(&S)>;

/// The callbacks one step of a gesture owes (`on_start` then `on_move`, or `on_end`), taken out of the
/// controller so a caller holding it in a `RefCell` runs them unborrowed: a callback may then
/// dispose the dragged node (its finalizer cancels the drag) without re-entering a borrow.
#[must_use]
pub(crate) struct DeferredCalls<S> {
    pub(super) calls: [Option<Callback<S>>; 2],
    pub(super) state: S,
}

/// The [`DeferredCalls`] of a drag.
pub(crate) type DragCalls = DeferredCalls<DragState>;

impl<S: Default> DeferredCalls<S> {
    pub(super) fn none() -> Self {
        Self { calls: [None, None], state: S::default() }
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

/// Who steers a drag. Several recognizers can be bound to one controller (a `.drag_handle` inside
/// a target that listens too, or a second finger on the target), so each input says who it is, and
/// only the one whose contact holds the values moves or ends the drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragSource {
    /// The app, through the public methods of [`DragController`] and [`super::DragControls`].
    App,
    /// The pan recognizer that a modifier attached.
    #[cfg(all(feature = "view", feature = "gestures"))]
    Recognizer(nativeview_gestures::GestureHandle),
}

/// What holds the values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// Nothing: they rest or settle.
    Free,
    /// A contact went down, but the drag it interrupts still has to report its end.
    Incoming(DragSource),
    /// A contact that has not moved yet.
    Caught(DragSource),
    /// A contact that moves them.
    Dragged(DragSource),
    /// Nothing: the app cancelled the drag. Its contact is still down, and ignored until it ends.
    Dropped(DragSource),
}

impl Hold {
    fn source(self) -> Option<DragSource> {
        match self {
            Self::Free => None,
            Self::Incoming(s) | Self::Caught(s) | Self::Dragged(s) | Self::Dropped(s) => Some(s),
        }
    }
}

/// What a contact found on one axis when it went down.
#[derive(Debug, Clone, Copy, Default)]
struct Caught {
    /// Where the value was.
    at: f32,
    /// Where it was heading (`None`: nowhere, it was at rest).
    target: Option<f32>,
}

/// Where a released axis comes to rest.
struct Rest {
    target: f32,
    /// How it gets there (`None`: it is there).
    animation: Option<MotionAnimation>,
    /// Its own momentum takes it there, not a detent or a bound pulling it back.
    fling: bool,
}

/// Moves two [`MotionValue`]s with a drag and settles them on release (see [`DragConfig`]).
///
/// Feed it [`Self::begin`] when a contact goes down (a running settle stops where it is, so the
/// contact catches it), [`Self::update`] with the translation since then, and [`Self::release`]
/// with the release velocity, or let `handle_pan` (feature `gestures`) dispatch a `PanEvent`. Values are
/// written with [`MotionValue::set`] while dragging (no re-render, no allocation) and animated
/// with [`MotionValue::animate`] on release.
///
/// A contact that ends without having moved changes nothing and calls nothing: what it caught goes
/// on to where it was heading. Only a fling stops where it was caught, like a scroll view's.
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
    hold: Hold,
    caught: [Caught; 2],
    /// Animation serial of the last fling each axis was released with.
    fling: [u32; 2],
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
            .field("hold", &self.hold)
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
            hold: Hold::Free,
            caught: [Caught::default(); 2],
            fling: [0; 2],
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
        matches!(self.hold, Hold::Incoming(_) | Hold::Caught(_) | Hold::Dragged(_))
    }

    /// A contact went down: stops any running settle at its current value (catching it) and
    /// records where the drag starts. Starting from an overscrolled value continues from its
    /// unresisted position, so the value does not jump.
    ///
    /// A drag that is still under way ends first, without settling: its `on_end` reports
    /// [`DragState::cancelled`], and the new contact starts from where that callback leaves the
    /// values.
    pub fn begin(&mut self) {
        self.interrupt(DragSource::App).run(|| false);
        self.catch(DragSource::App);
    }

    /// First half of [`Self::begin`]: ends a drag that is under way where it is. The caller runs
    /// the `on_end` this returns before the second half, [`Self::catch`].
    pub(crate) fn interrupt(&mut self, source: DragSource) -> DragCalls {
        let calls = if let Hold::Dragged(_) = self.hold {
            let mut state = self.state([0.0; 2], true);
            let at = [state.x, state.y];
            let mut target = at;
            for i in self.axes() {
                target[i] = self.rest(i, 0.0).target;
                self.caught[i] = Caught { at: at[i], target: Some(target[i]) };
            }
            [state.target_x, state.target_y] = target;
            DragCalls { calls: [self.on_end.clone(), None], state }
        } else {
            DragCalls::none()
        };
        self.hold = Hold::Incoming(source);
        calls
    }

    /// Second half of [`Self::begin`]. Does nothing when `on_end` ended the new contact as well
    /// (it cancelled the drag, or unmounted the node).
    pub(crate) fn catch(&mut self, source: DragSource) {
        if self.hold != Hold::Incoming(source) {
            return;
        }
        for i in self.axes() {
            let running = self.values[i].interrupt();
            let at = self.values[i].get();
            let target = match running {
                Some((serial, _)) if serial == self.fling[i] => {
                    let (lo, hi) = self.range(i);
                    Some(at.clamp(lo, hi))
                }
                Some((_, target)) => target,
                // Still where the contact before this one held it.
                None => self.caught[i].target.filter(|_| self.caught[i].at == at),
            };
            self.caught[i] = Caught { at, target };
            self.origin[i] = self.axis_range(i).raw(at);
            self.raw[i] = self.origin[i];
        }
        self.hold = Hold::Caught(source);
    }

    /// The drag moved to `(translation_x, translation_y)` since [`Self::begin`] (which runs
    /// first when it has not). Past the bounds the values resist (rubber band) or stop.
    pub fn update(&mut self, translation_x: f32, translation_y: f32) {
        self.update_deferred(translation_x, translation_y).run(|| true);
    }

    /// [`Self::update`] returning its callbacks instead of running them.
    pub(crate) fn update_deferred(&mut self, translation_x: f32, translation_y: f32) -> DragCalls {
        let source = self.hold.source().filter(|_| self.is_dragging()).unwrap_or(DragSource::App);
        self.drag_to(source, [translation_x, translation_y])
    }

    fn drag_to(&mut self, source: DragSource, translation: [f32; 2]) -> DragCalls {
        if !matches!(self.hold, Hold::Caught(_) | Hold::Dragged(_)) {
            self.hold = Hold::Incoming(source);
            self.catch(source);
        }
        for i in self.axes() {
            if translation[i].is_finite() {
                self.raw[i] = self.origin[i] + translation[i];
                self.values[i].set(self.axis_range(i).shown(self.raw[i]));
            }
        }
        let start = if let Hold::Dragged(_) = self.hold { None } else { self.on_start.clone() };
        self.hold = Hold::Dragged(source);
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

    /// The drag was cancelled (another gesture won, the OS took the contact): settles without
    /// momentum, like a release at rest. What `handle_pan` still hears from the contact is ignored.
    #[inline]
    pub fn cancel(&mut self) {
        self.cancel_deferred().run(|| false);
    }

    /// [`Self::cancel`] returning its callback instead of running it.
    pub(crate) fn cancel_deferred(&mut self) -> DragCalls {
        let source = self.hold.source();
        let calls = self.finish([0.0; 2], true);
        self.hold = source.map_or(Hold::Free, Hold::Dropped);
        calls
    }

    /// The contact is over: a drag settles with `velocity` and owes `on_end`.
    fn finish(&mut self, velocity: [f32; 2], cancelled: bool) -> DragCalls {
        match std::mem::replace(&mut self.hold, Hold::Free) {
            Hold::Dragged(_) => {}
            Hold::Incoming(_) | Hold::Caught(_) => {
                self.resume();
                return DragCalls::none();
            }
            Hold::Free | Hold::Dropped(_) => return DragCalls::none(),
        }
        self.caught = [Caught::default(); 2];
        let v = velocity.map(|v| if v.is_finite() { v } else { 0.0 });
        let mut state = self.state(v, cancelled);
        let mut target = [state.x, state.y];
        for i in self.axes() {
            let rest = self.rest(i, v[i]);
            target[i] = rest.target;
            if let Some(animation) = rest.animation {
                self.values[i].animate(animation);
                if rest.fling {
                    self.fling[i] = self.values[i].animation_serial();
                }
            }
        }
        [state.target_x, state.target_y] = target;
        DragCalls { calls: [self.on_end.clone(), None], state }
    }

    /// Lets every axis go on to where it was heading when a contact that never moved caught it,
    /// unless the app has moved it since.
    fn resume(&mut self) {
        let caught = std::mem::take(&mut self.caught);
        for i in self.axes() {
            let (value, Caught { at, target }) = (self.values[i], caught[i]);
            if let Some(target) = target.filter(|&t| t != at)
                && value.get() == at
                && !value.is_animating()
            {
                value.animate(self.spring(target, 0.0));
            }
        }
    }

    /// Runs `step` on a shared controller, then the callbacks it returns. They run while nothing
    /// borrows the controller: one may unmount the node, whose finalizer borrows it again.
    pub(crate) fn drive(this: &RefCell<Self>, step: impl FnOnce(&mut Self) -> DragCalls) {
        let calls = step(&mut this.borrow_mut());
        calls.run(|| this.borrow().is_dragging());
    }

    /// [`Self::begin`] on a shared controller.
    pub(crate) fn drive_begin(this: &RefCell<Self>) {
        Self::drive(this, |c| c.interrupt(DragSource::App));
        this.borrow_mut().catch(DragSource::App);
    }

    /// Dispatches a pan event: `Began` → [`Self::begin`], `Active` / `Update` →
    /// [`Self::update`], `End` → [`Self::release`] with its velocity, `Cancelled` →
    /// [`Self::cancel`]. `Failed` ends a contact that never moved, so a drag under way ignores it.
    ///
    /// After [`Self::cancel`], the rest of the contact is ignored until it ends or another begins.
    #[cfg(feature = "gestures")]
    #[cfg_attr(docsrs, doc(cfg(feature = "gestures")))]
    pub fn handle_pan(&mut self, ev: &nativeview_gestures::PanEvent) {
        self.pan_interrupts(DragSource::App, ev).run(|| false);
        self.pan(DragSource::App, ev).run(|| true);
    }

    /// [`Self::handle_pan`] for an event of `source`, on a shared controller.
    #[cfg(feature = "gestures")]
    pub(crate) fn drive_pan(this: &RefCell<Self>, source: DragSource, ev: &nativeview_gestures::PanEvent) {
        Self::drive(this, |c| c.pan_interrupts(source, ev));
        Self::drive(this, |c| c.pan(source, ev));
    }

    /// First half of a pan event ([`Self::interrupt`]): a `Began` takes the values, unless
    /// another source's contact has them.
    #[cfg(feature = "gestures")]
    fn pan_interrupts(&mut self, source: DragSource, ev: &nativeview_gestures::PanEvent) -> DragCalls {
        let held_by_another = self.is_dragging() && self.hold.source() != Some(source);
        if ev.common.phase == nativeview_abi::NvGesturePhase::Began && !held_by_another {
            self.interrupt(source)
        } else {
            DragCalls::none()
        }
    }

    /// Second half of a pan event.
    #[cfg(feature = "gestures")]
    fn pan(&mut self, source: DragSource, ev: &nativeview_gestures::PanEvent) -> DragCalls {
        use nativeview_abi::NvGesturePhase as P;
        let translation = [ev.translation_x, ev.translation_y];
        let own = self.hold.source() == Some(source);
        match (ev.common.phase, self.hold) {
            (P::Began, _) => {
                self.catch(source);
                DragCalls::none()
            }
            // While a contact only rests, whoever recognizes a movement first takes over. A host
            // may leave out `Began`.
            (P::Active, Hold::Free | Hold::Caught(_)) => self.drag_to(source, translation),
            (P::Active | P::Update, Hold::Caught(_) | Hold::Dragged(_)) if own => self.drag_to(source, translation),
            (P::End, _) if own => self.finish([ev.velocity_x, ev.velocity_y], false),
            (P::Failed, Hold::Dragged(_)) => DragCalls::none(),
            (P::Failed | P::Cancelled, _) => self.abandon(source),
            _ => DragCalls::none(),
        }
    }

    /// The contact of `source` is gone without a release (its node may be, too).
    #[cfg(feature = "gestures")]
    pub(crate) fn abandon(&mut self, source: DragSource) -> DragCalls {
        if self.hold.source() == Some(source) { self.finish([0.0; 2], true) } else { DragCalls::none() }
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

    fn spring(&self, target: f32, velocity: f32) -> MotionAnimation {
        let c = &self.config;
        with_spring(target, c.spring_spec())
            .with_velocity(velocity)
            .reduced_motion_instant(c.is_reduced_motion_instant())
    }

    /// Where axis `i` rests when the finger lets go of it at velocity `v`.
    fn rest(&self, i: usize, v: f32) -> Rest {
        let c = &self.config;
        let pos = self.values[i].get();
        let (lo, hi) = self.range(i);
        let spring = |target: f32, v: f32, fling| Rest { target, animation: Some(self.spring(target, v)), fling };
        let snaps = c.snap_points()[i];
        let project = |v: f32| pos + c.momentum_spec().map_or(0.0, |d| d.projected_distance(v));
        if pos < lo || pos > hi {
            // Back from overscroll, with the velocity the resisted value moved at, to the
            // detent that velocity carries it to (the nearest bound without detents).
            let v = v * self.band_slope(i);
            let target = if snaps.is_empty() { pos } else { nearest(snaps, project(v)) };
            spring(target.clamp(lo, hi), v, false)
        } else if !snaps.is_empty() {
            spring(nearest(snaps, project(v)).clamp(lo, hi), v, false)
        } else if let Some(decay) = c.momentum_spec().filter(|d| d.projected_distance(v) != 0.0) {
            let end = pos + decay.projected_distance(v);
            let target = end.clamp(lo, hi);
            if target != end && c.elastic_spec().is_some() {
                // Flung past a bound: spring into it, overshooting with the remaining momentum.
                spring(target, v, true)
            } else {
                let coast = with_decay(decay, v).clamp(lo, hi).reduced_motion_instant(c.is_reduced_motion_instant());
                Rest { target, animation: Some(coast), fling: true }
            }
        } else {
            Rest { target: pos, animation: None, fling: false }
        }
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
