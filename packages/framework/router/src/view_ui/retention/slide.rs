//! A stack transition and an edge swipe share one coordinate. At zero the front
//! screen covers the back screen. At one the front screen is off the trailing edge.

use nativeview_physics::{SpringSpec, SpringState};
use nativeview_reactive::LocalSignal;
use nativeview_view::{FrameLoop, use_frame_loop};

use crate::{BackGestureState, EdgeSwipeVisual, InteractiveBackGesture, NavigationAction, ViewId};

#[derive(Clone, Copy, PartialEq)]
struct Layers {
    front: ViewId,
    back: ViewId,
}

#[derive(Clone, Copy)]
pub(super) struct Slide {
    layers: LocalSignal<Option<Layers>>,
    spring: LocalSignal<SpringState>,
    gesture: BackGestureState,
    width: LocalSignal<f32>,
}

pub(super) struct Motion {
    pub(super) slide: Slide,
    clock: FrameLoop,
    dragging: bool,
}

impl Motion {
    pub(super) fn new(gesture: BackGestureState, width: LocalSignal<f32>) -> Self {
        let layers = LocalSignal::new(None);
        let spring = LocalSignal::new(SpringState::settled(0.0));
        let spec = SpringSpec::from_duration_bounce(0.35, 0.0);
        let clock = use_frame_loop(move |dt| {
            let mut state = spring.peek();
            let done = state.step(&spec, dt) || (state.target == 1.0 && state.value >= 1.0)
                || (state.target == 0.0 && state.value <= 0.0);
            spring.set(state);
            if done {
                layers.set(None);
            }
            !done
        });
        Self {
            slide: Slide {
                layers,
                spring,
                gesture,
                width,
            },
            clock,
            dragging: false,
        }
    }

    pub(super) fn stop(&mut self) {
        self.clock.stop();
        self.dragging = false;
        if self.slide.layers.peek().is_some() {
            self.slide.layers.set(None);
        }
    }

    /// The other visible screen and whether it is on top of the new active one.
    pub(super) fn update(
        &mut self,
        old: Option<ViewId>,
        active: ViewId,
        previous: Option<ViewId>,
        zoom: bool,
    ) -> Option<(ViewId, bool)> {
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
        if changed && gesture.is_active() {
            gesture.cancel();
        }
        if zoom || config.reduced_motion {
            self.stop();
            return None;
        }
        if drag && !changed {
            self.clock.stop();
            self.dragging = true;
            let back = previous?;
            let next = Layers { front: active, back };
            if pair != Some(next) {
                layers.set(Some(next));
            }
            return Some((back, false));
        }
        if self.dragging || changed {
            let released = std::mem::take(&mut self.dragging);
            let back = matches!(
                gesture.action.peek(),
                NavigationAction::Pop | NavigationAction::PopToRoot
            );
            let next = if !changed && released {
                pair?
            } else if back {
                Layers {
                    front: old?,
                    back: active,
                }
            } else if matches!(
                gesture.action.peek(),
                NavigationAction::Push | NavigationAction::DeepLink
            ) {
                Layers {
                    front: active,
                    back: old?,
                }
            } else {
                self.stop();
                return None;
            };
            if width <= 0.0 {
                self.stop();
                return None;
            }
            let target = if next.front == active { 0.0 } else { 1.0 };
            let state = if pair != Some(next) {
                SpringState::new(1.0 - target, target)
            } else if released {
                let (progress, speed) = gesture.release.peek();
                SpringState::with_velocity(progress, speed / width, target)
            } else {
                let mut state = spring.peek();
                state.retarget(target);
                state
            };
            spring.set(state);
            if pair != Some(next) {
                layers.set(Some(next));
            }
            self.clock.start();
        }
        let pair = layers.peek()?;
        Some(if pair.front == active {
            (pair.back, false)
        } else {
            (pair.front, true)
        })
    }
}

impl Slide {
    fn width(self) -> f32 {
        let width = self.width.get();
        if width > 0.0 { width } else { self.gesture.measured.get() }
    }

    fn sample(self) -> EdgeSwipeVisual {
        let gesture = self.gesture;
        let progress = if gesture.is_active() {
            gesture.progress()
        } else {
            self.spring.get().value
        };
        let width = self.width();
        if width <= 0.0 {
            return gesture.visual();
        }
        InteractiveBackGesture::new(gesture.config.get()).visual_for(progress, width)
    }

    pub(super) fn offset(self, view: ViewId) -> f32 {
        match self.layers.get() {
            Some(pair) if pair.front == view => self.sample().active_translate_x,
            Some(pair) if pair.back == view => self.sample().underlay_translate_x,
            _ => 0.0,
        }
    }

    pub(super) fn scrim(self, view: ViewId) -> f32 {
        if self.layers.get().is_some_and(|pair| pair.back == view) {
            self.sample().scrim_alpha
        } else {
            0.0
        }
    }
}
