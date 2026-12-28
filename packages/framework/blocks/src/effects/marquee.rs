//! Copy-in motion effect: measured dual-track continuous horizontal marquee strip (`marquee`).

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, on_cleanup, untrack, LocalSignal, StoredValue, Task};
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::PointerEvents;
use nativeview_tables::LayoutDirection;
use nativeview_ui::parts::{now_ms, sleep_ms, use_is_rtl, InteractionProps};
use nativeview_view::{
    component, use_node_rect, use_node_ref, use_style_env, AriaProps, ChildrenFn, Node, OptProp,
    Prop, Show, View,
};

/// Reactive controller driving horizontal marquee scroll phase, live measured track width,
/// and hover-pause state with zero steady-state allocations.
#[derive(Clone, Copy)]
pub struct MarqueeController {
    offset_px: LocalSignal<f32>,
    paused: LocalSignal<bool>,
    measured_width_px: LocalSignal<f32>,
    speed_px_per_sec: f32,
}

impl MarqueeController {
    /// Creates a new marquee controller with positive speed in logical pixels per second.
    #[must_use]
    pub fn new(speed_px_per_sec: f32) -> Self {
        Self {
            offset_px: LocalSignal::new(0.0),
            paused: LocalSignal::new(false),
            measured_width_px: LocalSignal::new(0.0),
            speed_px_per_sec: if speed_px_per_sec.is_finite() && speed_px_per_sec > 0.0 {
                speed_px_per_sec
            } else {
                48.0
            },
        }
    }

    /// Updates the measured single-track stride (`content + seam gap`) in logical pixels.
    ///
    /// Wraps any existing offset modulo the new width so dynamic content or viewport resizes
    /// never cause a sudden seam jump.
    pub fn set_measured_width(&self, width_px: f32) {
        if !width_px.is_finite() || width_px <= 1.0 {
            return;
        }
        let prev = self.measured_width_px.try_with_untracked(|w| *w).unwrap_or(0.0);
        if (prev - width_px).abs() <= 0.25 {
            return;
        }
        let _ = self.measured_width_px.try_set(width_px);
        if let Ok(cur) = self.offset_px.try_with_untracked(|v| *v)
            && cur >= width_px
        {
            let _ = self.offset_px.try_set(cur.rem_euclid(width_px));
        }
    }

    /// Returns the last measured track stride in logical pixels (`0.0` before first layout).
    #[must_use]
    pub fn measured_width_px(&self) -> f32 {
        self.measured_width_px.get()
    }

    /// Advances the horizontal track offset by `dt_s` seconds unless paused or reduced-motion.
    ///
    /// Resets `offset_px` back to `0.0` whenever `reduced_motion` is active. Uses untracked reads
    /// so caller-driven effects subscribing to an external tick signal do not subscribe to
    /// `offset_px` / `paused` / `measured_width_px` and re-trigger on write.
    pub fn advance(&self, dt_s: f32, reduced_motion: bool) {
        if reduced_motion {
            if self.offset_px.try_with_untracked(|v| *v != 0.0).unwrap_or(false) {
                let _ = self.offset_px.try_set(0.0);
            }
            return;
        }
        if !dt_s.is_finite() || dt_s <= 0.0 {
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
        let span = self.measured_width_px.try_with_untracked(|w| *w).unwrap_or(0.0);
        let raw = cur + self.speed_px_per_sec * dt_s;
        let next = if span > 1.0 { raw.rem_euclid(span) } else { raw };
        let _ = self.offset_px.try_set(next);
    }

    /// Computes the pixel-seamless `translateX` for the dual-track strip across LTR/RTL and
    /// forward/reverse directions, returning `0.0` under `reduced_motion` (and parking reverse
    /// mode at `0.0` until the primary track has measured so the strip never snaps on first layout).
    #[must_use]
    pub fn translate_x(&self, is_rtl: bool, reverse: bool, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return 0.0;
        }
        let span = self.measured_width_px.get();
        let raw = self.offset_px.get();
        let offset = if span > 1.0 { raw.rem_euclid(span) } else { raw };
        match (is_rtl, reverse) {
            (false, false) => -offset,
            (false, true) => {
                if span > 1.0 {
                    offset - span
                } else {
                    0.0
                }
            }
            (true, false) => offset,
            (true, true) => {
                if span > 1.0 {
                    span - offset
                } else {
                    0.0
                }
            }
        }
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

/// Measured dual-track continuous horizontal marquee strip with RTL, reverse direction,
/// pause-on-hover, and reduced-motion support.
///
/// `children` are visually duplicated into a second non-interactive clone track
/// (`data-slot="marquee-track-clone"`, marked `aria-hidden`, `inert`, and `pointer-events: none`)
/// alongside the live-measured primary track (`data-slot="marquee-track"`) so wraparound is
/// pixel-seamless at any content width without hardcoding a loop span or creating duplicate focus
/// stops or click targets. Under `reduced_motion`, the timer loop stops, `offset_px` resets to
/// `0.0`, and the clone track is unmounted.
#[component]
pub fn Marquee(
    #[prop(default = true)] pause_on_hover: bool,
    #[prop(default = 48.0)] speed_px_per_sec: f32,
    #[prop(default = 16.0)] gap_px: f32,
    #[prop(default = false)] reverse: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(optional)] tick_dt_s: Option<LocalSignal<f32>>,
    children: ChildrenFn,
) -> impl View {
    let controller = MarqueeController::new(speed_px_per_sec);
    let reverse_copy = reverse.into_copy();
    let direction_copy = direction.into_copy();
    let gap = if gap_px.is_finite() && gap_px >= 0.0 {
        gap_px
    } else {
        16.0
    };

    let track_ref = use_node_ref();
    let track_rect = use_node_rect(track_ref);
    create_effect(move || {
        if let Some(rect) = track_rect.get() {
            controller.set_measured_width(rect.width);
        }
    });

    let reduced_sig = LocalSignal::new(untrack(|| use_style_env().reduced_motion));
    create_effect(move || {
        let reduced = use_style_env().reduced_motion;
        if untrack(|| reduced_sig.get()) != reduced {
            let _ = reduced_sig.try_set(reduced);
        }
        if reduced {
            controller.reset();
        }
    });

    if let Some(dt_sig) = tick_dt_s {
        create_effect(move || {
            let dt = dt_sig.get();
            let reduced = reduced_sig.try_with_untracked(|r| *r).unwrap_or(false);
            controller.advance(dt, reduced);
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
                    let reduced = reduced_sig.try_with_untracked(|r| *r).unwrap_or(true);
                    controller.advance(dt_s, reduced);
                }
                let _ = task_slot.try_write(|slot| slot.take());
            });
            let _ = task_slot.try_write(|slot| *slot = task);
        });
    }

    let track_style = move || {
        let is_rtl = use_is_rtl(direction_copy.get());
        let s = TypedStyle::new().gap(gap);
        if is_rtl {
            s.padding_left(gap)
        } else {
            s.padding_right(gap)
        }
    };

    let primary_track = Node::new()
        .node_ref(track_ref)
        .data_slot("marquee-track")
        .class(tw!("flex-row items-center shrink-0"))
        .style(track_style)
        .child(children.call());

    let clone_children = children.clone();
    let clone_track = Show::new(
        move || !use_style_env().reduced_motion,
        move || {
            Node::new()
                .data_slot("marquee-track-clone")
                .aria(AriaProps::new().hidden(true))
                .with(InteractionProps::new().inert(true))
                .class(tw!("flex-row items-center shrink-0"))
                .style(move || track_style().pointer_events(PointerEvents::None))
                .child(clone_children.call())
        },
    );

    let strip = Node::new()
        .data_slot("marquee-strip")
        .class(tw!("flex-row items-center shrink-0"))
        .style(move || {
            let reduced = use_style_env().reduced_motion;
            let is_rtl = use_is_rtl(direction_copy.get());
            let tx = controller.translate_x(is_rtl, reverse_copy.get(), reduced);
            TypedStyle::new().translate_x(tx)
        })
        .child(primary_track)
        .child(clone_track);

    let mut root = Node::new()
        .data_slot("marquee")
        .class(tw!(
            "flex-row w-full overflow-hidden rounded-lg border border-border bg-surface p-3"
        ))
        .style(move || {
            let mut s = TypedStyle::new();
            if let Some(dir) = direction_copy.get() {
                s = s.direction(dir);
            }
            s
        });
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
    root.child(strip)
}
