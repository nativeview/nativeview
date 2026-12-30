//! Interactive shared-element back swipe: an [`EdgeSwipeRecognizer`] gesture scrubs a
//! `layout_id` flight and releases it with the finger's velocity.

use std::rc::Rc;

use nativeview_abi::num::finite_or_zero;
use nativeview_abi::{Key64, NvGesturePhase};
use nativeview_gestures::{CustomConfig, CustomEvent, EdgeSwipeRecognizer, ScreenEdge};

use crate::projection::{ProjectionCommand, ProjectionHandle};

/// Default inward travel (dp) that scrubs a flight to its end.
pub const DEFAULT_SCRUB_TRAVEL_DP: f32 = 300.0;
/// Default progress past which a release commits.
pub const DEFAULT_COMMIT_PROGRESS: f32 = 0.45;
/// Default inward release velocity (dp/s) that commits regardless of progress.
pub const DEFAULT_COMMIT_VELOCITY: f32 = 600.0;

/// Which edges start the swipe, how far it travels, and when a release commits.
///
/// ```rust
/// use nativeview_gestures::ScreenEdge;
/// use nativeview_motion::{EdgeSwipeScrubConfig, Key64};
///
/// let back = EdgeSwipeScrubConfig::new(Key64::of("photo-42"), ScreenEdge::LEFT).travel_dp(320.0);
/// assert_eq!(back.recognizer_config().params[0], ScreenEdge::LEFT.bits() as u32);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeSwipeScrubConfig {
    /// The (group-resolved) shared element the swipe scrubs (`LayoutGroup::resolve`).
    pub layout_id: Key64,
    /// Edges a swipe may start from.
    pub edges: ScreenEdge,
    /// Start zone along each edge (dp; `0` = 20 dp).
    pub margin_dp: f32,
    /// Inward travel that activates the swipe (dp; `0` = the OS touch slop).
    pub activation_dp: f32,
    /// Inward travel that scrubs to progress `1` (dp).
    pub travel_dp: f32,
    /// Progress at or past which a release commits.
    pub commit_progress: f32,
    /// Inward release velocity (dp/s) at or past which a release commits.
    pub commit_velocity: f32,
}

impl EdgeSwipeScrubConfig {
    /// Swipes from `edges` scrub `layout_id`, with the default margin, activation, 300 dp of
    /// travel, and commit at 45 % progress or 600 dp/s.
    pub const fn new(layout_id: Key64, edges: ScreenEdge) -> Self {
        Self {
            layout_id,
            edges,
            margin_dp: 0.0,
            activation_dp: 0.0,
            travel_dp: DEFAULT_SCRUB_TRAVEL_DP,
            commit_progress: DEFAULT_COMMIT_PROGRESS,
            commit_velocity: DEFAULT_COMMIT_VELOCITY,
        }
    }

    /// Start zone along each edge (dp).
    #[must_use]
    pub const fn margin_dp(mut self, dp: f32) -> Self {
        self.margin_dp = dp;
        self
    }

    /// Inward travel that activates the swipe (dp).
    #[must_use]
    pub const fn activation_dp(mut self, dp: f32) -> Self {
        self.activation_dp = dp;
        self
    }

    /// Inward travel that scrubs to progress `1` (dp; non-positive values keep 300).
    #[must_use]
    pub const fn travel_dp(mut self, dp: f32) -> Self {
        self.travel_dp = dp;
        self
    }

    /// Progress at or past which a release commits.
    #[must_use]
    pub const fn commit_progress(mut self, progress: f32) -> Self {
        self.commit_progress = progress;
        self
    }

    /// Inward release velocity (dp/s) at or past which a release commits.
    #[must_use]
    pub const fn commit_velocity(mut self, dp_per_s: f32) -> Self {
        self.commit_velocity = dp_per_s;
        self
    }

    /// The edge-swipe recognizer leaf (`GestureSpec::custom` / `Gesture::custom`).
    #[inline]
    pub fn recognizer_config(&self) -> CustomConfig {
        EdgeSwipeRecognizer::config(self.edges, self.margin_dp, self.activation_dp)
    }

    fn travel(&self) -> f32 {
        if self.travel_dp.is_finite() && self.travel_dp > 0.0 {
            self.travel_dp
        } else {
            DEFAULT_SCRUB_TRAVEL_DP
        }
    }

    /// Whether a release at `progress` moving inward at `velocity` dp/s commits: a fast inward
    /// fling always does; past `commit_progress` it does unless flung back outward as fast.
    /// Negative thresholds count as `0`; NaN ones as the defaults.
    pub fn commits(&self, progress: f32, velocity: f32) -> bool {
        let at = non_negative(self.commit_progress, DEFAULT_COMMIT_PROGRESS);
        let fling = non_negative(self.commit_velocity, DEFAULT_COMMIT_VELOCITY);
        velocity >= fling || (progress >= at && velocity > -fling)
    }
}

/// How far the current contact got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Contact {
    /// No contact, or none that could still swipe.
    None,
    /// It went down on the edge (`Began`).
    Down,
    /// It swipes, but [`EdgeSwipeScrubController::start_progress`] has not said from where.
    Sampling,
    /// It scrubs the flight.
    Active,
    /// The app cancelled its swipe; what else it does is ignored until it ends.
    Dropped,
}

/// `on_release(commit)` of an [`EdgeSwipeScrubController`].
type ReleaseCallback = Rc<dyn Fn(bool)>;

/// Callbacks and commands one edge-swipe event owes, in order: the release of a swipe that
/// ended (its command, then `on_release`), `on_activate`, then the scrub. Taken out of the
/// controller so a caller holding it in a `RefCell` runs them unborrowed: `on_activate` may
/// then dispose the swipe's node (its finalizer cancels the swipe) without re-entering a borrow.
#[must_use]
#[derive(Default)]
pub(crate) struct ScrubEffects {
    release: Option<ProjectionCommand>,
    on_release: Option<(ReleaseCallback, bool)>,
    activate: Option<Rc<dyn Fn()>>,
    scrub: Option<ProjectionCommand>,
}

impl ScrubEffects {
    /// Runs the effects; the scrub after an `on_activate` is sent only while `still_active()`
    /// (the callback may have ended the swipe).
    pub(crate) fn run(self, sink: &mut impl FnMut(ProjectionCommand), still_active: impl Fn() -> bool) {
        if let Some(cmd) = self.release {
            sink(cmd);
        }
        if let Some((f, commit)) = self.on_release {
            f(commit);
        }
        let activated = self.activate.inspect(|f| f()).is_some();
        if let Some(cmd) = self.scrub
            && (!activated || still_active())
        {
            sink(cmd);
        }
    }
}

/// Turns edge-swipe events into [`ProjectionCommand`]s for one shared element.
///
/// While the swipe is active every event scrubs the flight to `inward / travel_dp` progress plus
/// the finger's offset across the edge (a left-edge swipe that drifts down moves the element
/// down). The release hands the flight back to its springs with the inward velocity in progress
/// per second, toward the laid-out box when it commits ([`EdgeSwipeScrubConfig::commits`]) or
/// back to its source otherwise; a cancelled swipe returns to the source at rest.
///
/// Scrubbing needs a running flight: navigate in [`Self::on_activate`] (e.g. pop the route that
/// owns the element, so it flies back to the previous screen's `layout_id` owner), and restore
/// the route in [`Self::on_release`] when the release did not commit.
pub struct EdgeSwipeScrubController {
    config: EdgeSwipeScrubConfig,
    start: [f32; 2],
    /// Initial progress (`0..=1`) for the current swipe, added to signed `inward / travel`
    /// before clamping and commit evaluation so catching a mid-flight transition can both commit
    /// on cumulative progress and scrub backward below the caught point.
    base_progress: f32,
    progress: f32,
    contact: Contact,
    start_progress: Option<Rc<dyn Fn() -> f32>>,
    on_activate: Option<Rc<dyn Fn()>>,
    on_release: Option<ReleaseCallback>,
}

impl std::fmt::Debug for EdgeSwipeScrubController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EdgeSwipeScrubController")
            .field("config", &self.config)
            .field("progress", &self.progress)
            .field("contact", &self.contact)
            .finish_non_exhaustive()
    }
}

impl EdgeSwipeScrubController {
    /// A controller for `config`.
    pub fn new(config: EdgeSwipeScrubConfig) -> Self {
        Self {
            config,
            start: [0.0; 2],
            base_progress: 0.0,
            progress: 0.0,
            contact: Contact::None,
            start_progress: None,
            on_activate: None,
            on_release: None,
        }
    }

    /// Samples the starting progress (`0..=1`) when a swipe activates so catching a mid-flight
    /// transition adds signed inward travel to that progress before clamping and commit evaluation.
    #[must_use]
    pub fn start_progress(mut self, f: impl Fn() -> f32 + 'static) -> Self {
        self.start_progress = Some(Rc::new(f));
        self
    }

    /// Sets the starting progress (`0..=1`) for the next swipe (or before activation), enabling
    /// mid-flight catch and outward reverse scrubbing for imperative [`Self::handle_event`]
    /// callers. Non-finite values clamp to `0.0`; resets to `0.0` once that swipe releases (a tap
    /// on the edge is none).
    pub fn begin_from(&mut self, progress: f32) {
        self.base_progress = finite_or_zero(progress).clamp(0.0, 1.0);
        if !self.is_active() {
            self.progress = self.base_progress;
        }
    }

    /// Runs `f` when the swipe activates (before its first scrub).
    #[must_use]
    pub fn on_activate(mut self, f: impl Fn() + 'static) -> Self {
        self.on_activate = Some(Rc::new(f));
        self
    }

    /// Runs `f(commit)` after the release (or cancellation) of an active swipe.
    #[must_use]
    pub fn on_release(mut self, f: impl Fn(bool) + 'static) -> Self {
        self.on_release = Some(Rc::new(f));
        self
    }

    /// The configuration.
    #[inline]
    pub fn config(&self) -> &EdgeSwipeScrubConfig {
        &self.config
    }

    /// The last scrubbed progress (`0..=1`).
    #[inline]
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// Whether the swipe is active.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.contact == Contact::Active
    }

    /// Handles one edge-swipe event (`payload = [edge, inward dp, inward dp/s]`), sending the
    /// resulting commands to `sink`. A `Began` while a swipe is still active (its end was lost)
    /// releases that one first; `Active` without `Began` starts from its own position.
    pub fn handle_event(&mut self, ev: &CustomEvent, mut sink: impl FnMut(ProjectionCommand)) {
        let from = self.activation_sampler(ev).map(|sample| sample());
        self.step(ev, from).run(&mut sink, || true);
    }

    /// The [`Self::start_progress`] callback, when `ev` activates the swipe. Like every other
    /// callback it may unmount the swipe's node, so the caller runs it while nothing borrows the
    /// controller, and hands the result to [`Self::step`].
    pub(crate) fn activation_sampler(&mut self, ev: &CustomEvent) -> Option<Rc<dyn Fn() -> f32>> {
        if ev.common.phase != NvGesturePhase::Active {
            return None;
        }
        let sample = self.start_progress.clone()?;
        match self.contact {
            Contact::None => self.start = [ev.common.x, ev.common.y],
            Contact::Down => {}
            _ => return None,
        }
        self.contact = Contact::Sampling;
        Some(sample)
    }

    /// [`Self::handle_event`] returning its effects instead of running them. `from` is what
    /// [`Self::activation_sampler`] asked for.
    pub(crate) fn step(&mut self, ev: &CustomEvent, from: Option<f32>) -> ScrubEffects {
        let c = ev.common;
        match c.phase {
            NvGesturePhase::Began => {
                let fx = self.release(0.0, false);
                self.start = [c.x, c.y];
                self.progress = self.base_progress;
                self.contact = Contact::Down;
                fx
            }
            NvGesturePhase::Active | NvGesturePhase::Update => {
                let mut fx = ScrubEffects::default();
                if self.contact != Contact::Active {
                    match (self.contact, from) {
                        _ if c.phase == NvGesturePhase::Update => return fx,
                        (Contact::Sampling, Some(from)) => self.base_progress = finite_or_zero(from).clamp(0.0, 1.0),
                        // A host may leave out `Began`.
                        (Contact::None, None) => self.start = [c.x, c.y],
                        (Contact::Down, None) => {}
                        // The app cancelled the swipe, or sampling the progress ended it.
                        _ => return fx,
                    }
                    self.contact = Contact::Active;
                    fx.activate = self.on_activate.clone();
                }
                self.progress = (self.base_progress
                    + finite_or_zero(ev.payload.f32(1)) / self.config.travel())
                .clamp(0.0, 1.0);
                let edge = ScreenEdge::from_bits_truncate(ev.payload.0[0] as u8);
                let (dx, dy) = (finite_or_zero(c.x - self.start[0]), finite_or_zero(c.y - self.start[1]));
                let drag_offset = if edge.intersects(ScreenEdge::LEFT | ScreenEdge::RIGHT) { (0.0, dy) } else { (dx, 0.0) };
                fx.scrub = Some(ProjectionCommand::Scrub { layout_id: self.config.layout_id, progress: self.progress, drag_offset });
                fx
            }
            NvGesturePhase::End => {
                let velocity = finite_or_zero(ev.payload.f32(2));
                let commit = self.config.commits(self.progress, velocity);
                self.release(velocity / self.config.travel(), commit)
            }
            NvGesturePhase::Failed | NvGesturePhase::Cancelled => self.release(0.0, false),
            NvGesturePhase::Undetermined => ScrubEffects::default(),
        }
    }

    /// [`Self::handle_event`] sending to a renderer's [`ProjectionHandle`].
    #[inline]
    pub fn handle_event_with_handle(&mut self, ev: &CustomEvent, handle: &ProjectionHandle) {
        self.handle_event(ev, |cmd| handle.send(cmd));
    }

    /// Ends an active swipe without committing. What the contact still does is ignored until it
    /// ends.
    pub fn cancel(&mut self, mut sink: impl FnMut(ProjectionCommand)) {
        let down = self.contact != Contact::None;
        let fx = self.release(0.0, false);
        if down {
            self.contact = Contact::Dropped;
        }
        fx.run(&mut sink, || true);
    }

    /// Ends the contact; an active swipe releases its flight.
    pub(crate) fn release(&mut self, progress_per_s: f32, commit: bool) -> ScrubEffects {
        if std::mem::replace(&mut self.contact, Contact::None) != Contact::Active {
            return ScrubEffects::default();
        }
        self.base_progress = 0.0;
        ScrubEffects {
            release: Some(ProjectionCommand::ReleaseProgress { layout_id: self.config.layout_id, progress_per_s, commit }),
            on_release: self.on_release.clone().map(|f| (f, commit)),
            ..ScrubEffects::default()
        }
    }
}

/// `v`, `0` when negative, `default` when NaN.
#[inline]
fn non_negative(v: f32, default: f32) -> f32 {
    if v.is_nan() { default } else { v.max(0.0) }
}
