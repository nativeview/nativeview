//! Single authoritative direction-aware transition state machine unifying stack push/pop/replace,
//! per-route [`RouteTransition`] presets, edge-swipe-back velocity handoff, mid-flight reversal,
//! reduced-motion fallback, and adaptive [`RoutePresentation`] (`Push`, `Sheet`, `Split`, `Drawer`)
//! on one `[0.0 ..= 1.0]` coordinate. At `0.0` the front screen is fully presented; at `1.0` it has
//! exited.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_physics::{SpringSpec, SpringState};
use nativeview_reactive::LocalSignal;
use nativeview_tables::transform::Transform2D;
use nativeview_view::{use_frame_loop, FrameLoop};

use crate::route::{RoutePresentation, RouteTransition};
use crate::stack::{NavDirection, NavigationAction, ViewId};
use crate::{BackGestureState, EdgeSwipeVisual, InteractiveBackGesture};

use super::style::SlotDisplayMode;

/// Minimum viewport width (dp) at which [`RoutePresentation::Split`] shows primary and detail
/// views side-by-side instead of falling back to a horizontal stack push.
pub(crate) const SPLIT_BREAKPOINT_PX: f32 = 768.0;

#[derive(Clone, Copy, PartialEq)]
struct Layers<K> {
    front: K,
    back: K,
    presentation: RoutePresentation,
    transition: RouteTransition,
    direction: NavDirection,
}

/// Lifecycle notification emitted by [`Motion::update`] for [`crate::on_transition_start`] and
/// [`crate::on_transition_end`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TransitionNotice<K = ViewId> {
    pub(super) entering: K,
    pub(super) exiting: K,
    pub(super) direction: NavDirection,
    pub(super) immediate: bool,
}

/// Callback invoked when an animated transition settles or is interrupted mid-flight.
pub(super) type SettleNotifier = Rc<RefCell<Option<Box<dyn FnOnce(bool)>>>>;

#[derive(Clone, Copy)]
pub(super) struct Slide<K: 'static = ViewId> {
    layers: LocalSignal<Option<Layers<K>>>,
    spring: LocalSignal<SpringState>,
    pub(super) gesture: BackGestureState,
}

/// Returns whether `(transition, presentation)` animates along the horizontal axis and can be
/// grabbed mid-flight by the leading-edge back swipe without snapping or changing transition type.
#[inline]
fn is_horizontally_scrubbable(
    transition: RouteTransition,
    presentation: RoutePresentation,
) -> bool {
    match transition {
        RouteTransition::SlideHorizontal | RouteTransition::Spring(_) => true,
        RouteTransition::Default => matches!(
            presentation,
            RoutePresentation::Push
                | RoutePresentation::Split
                | RoutePresentation::CardStack { .. }
        ),
        RouteTransition::SlideFromBottom
        | RouteTransition::Fade
        | RouteTransition::Flip
        | RouteTransition::None => false,
    }
}

pub(super) struct Motion<K: 'static = ViewId> {
    pub(super) slide: Slide<K>,
    spec: LocalSignal<SpringSpec>,
    clock: FrameLoop,
    dragging: bool,
    on_settle: SettleNotifier,
    cancel_on_settle: Rc<Cell<bool>>,
}

impl<K: Copy + Eq + 'static> Motion<K> {
    pub(super) fn new(gesture: BackGestureState) -> Self {
        let layers: LocalSignal<Option<Layers<K>>> = LocalSignal::new(None);
        let spring = LocalSignal::new(SpringState::settled(0.0));
        let default_spec = SpringSpec::from_duration_bounce(0.35, 0.0);
        let spec = LocalSignal::new(default_spec);
        let on_settle: SettleNotifier = Rc::new(RefCell::new(None));
        let cancel_on_settle = Rc::new(Cell::new(false));
        let settle_for_loop = Rc::clone(&on_settle);
        let cancel_for_loop = Rc::clone(&cancel_on_settle);
        let clock = use_frame_loop(move |dt| {
            let mut state = spring.peek();
            let cur_spec = spec.peek();
            let allow_enter_overshoot = cur_spec.damping_ratio() < 1.0;
            let done = state.step(&cur_spec, dt)
                || (state.target == 1.0 && state.value >= 1.0)
                || (!allow_enter_overshoot && state.target == 0.0 && state.value <= 0.0);
            spring.set(state);
            if done {
                gesture.set_inflight_progress(0.0);
                let cancelled = cancel_for_loop.replace(false);
                // Invoke settle callback BEFORE clearing `layers` so `RetentionPolicy::Unmount`
                // departing slots still receive `on_transition_end` before disposal.
                let cb = settle_for_loop.borrow_mut().take();
                if let Some(cb) = cb {
                    cb(cancelled);
                }
                layers.set(None);
            } else {
                let scrubbable = state.target == 0.0
                    && layers
                        .peek()
                        .is_some_and(|p| is_horizontally_scrubbable(p.transition, p.presentation));
                gesture.set_inflight_progress(if scrubbable {
                    state.value.clamp(0.0, 1.0)
                } else {
                    0.0
                });
            }
            !done
        });
        Self {
            slide: Slide {
                layers,
                spring,
                gesture,
            },
            spec,
            clock,
            dragging: false,
            on_settle,
            cancel_on_settle,
        }
    }

    pub(super) fn finish_pending_as_interrupted(&mut self) {
        self.cancel_on_settle.set(false);
        let cb = self.on_settle.borrow_mut().take();
        if let Some(cb) = cb {
            cb(true);
        }
    }

    pub(super) fn set_on_settle(&mut self, cb: impl FnOnce(bool) + 'static) {
        *self.on_settle.borrow_mut() = Some(Box::new(cb));
    }

    pub(super) fn stop(&mut self) {
        self.clock.stop();
        self.dragging = false;
        self.slide.gesture.set_inflight_progress(0.0);
        if self.slide.layers.peek().is_some() {
            self.slide.layers.set(None);
        }
        self.finish_pending_as_interrupted();
    }

    /// Returns whether `presentation` renders side-by-side on the current viewport width.
    #[inline]
    pub(super) fn is_split_wide(&self, presentation: RoutePresentation, has_primary: bool) -> bool {
        presentation == RoutePresentation::Split
            && has_primary
            && self.slide.width() >= SPLIT_BREAKPOINT_PX
    }

    /// Returns whether the active direction is right-to-left (tracked).
    #[inline]
    pub(super) fn is_rtl(&self) -> bool {
        self.slide.gesture.config.get().rtl
    }

    /// Resolves the effective transition preset taking direction, presentation, and reduced motion
    /// into account.
    fn resolve_transition(
        requested: RouteTransition,
        direction: NavDirection,
        action: NavigationAction,
        reduced_motion: bool,
    ) -> RouteTransition {
        if matches!(requested, RouteTransition::None) {
            return RouteTransition::None;
        }
        if direction == NavDirection::Replace {
            if action == NavigationAction::SwitchTab && matches!(requested, RouteTransition::Default)
            {
                return RouteTransition::None;
            }
            if matches!(requested, RouteTransition::Default) {
                return if reduced_motion {
                    RouteTransition::None
                } else {
                    RouteTransition::Fade
                };
            }
        }
        if reduced_motion {
            match requested {
                RouteTransition::Fade => RouteTransition::Fade,
                _ => RouteTransition::None,
            }
        } else {
            requested
        }
    }

    fn spring_for(transition: RouteTransition, reduced_motion: bool) -> SpringSpec {
        match transition {
            RouteTransition::Spring(custom) => custom,
            RouteTransition::Fade if reduced_motion => SpringSpec::from_duration_bounce(0.12, 0.0),
            RouteTransition::Fade => SpringSpec::from_duration_bounce(0.22, 0.0),
            _ => SpringSpec::from_duration_bounce(0.35, 0.0),
        }
    }

    /// Updates the transition state machine. Returns `(other_visible_view, is_departing)` plus an
    /// optional [`TransitionNotice`] when a new transition began (or completed immediately).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn update(
        &mut self,
        old: Option<K>,
        active: K,
        previous: Option<K>,
        active_pres: RoutePresentation,
        old_pres: Option<RoutePresentation>,
        requested_transition: RouteTransition,
        in_place: bool,
    ) -> (Option<(K, bool)>, Option<TransitionNotice<K>>) {
        let Slide {
            layers,
            spring,
            gesture,
            ..
        } = self.slide;
        let config = gesture.config.get();
        let width = self.slide.width();
        let drag = gesture.is_active() && previous.is_some();
        let pair = layers.get();
        let changed = old.is_some_and(|view| view != active);
        let action = gesture.action.peek();
        let direction = gesture.direction.peek();
        if changed && gesture.is_active() {
            gesture.cancel();
        }

        let effective_transition =
            Self::resolve_transition(requested_transition, direction, action, config.reduced_motion);

        if in_place
            || (changed && effective_transition == RouteTransition::None)
            || (!drag && config.reduced_motion && effective_transition != RouteTransition::Fade)
        {
            self.stop();
            let notice = changed.then(|| TransitionNotice {
                entering: active,
                exiting: old.unwrap_or(active),
                direction,
                immediate: true,
            });
            return (None, notice);
        }

        let eff_pres = |p: RoutePresentation| match p {
            RoutePresentation::Split => RoutePresentation::Push,
            other => other,
        };

        if drag && !changed {
            let started_drag = !self.dragging;
            self.clock.stop();
            self.dragging = true;
            let Some(back) = previous else {
                return (None, None);
            };
            let preserved_transition = if config.reduced_motion {
                RouteTransition::None
            } else if let Some(prev_pair) = pair
                && prev_pair.front == active
                && prev_pair.back == back
                && is_horizontally_scrubbable(prev_pair.transition, prev_pair.presentation)
            {
                prev_pair.transition
            } else {
                RouteTransition::Default
            };
            let next = Layers {
                front: active,
                back,
                presentation: eff_pres(active_pres),
                transition: preserved_transition,
                direction: NavDirection::Backward,
            };
            let same_drag_pair = pair.is_some_and(|p| p.front == next.front && p.back == next.back);
            if pair != Some(next) {
                if !same_drag_pair {
                    self.finish_pending_as_interrupted();
                }
                layers.set(Some(next));
            }
            let notice = (started_drag && !same_drag_pair).then_some(TransitionNotice {
                entering: back,
                exiting: active,
                direction: NavDirection::Backward,
                immediate: false,
            });
            return (Some((back, false)), notice);
        }

        let mut notice = None;
        if self.dragging || changed {
            let released = std::mem::take(&mut self.dragging);
            let back = direction == NavDirection::Backward
                || matches!(action, NavigationAction::Pop | NavigationAction::PopToRoot);
            let next = if !changed && released {
                match pair {
                    Some(p) => p,
                    None => return (None, None),
                }
            } else if back {
                let Some(prev_old) = old else {
                    return (None, None);
                };
                Layers {
                    front: prev_old,
                    back: active,
                    presentation: eff_pres(old_pres.unwrap_or(active_pres)),
                    transition: effective_transition,
                    direction: NavDirection::Backward,
                }
            } else if direction == NavDirection::Forward
                || matches!(action, NavigationAction::Push | NavigationAction::DeepLink)
            {
                let Some(prev_old) = old else {
                    return (None, None);
                };
                Layers {
                    front: active,
                    back: prev_old,
                    presentation: eff_pres(active_pres),
                    transition: effective_transition,
                    direction: NavDirection::Forward,
                }
            } else if effective_transition != RouteTransition::None {
                let Some(prev_old) = old else {
                    return (None, None);
                };
                Layers {
                    front: active,
                    back: prev_old,
                    presentation: eff_pres(active_pres),
                    transition: effective_transition,
                    direction: NavDirection::Replace,
                }
            } else {
                self.stop();
                let imm = changed.then(|| TransitionNotice {
                    entering: active,
                    exiting: old.unwrap_or(active),
                    direction,
                    immediate: true,
                });
                return (None, imm);
            };

            if width <= 0.0 {
                self.stop();
                let imm = changed.then(|| TransitionNotice {
                    entering: active,
                    exiting: old.unwrap_or(active),
                    direction,
                    immediate: true,
                });
                return (None, imm);
            }

            let axis_span = if next.presentation == RoutePresentation::Sheet
                || next.transition == RouteTransition::SlideFromBottom
            {
                self.slide.height().max(1.0)
            } else {
                width
            };
            let target = if next.front == active { 0.0 } else { 1.0 };
            let same_pair = pair.is_some_and(|p| p.front == next.front && p.back == next.back);
            let gesture_commit = released && changed && same_pair;
            let gesture_cancel = released && !changed && same_pair;

            if gesture_cancel {
                // Edge-swipe released without committing: animate back to 0.0 and report
                // `interrupted: true` on settle.
                self.cancel_on_settle.set(true);
            } else if gesture_commit {
                // Edge-swipe committed the exact pair already started on drag begin: keep the
                // active settle callback without firing false interruption or duplicate start.
                self.cancel_on_settle.set(false);
            } else if changed {
                self.finish_pending_as_interrupted();
                self.cancel_on_settle.set(false);
                notice = Some(TransitionNotice {
                    entering: active,
                    exiting: old.unwrap_or(active),
                    direction: next.direction,
                    immediate: false,
                });
            }

            let state = if !same_pair {
                SpringState::new(1.0 - target, target)
            } else if released {
                let (progress, speed) = gesture.release.peek();
                SpringState::with_velocity(progress, speed / axis_span, target)
            } else {
                // Mid-flight reversal (e.g. Push -> Pop or Pop -> Push): preserve live position &
                // velocity with zero snap!
                let mut state = spring.peek();
                state.retarget(target);
                state
            };

            self.spec
                .set(Self::spring_for(next.transition, config.reduced_motion));
            spring.set(state);
            let scrubbable =
                target == 0.0 && is_horizontally_scrubbable(next.transition, next.presentation);
            gesture.set_inflight_progress(if scrubbable {
                state.value.clamp(0.0, 1.0)
            } else {
                0.0
            });
            if pair != Some(next) {
                layers.set(Some(next));
            }
            self.clock.start();
        }
        let Some(pair) = layers.peek() else {
            return (None, notice);
        };
        let other = if pair.front == active {
            (pair.back, false)
        } else {
            (pair.front, true)
        };
        (Some(other), notice)
    }
}

impl<K: Copy + Eq + 'static> Slide<K> {
    pub(super) fn has_layers(self) -> bool {
        self.layers.get().is_some()
    }

    pub(super) fn is_reduced_motion(self) -> bool {
        self.gesture.config.get().reduced_motion
    }

    /// Progress in `0.0..=1.0` used to scale and un-round a resting/scrubbed `CardUnderlay`
    /// (`0.0` at rest when no transition or drag is active).
    pub(super) fn card_progress(self) -> f32 {
        if self.gesture.is_active() {
            self.gesture.progress().clamp(0.0, 1.0)
        } else if self.layers.get().is_some() {
            self.spring.get().value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub(super) fn width(self) -> f32 {
        self.gesture.measured.get()
    }

    fn height(self) -> f32 {
        let height = self.gesture.measured_height.get();
        if height > 0.0 { height } else { self.width() }
    }

    fn progress(self) -> f32 {
        if self.gesture.is_active() {
            self.gesture.progress()
        } else {
            self.spring.get().value
        }
    }

    fn sample(self) -> EdgeSwipeVisual {
        let gesture = self.gesture;
        let progress = self.progress();
        let width = self.width();
        if width <= 0.0 {
            return gesture.visual();
        }
        InteractiveBackGesture::new(gesture.config.get()).visual_for(progress, width)
    }

    fn horizontal(self, view: K, pair: Layers<K>) -> Option<Transform2D> {
        let x = if pair.front == view {
            self.sample().active_translate_x
        } else if pair.back == view {
            self.sample().underlay_translate_x
        } else {
            0.0
        };
        (x != 0.0).then(|| Transform2D::translate(x, 0.0))
    }

    pub(super) fn casts_shadow(self, view: K) -> bool {
        self.layers.get().is_some_and(|p| {
            p.front == view && is_horizontally_scrubbable(p.transition, p.presentation)
                && !self.gesture.config.get().reduced_motion
        })
    }

    pub(super) fn transform(self, view: K) -> Option<Transform2D> {
        let pair = self.layers.get()?;
        let cfg = self.gesture.config.get();
        if cfg.reduced_motion {
            return None;
        }
        let p = self.progress().clamp(0.0, 1.0);
        match pair.transition {
            RouteTransition::None | RouteTransition::Fade => None,
            RouteTransition::SlideFromBottom => {
                if pair.front != view {
                    return None;
                }
                let y = p * self.height();
                (y != 0.0).then(|| Transform2D::translate(0.0, y))
            }
            RouteTransition::Flip => {
                let dir = if cfg.rtl { -1.0 } else { 1.0 };
                let deg = if pair.front == view {
                    dir * p * 180.0
                } else if pair.back == view {
                    -dir * (1.0 - p) * 180.0
                } else {
                    return None;
                };
                Some(
                    Transform2D::perspective(1200.0)
                        .with_rotate_y(deg)
                        .backface_hidden(),
                )
            }
            RouteTransition::SlideHorizontal => self.horizontal(view, pair),
            RouteTransition::Spring(_) => {
                let raw_p = self.progress();
                let dir = if cfg.rtl { -1.0 } else { 1.0 };
                let w = self.width();
                let parallax = cfg.parallax_ratio.clamp(0.0, 1.0);
                let x = if pair.front == view {
                    dir * raw_p * w
                } else if pair.back == view {
                    -dir * (1.0 - raw_p.clamp(0.0, 1.0)) * parallax * w
                } else {
                    0.0
                };
                (x != 0.0).then(|| Transform2D::translate(x, 0.0))
            }
            RouteTransition::Default => match pair.presentation {
                RoutePresentation::Push | RoutePresentation::Split => self.horizontal(view, pair),
                RoutePresentation::CardStack { .. } => {
                    if pair.front != view {
                        return None;
                    }
                    self.horizontal(view, pair)
                }
                RoutePresentation::Sheet => {
                    if pair.front != view {
                        return None;
                    }
                    let y = p * self.height();
                    (y != 0.0).then(|| Transform2D::translate(0.0, y))
                }
                RoutePresentation::Drawer => {
                    if pair.front != view {
                        return None;
                    }
                    let dir = if cfg.rtl { 1.0 } else { -1.0 };
                    let x = dir * p * self.width();
                    (x != 0.0).then(|| Transform2D::translate(x, 0.0))
                }
            },
        }
    }

    pub(super) fn opacity(self, view: K) -> f32 {
        let Some(pair) = self.layers.get() else {
            return 1.0;
        };
        let p = self.progress().clamp(0.0, 1.0);
        match pair.transition {
            RouteTransition::Fade => {
                if pair.front == view {
                    1.0 - p
                } else if pair.back == view {
                    p
                } else {
                    1.0
                }
            }
            RouteTransition::Flip => {
                if pair.front == view {
                    if p <= 0.5 { 1.0 } else { 0.0 }
                } else if pair.back == view {
                    if p > 0.5 { 1.0 } else { 0.0 }
                } else {
                    1.0
                }
            }
            _ => 1.0,
        }
    }

    pub(super) fn scrim(self, view: K, mode: SlotDisplayMode) -> f32 {
        let max_alpha = self.gesture.config.get().scrim_max_alpha.clamp(0.0, 1.0);
        if let Some(pair) = self.layers.get()
            && pair.back == view
        {
            return match pair.transition {
                RouteTransition::Fade | RouteTransition::Flip | RouteTransition::None => 0.0,
                RouteTransition::SlideFromBottom => (1.0 - self.progress().clamp(0.0, 1.0)) * max_alpha,
                _ => match pair.presentation {
                    RoutePresentation::Sheet | RoutePresentation::Drawer => {
                        (1.0 - self.progress().clamp(0.0, 1.0)) * max_alpha
                    }
                    RoutePresentation::CardStack { .. } => {
                        (1.0 - self.progress().clamp(0.0, 1.0)) * max_alpha * 0.45
                    }
                    RoutePresentation::Push | RoutePresentation::Split => self.sample().scrim_alpha,
                },
            };
        }
        match mode {
            SlotDisplayMode::Backdrop => max_alpha,
            SlotDisplayMode::CardUnderlay { .. } => max_alpha * 0.45,
            _ => 0.0,
        }
    }
}
