//! Gesture and choreography card of the Motion showcase:
//!
//! - a knob dragged along a track (`.drag_with(..)`): rubber-band resistance past the ends,
//!   momentum projected onto three detents on release, and a tint derived from its position;
//! - six bars choreographed by one [`Timeline`]: a staggered rise, a pause, and a staggered
//!   settle from the last bar, started by Play and stopped where they are by Stop.
//!
//! Neither animation re-renders the component.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::value::{
    use_derived_color, use_motion_value, with_spring, with_timing, ColorMapping, Extrapolation, MotionValue,
};
use nativeview_motion::{
    DecaySpec, DragAxis, DragConfig, DragController, EasingCurve, NodeMotionExt, RubberBandSpec, SpringSpec,
    StaggerFrom, Timeline,
};
use nativeview_style::TypedStyle;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, AriaProps, View};

use crate::card_style;

/// Knob detents (translation from the track start), in logical px.
pub const DETENTS: [f32; 3] = [0.0, 120.0, 240.0];
/// Side of the knob, in logical px.
pub const KNOB: f32 = 40.0;
/// Number of choreographed bars.
pub const BARS: usize = 6;
/// Resting `scale_y` of a bar.
pub const BAR_REST: f32 = 0.25;
const BAR_HEIGHT: f32 = 64.0;

/// The knob's drag behavior: horizontal, bounded to the detent range with Apple rubber banding,
/// and settling on the detent nearest the momentum-projected release point.
#[must_use]
pub fn knob_drag() -> DragConfig {
    DragConfig::new()
        .axis(DragAxis::X)
        .bounds_x(DETENTS[0], DETENTS[2])
        .elastic(Some(RubberBandSpec::apple()))
        .momentum(Some(DecaySpec::apple()))
        .snap_points_x(DETENTS)
        .spring(SpringSpec::snappy())
}

/// The bars' choreography: a staggered spring rise, a short pause, and a staggered eased settle
/// starting from the last bar.
#[must_use]
pub fn bars_timeline(bars: &[MotionValue<f32>]) -> Timeline {
    Timeline::new()
        .stagger_to(bars, 70, StaggerFrom::First, |i| with_spring(0.55 + 0.09 * i as f32, SpringSpec::bouncy()))
        .wait(180)
        .stagger_to(bars, 50, StaggerFrom::Last, |_| with_timing(BAR_REST, 360, EasingCurve::EaseInOut))
}

/// Drag + timeline demo card.
#[component]
pub fn DragTimelineCard() -> impl View {
    let x = use_motion_value(0.0);
    let y = use_motion_value(0.0);
    let tint = use_derived_color(
        x,
        ColorMapping::interpolate(
            &DETENTS,
            &[ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(234, 179, 8), ColorRgba::rgb(16, 185, 129)],
            Extrapolation::Clamp,
        ),
    );
    let bars: Vec<MotionValue<f32>> = (0..BARS).map(|_| use_motion_value(BAR_REST)).collect();
    let timeline = bars_timeline(&bars);
    let stop_timeline = timeline.clone();

    let detent_marks: Vec<AnyView> = DETENTS
        .into_iter()
        .map(|d| {
            AnyView::new(view! {
                Node(style: move || {
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(d + KNOB / 2.0 - 1.0)
                        .inset_top_px(KNOB / 2.0 - 6.0)
                        .width_px(2.0)
                        .height_px(12.0)
                        .bg(use_theme().border.default)
                }) {}
            })
        })
        .collect();
    let bar_views: Vec<AnyView> = bars
        .iter()
        .enumerate()
        .map(|(i, &value)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("tl-bar-{i}"),
                    style: TypedStyle::new().width_px(18.0).height_px(BAR_HEIGHT).radius(4.0).bg(ColorRgba::rgb(168, 85, 247)),
                    motion_scale_y: value,
                ) {}
            })
        })
        .collect();

    view! {
        Node(test_id: "drag-timeline-card", style: move || card_style().gap(10.0)) {
            Node(style: TypedStyle::row().align(FlexAlign::Center).justify(FlexJustify::SpaceBetween).width_pct(100.0)) {
                Node(
                    test_id: "drag-track",
                    style: move || {
                        TypedStyle::row()
                            .position_relative()
                            .align(FlexAlign::Center)
                            .width_px(DETENTS[2] + KNOB)
                            .height_px(KNOB)
                            .radius(KNOB / 2.0)
                            .bg(use_theme().surface.base)
                    },
                ) {
                    {detent_marks}
                    Node(
                        test_id: "drag-knob",
                        aria: AriaProps::new().label("Draggable knob"),
                        // Positioned so it paints above the absolutely positioned detent marks.
                        style: TypedStyle::new().position_relative().width_px(KNOB).height_px(KNOB).radius(KNOB / 2.0),
                        motion_bg: tint,
                        drag_with: DragController::new(knob_drag(), x, y),
                    ) {}
                }
                Node(
                    test_id: "tl-bars",
                    style: TypedStyle::row().align(FlexAlign::Center).gap(8.0).height_px(BAR_HEIGHT + 8.0),
                ) {
                    {bar_views}
                }
            }
            Node(style: TypedStyle::row().align(FlexAlign::Center).justify(FlexJustify::SpaceBetween).width_pct(100.0)) {
                Text(
                    "Drag the knob: it rubber-bands past the ends and settles on a detent.",
                    style: move || TypedStyle::new().color(use_theme().text.secondary).font_size(12.0),
                )
                Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                    Button(
                        test_id: "tl-play",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Primary,
                        on_press: move |()| timeline.play(),
                    ) {
                        Text("Play timeline")
                    }
                    Button(
                        test_id: "tl-stop",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Outline,
                        on_press: move |()| stop_timeline.stop(),
                    ) {
                        Text("Stop")
                    }
                }
            }
        }
    }
}
