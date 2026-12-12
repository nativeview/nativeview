//! Curated 120 Hz motion and visual-effects registry pack (`number-ticker`, `animated-tabs-pill`,
//! `marquee`, `bento-grid`, `shimmer-button`, `spotlight-card`) built on `nativeview-motion` and
//! `TypedStyle`.

pub(crate) const NUMBER_TICKER_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: spring-driven numeric counter (`number-ticker`).

use nativeview_motion::{SpringSpec, SpringState};
use nativeview_reactive::{create_effect, untrack, LocalSignal};
use nativeview_style::tw;
use nativeview_view::{component, use_style_env, Node, Prop, Text, View};

/// Analytical damped harmonic oscillator state backing [`NumberTicker`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NumberTickerSpring {
    pub spec: SpringSpec,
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
    pub fn set_target(&self, target: f64) {
        let mut next = untrack(|| self.spring.get());
        next.retarget(target);
        self.spring.set(next);
    }

    /// Advances the spring by `dt_s` seconds, returning `true` when settled.
    pub fn tick(&self, dt_s: f32, reduced_motion: bool) -> bool {
        let mut next = untrack(|| self.spring.get());
        let settled = next.step(dt_s, reduced_motion);
        self.spring.set(next);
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

    create_effect(move || {
        let next_target = target.get();
        let reduced = use_style_env().reduced_motion;
        controller.set_target(next_target);
        if reduced || tick_dt_s.is_none() {
            controller.tick(spring.settle_duration_s(), reduced);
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
"#;

pub(crate) const ANIMATED_TABS_PILL_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: sliding-pill tabs (`animated-tabs-pill`).
//! Composes copy-in `tabs` with `nativeview_motion::SpringSpec`.

use nativeview_abi::Dimension;
use nativeview_motion::SpringSpec;
use nativeview_reactive::{Callback, LocalSignal};
use nativeview_style::{tw, SemanticColor, TypedStyle};
use nativeview_tables::tables::PointerEvents;
use nativeview_view::{component, AnyView, ChildrenFn, Node, Text, View};

use super::super::tabs::{Tabs, TabsContent, TabsList, TabsTrigger};

/// Spring preset driving the active pill transition.
#[must_use]
pub const fn tabs_pill_spring() -> SpringSpec {
    SpringSpec::snappy()
}

#[component]
pub fn AnimatedTabsPill(
    default_value: String,
    triggers: Vec<(String, String)>,
    panels: Vec<(String, ChildrenFn)>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
) -> impl View {
    let active = LocalSignal::new(default_value.clone());
    let trigger_values: Vec<String> = triggers.iter().map(|(v, _)| v.clone()).collect();
    let count = trigger_values.len().max(1);
    let slot_pct = 100.0 / (count as f32);
    let pill_spring = tabs_pill_spring();

    let pill = Node::new()
        .data_slot("animated-tabs-pill-indicator")
        .style(move || {
            let cur = active.get();
            let idx = trigger_values
                .iter()
                .position(|v| *v == cur)
                .unwrap_or(0);
            let left_pct = (idx as f32) * slot_pct;
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(4.0)
                .inset_bottom_px(4.0)
                .inset_left(Dimension::Percent(left_pct))
                .width_pct(slot_pct)
                .radius(6.0)
                .bg_semantic(SemanticColor::Background)
                .pointer_events(PointerEvents::None)
                .transition_all()
                .duration_ms((pill_spring.settle_duration_s() * 1000.0).round() as u32)
                .spring_snappy()
        });

    let mut list_inner = Node::new()
        .data_slot("animated-tabs-pill-list")
        .class(tw!("relative flex-row items-center w-full rounded-lg bg-muted p-1"))
        .child(pill);
    for (val, label) in triggers {
        list_inner = list_inner.child(
            TabsTrigger::builder()
                .value(val)
                .class(tw!("relative z-10 flex-1 items-center justify-center rounded-sm px-3 py-1.5 text-sm font-medium"))
                .children(AnyView::new(Text(label)))
                .build(),
        );
    }

    let mut body = Node::new()
        .class(tw!("flex-col gap-3 w-full"))
        .child(
            TabsList::builder()
                .class(tw!("w-full p-0 bg-transparent"))
                .children(AnyView::new(list_inner))
                .build(),
        );
    for (val, panel) in panels {
        body = body.child(
            TabsContent::builder()
                .value(val)
                .children(panel)
                .build(),
        );
    }

    Tabs::builder()
        .value(move || Some(active.get()))
        .default_value(default_value)
        .on_value_change(Callback::new(move |next: String| {
            active.set(next.clone());
            if let Some(cb) = on_value_change {
                let _ = cb.try_call(next);
            }
        }))
        .children(AnyView::new(body))
        .build()
}
"#;

pub(crate) const MARQUEE_EFFECT: &str = r#"//! Copy-in 120 Hz motion effect: continuous horizontal marquee strip (`marquee`).

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{create_effect, LocalSignal};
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
        if reduced_motion || self.paused.get() || !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        let next = (self.offset_px.get() + self.speed_px_per_sec * dt_s) % self.loop_width_px;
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
            if use_style_env().reduced_motion {
                TypedStyle::new().translate_x(0.0)
            } else {
                let offset = controller.offset_px();
                let st = TypedStyle::new().translate_x(-offset);
                if controller.is_paused() {
                    st.transition_none()
                } else {
                    st.transition_transform().ease_linear().duration_ms(16)
                }
            }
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
"#;

pub(crate) const BENTO_GRID_EFFECT: &str = r#"//! Copy-in visual effect: asymmetric multi-column CSS Grid Bento layout (`bento-grid`).
//! Composes copy-in `card`.

use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::layout_ext::GridTrack;
use nativeview_view::{component, AnyView, Node, Text, View};

use super::super::card::{Card, CardContent, CardDescription, CardHeader, CardTitle};

#[component]
pub fn BentoGrid(
    #[prop(default = 3)] columns: u16,
    #[prop(default = 16.0)] gap: f32,
    #[prop(default)] class: StyleSpec,
    tiles: Vec<AnyView>,
) -> impl View {
    let cols = columns.max(1);
    let mut grid = Node::new()
        .data_slot("bento-grid")
        .class(tw!("w-full").merge(class))
        .style(
            TypedStyle::new()
                .display_grid()
                .grid_cols(vec![GridTrack::repeat_minmax_zero_fr(cols)])
                .column_gap(gap)
                .row_gap(gap),
        );
    for tile in tiles {
        grid = grid.child(tile);
    }
    grid
}

#[component]
pub fn BentoTile(
    title: String,
    description: String,
    #[prop(default = 1)] col_span: u16,
    #[prop(default = 1)] row_span: u16,
    #[prop(default)] class: StyleSpec,
    #[prop(optional)] body: Option<AnyView>,
) -> impl View {
    let mut inner = Node::new()
        .class(tw!("flex-col gap-3 h-full"))
        .child(
            CardHeader::builder()
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("flex-col gap-1"))
                        .child(CardTitle::builder().children(AnyView::new(Text(title))).build())
                        .child(
                            CardDescription::builder()
                                .children(AnyView::new(Text(description)))
                                .build(),
                        ),
                ))
                .build(),
        );
    if let Some(content) = body {
        inner = inner.child(CardContent::builder().children(content).build());
    }

    Node::new()
        .data_slot("bento-tile")
        .class(tw!("min-w-0 h-full").merge(class))
        .style(
            TypedStyle::new()
                .grid_column_span(col_span.max(1))
                .grid_row_span(row_span.max(1)),
        )
        .child(
            Card::builder()
                .class(tw!("h-full w-full"))
                .children(AnyView::new(inner))
                .build(),
        )
}
"#;

pub(crate) const SHIMMER_BUTTON_EFFECT: &str = r#"//! Copy-in visual effect: high-contrast CTA shimmer button (`shimmer-button`).
//! Composes copy-in `button` with an animated linear-gradient shimmer highlight overlay.

use nativeview_abi::ColorRgba;
use nativeview_reactive::Callback;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::PointerEvents;
use nativeview_view::{component, use_style_env, AnyView, Node, View};

use super::super::button::Button;

#[component]
pub fn ShimmerButton(
    #[prop(default = 115.0)] shimmer_angle_deg: f32,
    #[prop(default)] class: StyleSpec,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
    children: AnyView,
) -> impl View {
    let shimmer_overlay = Node::new()
        .data_slot("shimmer-highlight")
        .style(move || {
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .pointer_events(PointerEvents::None)
                .linear_gradient(
                    shimmer_angle_deg,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgba(255, 255, 255, 0)),
                        GradientStop::new(0.5, ColorRgba::rgba(255, 255, 255, 64)),
                        GradientStop::new(1.0, ColorRgba::rgba(255, 255, 255, 0)),
                    ],
                );
            if use_style_env().reduced_motion {
                base.animate_none()
            } else {
                base.animate_pulse()
            }
        });

    let content = Node::new()
        .data_slot("shimmer-content")
        .class(tw!("relative flex-row items-center justify-center gap-2"))
        .child(shimmer_overlay)
        .child(
            Node::new()
                .class(tw!("relative z-10 flex-row items-center justify-center gap-2"))
                .child(children),
        );

    let mut btn = Button::builder()
        .class(
            tw!("relative overflow-hidden rounded-lg bg-primary text-primary-foreground px-5 py-2 font-semibold")
                .merge(class),
        )
        .children(AnyView::new(content));
    if let Some(cb) = on_press {
        btn = btn.on_press(cb);
    }
    btn.build()
}
"#;

pub(crate) const SPOTLIGHT_CARD_EFFECT: &str = r#"//! Copy-in visual effect: pointer-tracked spotlight card (`spotlight-card`).
//! Composes copy-in `card` with a reactive radial-gradient highlight following pointer coordinates.

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, StyleSpec, TypedStyle};
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::PointerEvents;
use nativeview_view::{component, AnyView, Node, View};

use super::super::card::Card;

#[component]
pub fn SpotlightCard(
    #[prop(default = ColorRgba::rgba(99, 102, 241, 48))] spotlight_color: ColorRgba,
    #[prop(default = 0.75)] spotlight_radius: f32,
    #[prop(default)] class: StyleSpec,
    children: AnyView,
) -> impl View {
    let hovered = LocalSignal::new(false);
    let pointer_x = LocalSignal::new(0.5f32);
    let pointer_y = LocalSignal::new(0.5f32);
    let box_size = LocalSignal::new((320.0f32, 200.0f32));

    let glow = Node::new()
        .data_slot("spotlight-glow")
        .style(move || {
            let active = hovered.get();
            let cx = pointer_x.get();
            let cy = pointer_y.get();
            let base = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .inset_right_px(0.0)
                .pointer_events(PointerEvents::None)
                .transition_opacity()
                .duration_ms(180);
            if active {
                base.opacity(1.0).radial_gradient(
                    cx,
                    cy,
                    spotlight_radius,
                    vec![
                        GradientStop::new(0.0, spotlight_color),
                        GradientStop::new(1.0, ColorRgba::TRANSPARENT),
                    ],
                )
            } else {
                base.opacity(0.0)
            }
        });

    Node::new()
        .data_slot("spotlight-card")
        .on_resize(move |cx| {
            let w = cx.event().width();
            let h = cx.event().height();
            if w > 0.0 && h > 0.0 {
                box_size.set((w, h));
            }
        })
        .on_pointer(InteractionEvent::PointerEnter, move |_| hovered.set(true))
        .on_pointer(InteractionEvent::PointerLeave, move |_| hovered.set(false))
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let (w, h) = box_size.get();
            let nx = (cx.event().x() / w.max(1.0)).clamp(0.0, 1.0);
            let ny = (cx.event().y() / h.max(1.0)).clamp(0.0, 1.0);
            pointer_x.set(nx);
            pointer_y.set(ny);
            hovered.set(true);
        })
        .child(
            Card::builder()
                .class(
                    tw!("relative overflow-hidden rounded-lg border border-border bg-surface p-5")
                        .merge(class),
                )
                .children(AnyView::new(
                    Node::new()
                        .class(tw!("relative"))
                        .child(glow)
                        .child(Node::new().class(tw!("relative z-10")).child(children)),
                ))
                .build(),
        )
}
"#;
