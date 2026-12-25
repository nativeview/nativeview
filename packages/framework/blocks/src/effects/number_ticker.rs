//! Copy-in motion effect: spring-driven numeric counter (`number-ticker`).

use nativeview_motion::{SpringSpec, SpringState};
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, StoredValue, Task};
use nativeview_style::tw;
use nativeview_ui::parts::{now_ms, sleep_ms};
use nativeview_view::{component, use_style_env, Node, Prop, Text, View};

/// Analytical damped harmonic oscillator state backing [`NumberTicker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberTickerSpring {
    /// Spring physics parameters.
    pub spec: SpringSpec,
    /// Current position and velocity state.
    pub state: SpringState,
}

impl Default for NumberTickerSpring {
    fn default() -> Self {
        Self::new(0.0, SpringSpec::snappy())
    }
}

impl NumberTickerSpring {
    /// Creates a settled spring initialized at `initial`.
    #[must_use]
    pub fn new(initial: f64, spec: SpringSpec) -> Self {
        Self {
            spec,
            state: SpringState::settled(initial as f32),
        }
    }

    /// Retargets the spring mid-flight while preserving live velocity.
    pub fn retarget(&mut self, target: f64) {
        self.state.retarget(target as f32);
    }

    /// Advances the spring by `dt_s` seconds (or snaps immediately when `reduced_motion` is true).
    pub fn step(&mut self, dt_s: f32, reduced_motion: bool) -> bool {
        self.state.step_or_snap(&self.spec, dt_s, reduced_motion)
    }

    /// Returns the current interpolated numeric value.
    #[must_use]
    pub fn value(&self) -> f64 {
        f64::from(self.state.value)
    }

    /// Returns `true` once displacement and velocity are within rest thresholds.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.state.is_settled(&self.spec)
    }
}

/// Reactive `Copy` controller driving a [`NumberTickerSpring`] signal.
pub struct NumberTickerController {
    spring: LocalSignal<NumberTickerSpring>,
}

impl Clone for NumberTickerController {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl Copy for NumberTickerController {}

impl NumberTickerController {
    /// Creates a new reactive spring controller settled at `initial`.
    #[must_use]
    pub fn new(initial: f64, spec: SpringSpec) -> Self {
        Self {
            spring: LocalSignal::new(NumberTickerSpring::new(initial, spec)),
        }
    }

    /// Updates the spring target without discarding active velocity.
    ///
    /// Uses untracked reads so effects reacting to `target` do not subscribe to `spring`.
    pub fn set_target(&self, target: f64) {
        let Ok(mut next) = self.spring.try_with_untracked(|s| *s) else {
            return;
        };
        next.retarget(target);
        let _ = self.spring.try_set(next);
    }

    /// Advances the spring by `dt_s` seconds, returning `true` when settled or disposed.
    ///
    /// Uses untracked reads so caller-driven `tick_dt_s` effects advance exactly once per tick.
    pub fn tick(&self, dt_s: f32, reduced_motion: bool) -> bool {
        let Ok(mut next) = self.spring.try_with_untracked(|s| *s) else {
            return true;
        };
        let settled = next.step(dt_s, reduced_motion);
        let _ = self.spring.try_set(next);
        settled
    }

    /// Subscribes to the current interpolated display value.
    #[must_use]
    pub fn value(&self) -> f64 {
        self.spring.get().value()
    }

    /// Returns `true` when the spring is settled at its target.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.spring.get().is_settled()
    }
}

/// Spring-driven numeric counter that respects `prefers-reduced-motion`.
///
/// When `tick_dt_s` is `None`, target updates spawn a self-stopping spring timer loop via
/// [`nativeview_ui::parts::sleep_ms`] (falling back to immediate snap on runtimes without an
/// active async executor or when `reduced_motion` is enabled).
#[component]
pub fn NumberTicker(
    target: Prop<f64>,
    #[prop(default = 0)] decimals: usize,
    #[prop(default = SpringSpec::snappy())] spring: SpringSpec,
    #[prop(optional)] tick_dt_s: Option<LocalSignal<f32>>,
) -> impl View {
    let target = target.into_copy();
    let initial = untrack(|| target.get());
    let controller = NumberTickerController::new(initial, spring);
    let anim_task: StoredValue<Option<Task>> = StoredValue::new(None);
    let reduced_sig = LocalSignal::new(false);

    on_cleanup(move || {
        let _ = anim_task.try_write(|slot| {
            if let Some(t) = slot.take() {
                t.cancel();
            }
        });
    });

    create_effect(move || {
        let next_target = target.get();
        let reduced = use_style_env().reduced_motion;
        reduced_sig.set_if_changed(reduced);
        controller.set_target(next_target);
        if reduced {
            let _ = anim_task.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
            controller.tick(0.0, true);
            return;
        }
        if tick_dt_s.is_none() && !untrack(|| controller.is_settled()) {
            let _ = anim_task.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
            let spawned = nativeview_reactive::spawn(async move {
                let mut last_ms = now_ms();
                loop {
                    sleep_ms(16).await;
                    let now = now_ms();
                    let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                    last_ms = now;
                    let r = reduced_sig.try_with_untracked(|v| *v).unwrap_or(true);
                    if controller.tick(dt_s, r) {
                        break;
                    }
                }
                let _ = anim_task.try_write(|slot| slot.take());
            });
            if spawned.is_some() {
                let _ = anim_task.try_write(|slot| *slot = spawned);
            } else {
                // Synchronous/headless runtime without an async executor: converge cleanly.
                controller.tick(0.0, true);
            }
        }
    });

    if let Some(dt_sig) = tick_dt_s {
        create_effect(move || {
            let dt = dt_sig.get();
            if dt.is_finite() && dt > 0.0 {
                let reduced = use_style_env().reduced_motion;
                controller.tick(dt, reduced);
            }
        });
    }

    Node::new()
        .data_slot("number-ticker")
        .class(tw!("flex-row items-center"))
        .child(
            Text(move || format!("{:.*}", decimals, controller.value()))
                .class(tw!("text-2xl font-bold text-foreground")),
        )
}
