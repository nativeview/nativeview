//! `MotionValue` card of the Motion showcase: a puck whose translation drives a derived scale and
//! tint, a spring follower trailing it, and buttons composing `with_spring`, `with_sequence`,
//! `with_repeat`, and `with_decay`. Animating never re-renders the component.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::value::{
    use_derived_color, use_derived_scalar, use_motion_value, use_spring, with_decay, with_repeat,
    with_sequence, with_spring, with_timing, ColorMapping, Extrapolation, Repeat, ScalarMapping,
};
use nativeview_motion::{DecaySpec, EasingCurve, NodeMotionExt, SpringSpec};
use nativeview_style::TypedStyle;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, View};

/// Horizontal travel of the puck from the track center, in logical px.
pub const TRAVEL: f32 = 120.0;
const PUCK: f32 = 44.0;

fn track() -> TypedStyle {
    TypedStyle::row()
        .align(FlexAlign::Center)
        .justify(FlexJustify::Center)
        .width_px(2.0 * TRAVEL + PUCK + 16.0)
        .height_px(PUCK + 8.0)
}

/// Zero-rerender motion value demo card.
#[component]
pub fn MotionValuesCard() -> impl View {
    let x = use_motion_value(0.0);
    let scale = use_derived_scalar(
        x,
        ScalarMapping::interpolate(&[-TRAVEL, 0.0, TRAVEL], &[0.75, 1.0, 0.75], Extrapolation::Clamp),
    );
    let tint = use_derived_color(
        x,
        ColorMapping::interpolate(
            &[-TRAVEL, 0.0, TRAVEL],
            &[ColorRgba::rgb(244, 63, 94), ColorRgba::rgb(37, 99, 235), ColorRgba::rgb(16, 185, 129)],
            Extrapolation::Clamp,
        ),
    );
    let follower = use_spring(x, SpringSpec::gentle());

    let toward = move || if x.get() > 0.0 { -TRAVEL } else { TRAVEL };
    let spring = move |()| x.animate(with_spring(toward(), SpringSpec::bouncy()));
    let shake = move |()| {
        let at = x.get();
        x.animate(with_sequence([
            with_timing(at + 24.0, 60, EasingCurve::EaseOut),
            with_timing(at - 24.0, 120, EasingCurve::EaseInOut),
            with_spring(at, SpringSpec::snappy()),
        ]));
    };
    let bounce = move |()| {
        x.animate(with_repeat(with_timing(toward(), 700, EasingCurve::EaseInOut), Repeat::Infinite, true));
    };
    let fling = move |()| {
        x.animate(with_decay(DecaySpec::apple(), toward() * 6.0).clamp(-TRAVEL, TRAVEL));
    };
    let stop = move |()| x.cancel();

    view! {
        Node(
            test_id: "motion-values-card",
            style: move || {
                let theme = use_theme();
                TypedStyle::col()
                    .align(FlexAlign::Center)
                    .width_px(688.0)
                    .padding(12.0)
                    .gap(6.0)
                    .radius(10.0)
                    .border(1.0, theme.border.default)
                    .bg(theme.surface.sunken)
            },
        ) {
            Node(style: track()) {
                Node(
                    test_id: "mv-puck",
                    style: TypedStyle::new().width_px(PUCK).height_px(PUCK).radius(PUCK / 2.0),
                    motion_x: x,
                    motion_scale: scale,
                    motion_bg: tint,
                ) {}
            }
            Node(style: track()) {
                Node(
                    test_id: "mv-follower",
                    style: TypedStyle::new().width_px(20.0).height_px(20.0).radius(10.0).bg(ColorRgba::rgb(148, 163, 184)),
                    motion_x: follower,
                ) {}
            }
            Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                Button(test_id: "mv-spring", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: spring) {
                    Text("Spring")
                }
                Button(test_id: "mv-shake", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: shake) {
                    Text("Shake")
                }
                Button(test_id: "mv-bounce", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: bounce) {
                    Text("Loop")
                }
                Button(test_id: "mv-fling", size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_press: fling) {
                    Text("Fling")
                }
                Button(test_id: "mv-stop", size: ButtonSize::Sm, variant: ButtonVariant::Outline, on_press: stop) {
                    Text("Stop")
                }
            }
        }
    }
}
