//! Copy-in motion effect: spring-driven numeric counter (`number-ticker`).

use nativeview_motion::{SpringSpec, SpringState};
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, StoredValue, Task};
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::tables::AriaRole;
use nativeview_ui::parts::{now_ms, sleep_ms};
use nativeview_view::{
    component, use_style_env, AriaProps, Node, OptProp, OptTextProp, Prop, Text, View,
};

#[inline]
fn sanitize_f32(value: f64) -> f32 {
    if value.is_finite() {
        let v = value as f32;
        if v.is_finite() { v } else { 0.0 }
    } else {
        0.0
    }
}

/// Formats an interpolated ticker value with `decimals` fractional digits, normalizing non-finite
/// values and negative zero (`-0` / `-0.00`) to `0` without truncating small non-zero values at
/// high precision.
#[must_use]
pub fn format_ticker_value(value: f64, decimals: usize) -> String {
    let finite = if value.is_finite() { value } else { 0.0 };
    let formatted = format!("{:.*}", decimals, finite);
    if let Some(rest) = formatted.strip_prefix('-')
        && rest.bytes().all(|b| b == b'0' || b == b'.')
    {
        rest.to_owned()
    } else {
        formatted
    }
}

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
    /// Creates a settled spring initialized at `initial` (sanitizing non-finite inputs to `0.0`).
    #[must_use]
    pub fn new(initial: f64, spec: SpringSpec) -> Self {
        Self {
            spec,
            state: SpringState::settled(sanitize_f32(initial)),
        }
    }

    /// Retargets the spring mid-flight while preserving live velocity (sanitizing non-finite
    /// targets or corrupted state to `0.0`).
    pub fn retarget(&mut self, target: f64) {
        if !self.state.value.is_finite() || !self.state.velocity.is_finite() {
            self.state = SpringState::settled(0.0);
        }
        self.state.retarget(sanitize_f32(target));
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

/// Spring-driven numeric counter that respects `prefers-reduced-motion`, uses `tabular-nums`, and
/// exposes only the settled target value to assistive technology (avoiding 60 Hz live-region
/// stutter).
///
/// When `tick_dt_s` is `None`, target updates reuse an active spring timer loop (spawning only
/// when idle) via [`nativeview_ui::parts::sleep_ms`], falling back to immediate snap on runtimes
/// without an active async executor or when `reduced_motion` is enabled.
#[component]
pub fn NumberTicker(
    target: Prop<f64>,
    #[prop(default = 0usize)] decimals: Prop<usize>,
    #[prop(default = SpringSpec::snappy())] spring: SpringSpec,
    #[prop(optional)] tick_dt_s: Option<LocalSignal<f32>>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] test_id: OptTextProp,
) -> impl View {
    let target = target.into_copy();
    let decimals = decimals.into_copy();
    let class = class.into_copy();
    let nv_style = nv_style.into_copy();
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
            // Reuse any active spring loop so rapid mid-flight retargets never stall or reallocate.
            let already_running = anim_task.try_with(Option::is_some).unwrap_or(false);
            if !already_running {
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
        .test_id(test_id)
        .data_slot("number-ticker")
        .aria(
            AriaProps::new()
                .role(AriaRole::Text)
                .label(move || format_ticker_value(target.get(), decimals.get())),
        )
        .class(tw!("flex-row items-center"))
        .child(
            Text(move || format_ticker_value(controller.value(), decimals.get()))
                .aria(AriaProps::new().hidden(true))
                .class(move || tw!("text-2xl font-bold text-foreground").merge(class.get()))
                .style(move || {
                    TypedStyle::new()
                        .tabular_nums()
                        .merge_opt(nv_style.get().as_ref())
                }),
        )
}
