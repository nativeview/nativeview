//! [`use_animated_signal`]: an animated number as a reactive signal, for content that has to be
//! drawn or written anew for every frame (a vector picture, a counter, a layout size).
//!
//! Prefer a [`MotionValue`](super::MotionValue) bound to a node channel (`.motion_x(..)`,
//! `.motion_opacity(..)`, ...) where one fits: those animations never touch the reactive graph.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{Key64, SurfaceId};
use nativeview_engine::TickDemand;
use nativeview_interop::traits::{use_trait, ReducedMotion};
use nativeview_reactive::{
    create_effect_with_payload_in_scope, current_scope_id, current_surface_waker, is_scope_active, on_activate,
    on_cleanup, untrack, LocalSignal, ReadSignal, ScopeId,
};
use nativeview_store::NodeStore;
use nativeview_view::{with_mount_cx, IntoProp, ViewFrameTick};

use super::{ActiveAnimation, MotionAnimation};
use crate::spring::MotionPreference;

const TICK_KEY: u64 = Key64::of("nv.motion.animated_signal").0;

/// Longest step of one frame, so an animation continues where it was after a stalled frame.
const MAX_STEP_MS: u64 = 100;

struct Player {
    scope: ScopeId,
    value: LocalSignal<f32>,
    velocity: Cell<f32>,
    active: RefCell<Option<ActiveAnimation>>,
    /// Frame time of the last step; `None` until the first frame after a start or a pause.
    last_ms: Cell<Option<u64>>,
}

impl Player {
    fn start(&self, animation: MotionAnimation, preference: MotionPreference) {
        let active = animation.start(self.value.peek(), self.velocity.get(), preference);
        *self.active.borrow_mut() = Some(active);
        self.last_ms.set(None);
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

    fn frame(&self, now_ms: u64) -> bool {
        if !is_scope_active(self.scope) {
            self.last_ms.set(None);
            return true;
        }
        let elapsed = self.last_ms.replace(Some(now_ms)).map_or(0, |last| now_ms.saturating_sub(last));
        self.advance(elapsed.min(MAX_STEP_MS) as f32 / 1_000.0)
    }
}

/// Running players of one surface.
#[derive(Default)]
struct Players {
    running: RefCell<Vec<Rc<Player>>>,
}

impl Players {
    fn add(&self, player: &Rc<Player>) {
        let mut running = self.running.borrow_mut();
        if !running.iter().any(|p| Rc::ptr_eq(p, player)) {
            running.push(Rc::clone(player));
        }
        drop(running);
        current_surface_waker().wake();
    }

    fn remove(&self, player: &Rc<Player>) {
        self.running.borrow_mut().retain(|p| !Rc::ptr_eq(p, player));
    }
}

struct PlayersTick(Rc<Players>);

impl ViewFrameTick for PlayersTick {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, now_ms: u64) -> bool {
        // The list is not borrowed while signals are set.
        let mut running = self.0.running.take();
        let ran = running.iter().any(|p| is_scope_active(p.scope));
        running.retain(|p| p.frame(now_ms));
        let mut added = self.0.running.replace(running);
        self.0.running.borrow_mut().append(&mut added);
        ran
    }

    fn demand(&self, _now_ms: u64) -> TickDemand {
        if self.0.running.borrow().iter().any(|p| is_scope_active(p.scope)) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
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
    let scope = current_scope_id();
    let value = LocalSignal::new(initial);
    let player = Rc::new(Player {
        scope,
        value,
        velocity: Cell::new(0.0),
        active: RefCell::new(None),
        last_ms: Cell::new(None),
    });
    let players: Rc<RefCell<Option<Rc<Players>>>> = Rc::default();

    let (gone, of) = (Rc::clone(&player), Rc::clone(&players));
    on_cleanup(move || {
        if let Some(players) = of.borrow().as_ref() {
            players.remove(&gone);
        }
    });
    let resumed = Rc::clone(&player);
    on_activate(move || {
        // A paused player asks for no frame, so the host has to ask again.
        if resumed.active.borrow().is_some() {
            current_surface_waker().wake();
        }
    });

    let animation = animation.into_prop();
    let playing: Cell<Option<Playing>> = Cell::new(None);
    create_effect_with_payload_in_scope(scope, move |payload| {
        let next = animation.get();
        let reduced = use_trait::<ReducedMotion>();
        let preference = MotionPreference::from_reduced_motion(reduced);
        if players.borrow().is_none() {
            let _ = with_mount_cx(payload, |cx| {
                if let Some(state) = cx.surface_state(TICK_KEY, Players::default) {
                    let ticked = Rc::clone(&state);
                    cx.ensure_frame_tick(TICK_KEY, move || Box::new(PlayersTick(ticked)));
                    *players.borrow_mut() = Some(state);
                }
            });
        }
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
            match players.borrow().as_ref() {
                Some(players) if player.active.borrow().is_some() => players.add(&player),
                Some(players) => players.remove(&player),
                // Without a surface there is no frame clock.
                None => player.finish(),
            }
        });
    });
    value.read_only()
}
