//! `@keyframes` + `@starting-style` card of the Motion showcase: the four `tw!("animate-*")`
//! presets, a custom keyframe animation with a reactive pause toggle (`NodeMotionExt::animate`),
//! and a card that enters from its `starting:*` pose every time it is mounted.

use nativeview_abi::{ColorRgba, FlexAlign};
use nativeview_motion::{
    AnimationDirection, AnimationPlayState, AnimationSpec, Animations, EasingCurve, KeyframeStep,
    NodeMotionExt,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::{tw, TypedStyle};
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{use_theme, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, Show, View};

const TILE: f32 = 44.0;

/// The showcase's custom keyframes: a color + radius + rotation cycle, alternating forever.
#[must_use]
pub fn custom_animation() -> AnimationSpec {
    AnimationSpec::new(
        "showcase.wobble",
        1600,
        [
            KeyframeStep::at(0.0).background(ColorRgba::rgb(37, 99, 235)).border_radius(6.0),
            KeyframeStep::at(0.5).background(ColorRgba::rgb(244, 63, 94)).rotate_deg(-12.0).scale(1.1),
            KeyframeStep::at(1.0).background(ColorRgba::rgb(16, 185, 129)).border_radius(22.0).rotate_deg(12.0),
        ],
    )
    .easing(EasingCurve::EaseInOut)
    .direction(AnimationDirection::Alternate)
    .infinite()
}

fn tile(color: ColorRgba) -> TypedStyle {
    TypedStyle::new().width_px(TILE).height_px(TILE).radius(8.0).bg(color)
}

fn labeled(test_id: &'static str, label: &'static str, tile: AnyView) -> AnyView {
    AnyView::new(view! {
        Node(style: TypedStyle::col().align(FlexAlign::Center).gap(6.0).width_px(72.0)) {
            Node(test_id: test_id, style: TypedStyle::row().align(FlexAlign::Center).height_px(TILE + 12.0)) {
                {tile}
            }
            Text(
                label,
                style: move || TypedStyle::new().color(use_theme().text.secondary).font_size(11.0),
            )
        }
    })
}

/// Keyframes and mount-entry demo card.
#[component]
pub fn KeyframesCard() -> impl View {
    let playing = LocalSignal::new(true);
    let paused = LocalSignal::new(false);
    let mounted = LocalSignal::new(false);
    let presets = [
        ("kf-spin", "spin", tw!("animate-spin"), ColorRgba::rgb(37, 99, 235)),
        ("kf-pulse", "pulse", tw!("animate-pulse"), ColorRgba::rgb(16, 185, 129)),
        ("kf-bounce", "bounce", tw!("animate-bounce"), ColorRgba::rgb(234, 179, 8)),
        ("kf-ping", "ping", tw!("animate-ping"), ColorRgba::rgb(244, 63, 94)),
    ]
    .into_iter()
    .map(|(id, label, animate, color)| {
        // `animate-none` stops a preset (Stop keyframes), like `motion-reduce:animate-none`.
        let class = move || if playing.get() { animate.clone() } else { tw!("animate-none") };
        labeled(id, label, AnyView::new(view! { Node(style: tile(color), class: class) {} }))
    })
    .collect::<Vec<_>>();
    let wobble = move || {
        if !playing.get() {
            return Animations::new(Vec::new());
        }
        let state = if paused.get() { AnimationPlayState::Paused } else { AnimationPlayState::Running };
        Animations::from(custom_animation().play_state(state))
    };
    let custom = labeled(
        "kf-custom",
        "custom",
        AnyView::new(view! { Node(style: tile(ColorRgba::rgb(37, 99, 235)), animate: wobble) {} }),
    );

    view! {
        Node(
            test_id: "keyframes-card",
            style: move || {
                let theme = use_theme();
                TypedStyle::row()
                    .align(FlexAlign::Center)
                    .flex_wrap(FlexWrap::Wrap)
                    .gap(10.0)
                    .width_px(688.0)
                    .height_px(140.0)
                    .padding_x(16.0)
                    .radius(10.0)
                    .border(1.0, theme.border.default)
                    .bg(theme.surface.sunken)
            },
        ) {
            {presets}
            {custom}
            Node(style: TypedStyle::col().gap(6.0)) {
                Button(
                    test_id: "kf-toggle-play",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| playing.set(!playing.peek()),
                ) {
                    Text(move || if playing.get() { "Stop keyframes" } else { "Play keyframes" })
                }
                Button(
                    test_id: "kf-toggle-pause",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Secondary,
                    on_press: move |()| paused.set(!paused.peek()),
                ) {
                    Text(move || if paused.get() { "Play custom" } else { "Pause custom" })
                }
                Button(
                    test_id: "kf-mount",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    on_press: move |()| mounted.set(!mounted.peek()),
                ) {
                    Text(move || if mounted.get() { "Unmount card" } else { "Mount card" })
                }
            }
            Node(test_id: "kf-entry-slot", style: TypedStyle::row().align(FlexAlign::Center).width_px(110.0).height_px(72.0)) {
                {Show::new(mounted, move || view! {
                    Node(
                        test_id: "kf-entry-card",
                        style: tile(ColorRgba::rgb(168, 85, 247)).width_px(100.0).height_px(56.0),
                        class: tw!("transition-all duration-300 ease-out starting:opacity-0 starting:scale-75 starting:translate-y-4"),
                    ) {}
                })}
            }
        }
    }
}
