//! Copy-in motion effect: continuous horizontal marquee strip (`marquee`).

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, StoredValue, Task};
use nativeview_style::{tw, TypedStyle};
use nativeview_ui::parts::{now_ms, sleep_ms};
use nativeview_view::{component, use_style_env, AnyView, Node, View};

/// Reactive controller driving horizontal marquee scroll phase and hover-pause state.
#[derive(Clone, Copy)]
pub struct MarqueeController {
    offset_px: LocalSignal<f32>,
    paused: LocalSignal<bool>,
    speed_px_per_sec: f32,
    loop_width_px: f32,
}

impl MarqueeController {
    /// Creates a new marquee controller with positive speed (px/s) and loop span (px).
    #[must_use]
    pub fn new(speed_px_per_sec: f32, loop_width_px: f32) -> Self {
        Self {
            offset_px: LocalSignal::new(0.0),
            paused: LocalSignal::new(false),
            speed_px_per_sec: if speed_px_per_sec.is_finite() && speed_px_per_sec > 0.0 {
                speed_px_per_sec
            } else {
                48.0
            },
            loop_width_px: if loop_width_px.is_finite() && loop_width_px > 1.0 {
                loop_width_px
            } else {
                600.0
            },
        }
    }

    /// Advances the horizontal track offset by `dt_s` seconds unless paused or reduced-motion.
    ///
    /// Uses untracked reads so caller-driven effects subscribing to an external tick signal do
    /// not subscribe to `offset_px` / `paused` and re-trigger on every write.
    pub fn advance(&self, dt_s: f32, reduced_motion: bool) {
        if reduced_motion || !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        let Ok(paused) = self.paused.try_with_untracked(|p| *p) else {
            return;
        };
        if paused {
            return;
        }
        let Ok(cur) = self.offset_px.try_with_untracked(|v| *v) else {
            return;
        };
        let next = (cur + self.speed_px_per_sec * dt_s) % self.loop_width_px;
        let _ = self.offset_px.try_set(next);
    }

    /// Returns `true` while the controller's reactive signals remain alive.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.offset_px.try_with_untracked(|_| ()).is_ok()
    }

    /// Pauses or resumes continuous track motion.
    pub fn set_paused(&self, paused: bool) {
        self.paused.set(paused);
    }

    /// Returns `true` while marquee motion is paused.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.paused.get()
    }

    /// Returns the current horizontal translation offset in logical pixels.
    #[must_use]
    pub fn offset_px(&self) -> f32 {
        self.offset_px.get()
    }

    /// Resets the track back to `0.0`.
    pub fn reset(&self) {
        self.offset_px.set(0.0);
    }
}

/// Continuous horizontal marquee strip with pause-on-hover and reduced-motion support.
///
/// When `tick_dt_s` is `None`, spawns a self-cancelling reactive timer loop backed by
/// [`nativeview_ui::parts::sleep_ms`] while active and cancels it completely while paused or
/// under `reduced_motion` so idle marquees do not wake the runtime.
#[component]
pub fn Marquee(
    #[prop(default = true)] pause_on_hover: bool,
    #[prop(default = 48.0)] speed_px_per_sec: f32,
    #[prop(default = 600.0)] loop_width_px: f32,
    #[prop(optional)] tick_dt_s: Option<LocalSignal<f32>>,
    items: Vec<AnyView>,
) -> impl View {
    let controller = MarqueeController::new(speed_px_per_sec, loop_width_px);

    if let Some(dt_sig) = tick_dt_s {
        create_effect(move || {
            let dt = dt_sig.get();
            controller.advance(dt, use_style_env().reduced_motion);
        });
    } else {
        let task_slot: StoredValue<Option<Task>> = StoredValue::new(None);
        on_cleanup(move || {
            let _ = task_slot.try_write(|slot| {
                if let Some(t) = slot.take() {
                    t.cancel();
                }
            });
        });
        create_effect(move || {
            let idle = controller.is_paused() || use_style_env().reduced_motion;
            if idle {
                let _ = task_slot.try_write(|slot| {
                    if let Some(t) = slot.take() {
                        t.cancel();
                    }
                });
                return;
            }
            let already_running = task_slot
                .try_with(|slot| slot.is_some())
                .unwrap_or(false);
            if already_running {
                return;
            }
            let task = nativeview_reactive::spawn(async move {
                let mut last_ms = now_ms();
                loop {
                    sleep_ms(16).await;
                    if !controller.is_alive() {
                        break;
                    }
                    let now = now_ms();
                    let dt_s = ((now - last_ms) / 1000.0).clamp(0.001, 0.1) as f32;
                    last_ms = now;
                    controller.advance(dt_s, false);
                }
                let _ = task_slot.try_write(|slot| slot.take());
            });
            let _ = task_slot.try_write(|slot| *slot = task);
        });
    }

    let mut track = Node::new()
        .data_slot("marquee-track")
        .class(tw!("flex-row items-center gap-4 shrink-0"))
        .style(move || {
            let offset = if use_style_env().reduced_motion {
                0.0
            } else {
                controller.offset_px()
            };
            TypedStyle::new().translate_x(-offset)
        });
    for item in items {
        track = track.child(item);
    }

    let mut root = Node::new()
        .data_slot("marquee")
        .class(tw!("flex-row w-full overflow-hidden rounded-lg border border-border bg-surface p-3"));
    if pause_on_hover {
        root = root
            .on_pointer(InteractionEvent::PointerEnter, move |_| {
                if !untrack(|| controller.is_paused()) {
                    controller.set_paused(true);
                }
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                if untrack(|| controller.is_paused()) {
                    controller.set_paused(false);
                }
            });
    }
    root.child(track)
}
