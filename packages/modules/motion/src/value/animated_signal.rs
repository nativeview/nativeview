//! [`use_animated_signal`]: an animated number as a reactive signal, for content that has to be
//! drawn or written anew for every frame (a vector picture, a counter, a layout size).
//!
//! Prefer a [`MotionValue`](super::MotionValue) bound to a node channel (`.motion_x(..)`,
//! `.motion_opacity(..)`, ...) where one fits: those animations never touch the reactive graph.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_reactive::{create_effect, untrack, LocalSignal, ReadSignal};
use nativeview_view::{use_frame_loop, IntoProp};

use super::{ActiveAnimation, MotionAnimation};
use crate::spring::MotionPreference;

struct Player {
    value: LocalSignal<f32>,
    velocity: Cell<f32>,
    active: RefCell<Option<ActiveAnimation>>,
}

impl Player {
    fn start(&self, animation: MotionAnimation, preference: MotionPreference) {
        let active = animation.start(self.value.peek(), self.velocity.get(), preference);
        *self.active.borrow_mut() = Some(active);
        if active.is_finished() {
            self.advance(0.0);
        }
    }

    /// Plays the animation to its end.
    fn finish(&self) {
        let duration = self.active.borrow().map_or(0.0, |a| a.duration_s());
        // An endless animation has no end: it stays where it is.
        if duration.is_finite() {
            self.advance(duration);
        }
        *self.active.borrow_mut() = None;
    }

    /// Advances the animation and returns whether it goes on.
    fn advance(&self, dt_s: f32) -> bool {
        let Some(mut anim) = self.active.take() else {
            return false;
        };
        let done = anim.seek(anim.elapsed_s() + dt_s);
        self.velocity.set(if done { 0.0 } else { anim.velocity() });
        if !done {
            *self.active.borrow_mut() = Some(anim);
        }
        self.value.set_if_changed(anim.value());
        !done
    }
}

/// What a player last started, and from where.
#[derive(Clone, Copy)]
struct Playing {
    animation: MotionAnimation,
    from: (f32, f32),
    reduced: bool,
}

/// A number starting at `initial` that plays `animation`, and plays it again from its current
/// value and velocity whenever `animation` changes. Every frame of the animation sets the signal;
/// at rest nothing runs.
///
/// While the user asks for reduced motion, springs and timings reach their end at once unless
/// the animation opts out. An endless repeat stands still and starts over when motion is back.
///
/// ```rust
/// use nativeview_motion::value::{use_animated_signal, with_spring};
/// use nativeview_motion::SpringSpec;
/// use nativeview_reactive::LocalSignal;
/// use nativeview_view::{ReactiveSurface, Text};
///
/// let _store = ReactiveSurface::render_to_store(|| {
///     let target = LocalSignal::new(72.0f32);
///     let shown = use_animated_signal(target.peek(), move || with_spring(target.get(), SpringSpec::gentle()));
///     Text(move || format!("{:.0} %", shown.get()))
/// });
/// ```
pub fn use_animated_signal<M>(initial: f32, animation: impl IntoProp<MotionAnimation, M>) -> ReadSignal<f32> {
    let value = LocalSignal::new(initial);
    let player = Rc::new(Player { value, velocity: Cell::new(0.0), active: RefCell::new(None) });
    let played = Rc::clone(&player);
    let frames = use_frame_loop(move |dt_s| played.advance(dt_s));

    let animation = animation.into_prop();
    let playing: Cell<Option<Playing>> = Cell::new(None);
    create_effect(move || {
        let next = animation.get();
        let reduced = use_trait::<ReducedMotion>();
        let preference = MotionPreference::from_reduced_motion(reduced);
        untrack(|| {
            let before = playing.get();
            let from = match before {
                Some(p) if p.animation == next => {
                    if p.reduced == reduced {
                        return;
                    }
                    let endless = next.start(p.from.0, p.from.1, MotionPreference::Full).final_value().is_none();
                    if !reduced && !endless {
                        playing.set(Some(Playing { reduced, ..p }));
                        return;
                    }
                    if !reduced {
                        value.set_if_changed(p.from.0);
                        player.velocity.set(p.from.1);
                    }
                    p.from
                }
                _ => (value.peek(), player.velocity.get()),
            };
            playing.set(Some(Playing { animation: next, from, reduced }));
            player.start(next, preference);
            frames.stop();
            if player.active.borrow().is_some() && !frames.start() {
                // Without a surface there is no frame clock.
                player.finish();
            }
        });
    });
    value.read_only()
}
