//! Copy-in 120 Hz motion effect: continuous horizontal marquee strip (`marquee`).

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, untrack, LocalSignal};
use nativeview_style::{tw, TypedStyle};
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
    pub fn advance(&self, dt_s: f32, reduced_motion: bool) {
        if reduced_motion || !dt_s.is_finite() || dt_s <= 0.0 || untrack(|| self.paused.get()) {
            return;
        }
        let next = (untrack(|| self.offset_px.get()) + self.speed_px_per_sec * dt_s)
            % self.loop_width_px;
        self.offset_px.set(next);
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
                controller.set_paused(true);
            })
            .on_pointer(InteractionEvent::PointerLeave, move |_| {
                controller.set_paused(false);
            });
    }
    root.child(track)
}
