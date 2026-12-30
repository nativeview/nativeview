//! Interactive `view!` UI for the standalone Motion showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_motion::Motion;
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, ScrollAxes, Transform, Visual};
use nativeview_ui::{
    use_theme, Skin, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, AriaProps, ScrollProps, View};

use crate::content_card::ContentCard;
use crate::drag_timeline_card::DragTimelineCard;
use crate::gestures;
use crate::keyframes_card::KeyframesCard;
use crate::presence_card::PresenceCard;
use crate::shared_elements_card::SharedElementsCard;
use crate::state::{MotionPreset, StagePose};
use crate::values_card::MotionValuesCard;

fn resolve_initial_appearance() -> Appearance {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    {
        if let Some(window) = web_sys::window()
            && let Ok(Some(mql)) = window.match_media("(prefers-color-scheme: light)")
            && mql.matches()
        {
            return Appearance::LIGHT;
        }
        return Appearance::DARK;
    }
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    {
        if let Ok(raw) = std::env::var("NV_COLOR_SCHEME") {
            if raw.eq_ignore_ascii_case("light") {
                return Appearance::LIGHT;
            }
            if raw.eq_ignore_ascii_case("dark") {
                return Appearance::DARK;
            }
        }
        Appearance::DARK
    }
}

/// Root interactive `view!` component exercising declarative `nv.motion` transitions.
#[component]
pub fn MotionShowcaseApp() -> impl View {
    let preset = LocalSignal::new(MotionPreset::SnappySpring);
    let pose = LocalSignal::new(StagePose::Resting);

    let motion_modifier = table_effect(
        move || (preset.get(), pose.get()),
        move |tx, node, &(cur_preset, cur_pose)| {
            let transitions = cur_preset.transitions();
            let vis = cur_pose.visual();
            tx.edit::<Motion>(node).transitions(Some(&transitions));
            tx.edit::<Visual>(node)
                .background(vis.background)
                .border_color(vis.border_color)
                .border_radius(vis.border_radius)
                .border_width(2.0)
                .opacity(vis.opacity);
            tx.edit::<Transform>(node)
                .translate_x(vis.translate_x)
                .translate_y(vis.translate_y)
                .scale_x(vis.scale)
                .scale_y(vis.scale)
                .rotate_deg(vis.rotate_deg);
        },
    );

    let preset_buttons: Vec<AnyView> = MotionPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if preset.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| preset.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let pose_buttons: Vec<AnyView> = StagePose::ALL
        .into_iter()
        .map(|target| {
            AnyView::new(view! {
                Button(
                    test_id: target.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if pose.get() == target {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| pose.set(target),
                ) {
                    Text(target.label())
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(Skin::Precision).resolve(resolve_initial_appearance());

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "motion-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
                with: ScrollProps::new().axes(ScrollAxes::Vertical),
            ) {
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Motion Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-preset",
                            variant: BadgeVariant::Accent,
                            label: move || preset.get().label().to_owned(),
                        )
                        Badge(
                            test_id: "badge-pose",
                            variant: BadgeVariant::Success,
                            label: move || format!("Pose: {}", pose.get().label()),
                        )
                    }
                }

                Text(
                    "Drag the cabin details, swipe a message to mark it read, or swipe from the photo’s edge to close it.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    test_id: "motion-stage-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .align(FlexAlign::Center)
                            .width_px(688.0)
                            .height_px(210.0)
                            .padding_x(36.0)
                            .padding_y(24.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Node(
                        test_id: "motion-stage-box",
                        aria: AriaProps::new().label("Animated motion stage card"),
                        with: motion_modifier,
                        style: TypedStyle::row()
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::Center)
                            .width_px(140.0)
                            .height_px(92.0),
                    ) {
                        Text(
                            move || pose.get().label(),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.on_accent)
                                    .font_size(13.0)
                            },
                        )
                    }
                }

                Node(
                    test_id: "gesture-cards",
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .flex_shrink(0.0)
                        .gap(12.0),
                ) {
                    { [gestures::sheet(), gestures::inbox(), gestures::photo()]
                        .into_iter()
                        .map(|card| nativeview_view::Node::new()
                            .style(TypedStyle::col().flex_grow(1.0).flex_basis_px(208.0).min_width_px(0.0))
                            .child(card))
                        .collect::<Vec<_>>() }
                }

                KeyframesCard()

                MotionValuesCard()

                PresenceCard()

                SharedElementsCard()

                DragTimelineCard()

                ContentCard()

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {preset_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {pose_buttons}
                        Button(
                            test_id: "action-cycle-pose",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| pose.set(pose.peek().next()),
                        ) {
                            Text("Cycle Pose")
                        }
                    }
                }
            }
        }
    }
}
