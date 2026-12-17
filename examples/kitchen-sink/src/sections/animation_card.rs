//! Motion section card exercising the animation system on every host: a `Presence` panel with
//! enter / exit presets, a tab bar whose pill is one shared element (`.layout_id`, in place),
//! `animate-spin` / `AnimationSpec::pulse()` keyframes, and a `MotionValue` spring puck next to
//! six bars choreographed by a staggered `Timeline`.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_motion::projection::{layout_id_modifier, LayoutGroup, SharedElementConfig, SharedLayer};
use nativeview_motion::value::{use_motion_value, with_spring, with_timing, MotionValue};
use nativeview_motion::{
    AnimationSpec, Animations, EasingCurve, FadeOut, NodeMotionExt, Presence, PresenceMode,
    SlideInUp, SpringSpec, StaggerFrom, Timeline,
};
use nativeview_reactive::{create_effect, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::AriaRole;
use nativeview_tables::FlexWrap;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant};
use nativeview_view::{component, view, AnyView, AriaProps, Show, View};

use crate::i18n_copy::copy;
use crate::sections::DemoStage;
use crate::shell::AppHandle;

const TABS: [&str; 3] = ["Inbox", "Drafts", "Sent"];
const TAB_W: f32 = 84.0;
const BARS: usize = 6;
const BAR_REST: f32 = 0.25;
const TRAVEL: f32 = 96.0;

fn label_style() -> TypedStyle {
    let theme = use_theme();
    TypedStyle::new()
        .font_size(theme.typography.ui.size)
        .line_height_ratio(theme.typography.ui.line_height)
        .color(theme.text.tertiary)
}

pub(crate) fn row() -> TypedStyle {
    TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).align_items(FlexAlign::Center).gap(10.0)
}

fn tabs(active: LocalSignal<usize>) -> Vec<AnyView> {
    let pill = SharedElementConfig::new().layer(SharedLayer::InPlace);
    TABS.into_iter()
        .enumerate()
        .map(|(i, text)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("ks-anim-tab-{i}"),
                    aria: AriaProps::new().role(AriaRole::Tab).label(text),
                    style: TypedStyle::new()
                        .flex_row()
                        .position_relative()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .width_px(TAB_W)
                        .height_px(30.0),
                    on_press: move |_| active.set(i),
                ) {
                    {Show::new(move || active.get() == i, move || view! {
                        Node(
                            test_id: "ks-anim-tab-pill",
                            style: move || {
                                TypedStyle::new()
                                    .position_absolute()
                                    .inset_top_px(0.0)
                                    .inset_left_px(0.0)
                                    .width_px(TAB_W)
                                    .height_px(30.0)
                                    .radius(15.0)
                                    .bg(use_theme().status.accent.solid)
                            },
                            with: layout_id_modifier("ks-tab-pill", pill),
                        ) {}
                    })}
                    Text(
                        text,
                        style: move || {
                            let theme = use_theme();
                            let is_active = active.get() == i;
                            TypedStyle::new()
                                .position_relative()
                                .z_index(1)
                                .font_size(theme.typography.ui.size)
                                .font_weight(if is_active { 600 } else { 500 })
                                .color(if is_active {
                                    theme.status.accent.on_solid
                                } else {
                                    theme.text.primary
                                })
                        },
                    )
                }
            })
        })
        .collect()
}

fn bars(values: &[MotionValue<f32>]) -> Vec<AnyView> {
    values
        .iter()
        .enumerate()
        .map(|(i, &value)| {
            AnyView::new(view! {
                Node(
                    test_id: format!("ks-anim-bar-{i}"),
                    style: move || TypedStyle::new().width_px(12.0).height_px(48.0).radius(3.0).bg(use_theme().status.accent.solid),
                    motion_scale_y: value,
                ) {}
            })
        })
        .collect()
}

/// Presence, shared element, keyframes, and motion value card of the Motion section.
#[component]
pub fn AnimationCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    LayoutGroup::provide("ks-animation-card");
    let shown = LocalSignal::new(true);
    let tab = LocalSignal::new(0usize);
    let puck = use_motion_value(0.0);
    let bars_elevated = LocalSignal::new(false);
    let heights: Vec<MotionValue<f32>> = (0..BARS).map(|_| use_motion_value(BAR_REST)).collect();
    let timeline = std::rc::Rc::new(
        Timeline::new()
            .stagger_to(&heights, 60, StaggerFrom::First, |i| with_spring(0.5 + 0.1 * i as f32, SpringSpec::bouncy()))
            .wait(160)
            .stagger_to(&heights, 45, StaggerFrom::Last, |_| with_timing(BAR_REST, 320, EasingCurve::EaseInOut)),
    );
    let tab_views = tabs(tab);
    let bar_views = bars(&heights);
    let t = move |s: &'static str| move || copy(s, pseudo());

    let settle_heights = heights.clone();
    let stop_timeline = std::rc::Rc::clone(&timeline);
    create_effect(move || {
        if handle.read_state().reduced_motion {
            stop_timeline.stop();
            puck.cancel();
            for h in &settle_heights {
                h.cancel();
                h.set(BAR_REST);
            }
            bars_elevated.set(false);
        }
    });

    let snap_heights = heights;

    view! {
        DemoStage(
            test_id: "ks-animation-card",
            title: t("Presence, Shared Elements & MotionValues"),
        ) {
            Node(style: row().justify_content(FlexJustify::SpaceBetween)) {
                Text(
                    move || {
                        if handle.read_state().reduced_motion {
                            copy("Reduced Motion ON: continuous spin/pulse stopped; transitions snap cleanly.", pseudo())
                        } else {
                            copy("Presence enter/exit, shared-element tab pill, keyframes, and staggered Timeline.", pseudo())
                        }
                    },
                    style: label_style,
                )
                Badge(
                    label: move || {
                        if handle.read_state().reduced_motion {
                            "Reduced Motion"
                        } else {
                            "nativeview-motion"
                        }
                    },
                    variant: move || {
                        if handle.read_state().reduced_motion {
                            BadgeVariant::Warning
                        } else {
                            BadgeVariant::Accent
                        }
                    },
                )
            }

            Node(style: row()) {
                Button(
                    test_id: "ks-anim-presence-toggle",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| shown.set(!shown.peek()),
                ) {
                    Text(move || copy(if shown.get() { "Hide card" } else { "Show card" }, pseudo()))
                }
                Node(test_id: "ks-anim-presence-slot", style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).width_px(180.0).height_px(48.0)) {
                    {Presence::show(PresenceMode::Sync, shown, move || view! {
                        Node(
                            test_id: "ks-anim-presence-card",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .flex_row()
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center)
                                    .width_px(160.0)
                                    .height_px(40.0)
                                    .radius(10.0)
                                    .bg(theme.status.success.solid)
                            },
                            entering: SlideInUp::by(16.0).opacity(0.0).spring(SpringSpec::bouncy()),
                            exiting: FadeOut::new().duration_ms(260),
                        ) {
                            Text(
                                move || copy("Entered with SlideInUp", pseudo()),
                                style: move || {
                                    TypedStyle::new()
                                        .font_size(12.0)
                                        .font_weight(600)
                                        .color(use_theme().status.success.on_solid)
                                },
                            )
                        }
                    })}
                }
            }

            Node(style: row()) {
                Node(
                    test_id: "ks-anim-tabs",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .flex_row()
                            .padding(4.0)
                            .radius(19.0)
                            .bg(theme.surface.base)
                            .border(1.0, theme.border.subtle)
                    },
                ) {
                    {tab_views}
                }
                Text(t("The pill is one shared element (layout_id) moving between tabs."), style: label_style)
            }

            Node(style: row()) {
                Node(
                    test_id: "ks-anim-spin",
                    style: move || TypedStyle::new().width_px(28.0).height_px(28.0).radius(6.0).bg(use_theme().status.accent.solid),
                    animate: move || {
                        if handle.read_state().reduced_motion {
                            Animations::new(Vec::<AnimationSpec>::new())
                        } else {
                            Animations::new([AnimationSpec::spin()])
                        }
                    },
                ) {}
                Node(
                    test_id: "ks-anim-pulse",
                    style: move || TypedStyle::new().width_px(28.0).height_px(28.0).radius(14.0).bg(use_theme().status.success.solid),
                    animate: move || {
                        if handle.read_state().reduced_motion {
                            Animations::new(Vec::<AnimationSpec>::new())
                        } else {
                            Animations::new([AnimationSpec::pulse()])
                        }
                    },
                ) {}
                Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).width_px(TRAVEL * 2.0 + 28.0).height_px(32.0)) {
                    Node(
                        test_id: "ks-anim-puck",
                        style: move || TypedStyle::new().width_px(28.0).height_px(28.0).radius(14.0).bg(use_theme().status.warning.solid),
                        motion_x: puck,
                    ) {}
                }
                Node(test_id: "ks-anim-bars", style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(6.0).height_px(52.0)) {
                    {bar_views}
                }
            }

            Node(style: row()) {
                Button(
                    test_id: "ks-anim-spring",
                    variant: ButtonVariant::Secondary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        let to = if puck.get() > 0.0 { 0.0 } else { TRAVEL * 2.0 };
                        if handle.peek_state().reduced_motion {
                            puck.set(to);
                        } else {
                            puck.animate(with_spring(to, SpringSpec::bouncy()));
                        }
                    },
                ) {
                    Text(t("Spring puck"))
                }
                Button(
                    test_id: "ks-anim-timeline",
                    variant: ButtonVariant::Primary,
                    size: ButtonSize::Sm,
                    on_press: move |()| {
                        if handle.peek_state().reduced_motion {
                            let next = !bars_elevated.peek();
                            bars_elevated.set(next);
                            for (i, h) in snap_heights.iter().enumerate() {
                                h.set(if next { 0.5 + 0.1 * i as f32 } else { BAR_REST });
                            }
                        } else {
                            timeline.play();
                        }
                    },
                ) {
                    Text(t("Play timeline"))
                }
            }
        }
    }
}
