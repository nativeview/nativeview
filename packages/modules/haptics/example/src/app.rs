//! Interactive `view!` UI for the standalone Haptics showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_haptics::{
    pack_haptic_trigger, Haptic, HapticTrigger, ImpactStyle, NodeHapticExt as _, PressHaptic,
};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, FlexWrap};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    Switch, ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, AriaProps, View};

use crate::state::{preset_label, trigger_label, HAPTICS_PRESETS, TRIGGER_OPTIONS};

/// Root interactive `view!` component exercising declarative `nv.haptic` triggers,
/// `NodeHapticExt` `view!` props, `Switch` C1 toggle haptics, and mute teardown.
#[component]
pub fn HapticsShowcaseApp() -> impl View {
    let enabled = LocalSignal::new(true);
    let trigger = LocalSignal::new(HapticTrigger::PressActivate);
    let style = LocalSignal::new(PressHaptic::Impact(ImpactStyle::Medium));
    let switch_checked = LocalSignal::new(false);
    let fired_count = LocalSignal::new(0u32);

    let pad_haptic_modifier = table_effect(
        move || (enabled.get(), trigger.get(), style.get()),
        move |tx, node, &(is_enabled, cur_trigger, cur_style)| {
            if is_enabled {
                let packed = pack_haptic_trigger(0, cur_trigger, Some(cur_style));
                tx.edit::<Haptic>(node).packed(packed);
            } else if tx.store().has::<Haptic>(node) {
                tx.detach::<Haptic>(node);
            }
        },
    );

    let trigger_buttons: Vec<AnyView> = TRIGGER_OPTIONS
        .into_iter()
        .map(|opt| {
            AnyView::new(view! {
                Button(
                    test_id: opt.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if trigger.get() == opt.trigger {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| trigger.set(opt.trigger),
                ) {
                    Text(opt.label)
                }
            })
        })
        .collect();

    let preset_buttons: Vec<AnyView> = HAPTICS_PRESETS
        .into_iter()
        .map(|preset| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id,
                    size: ButtonSize::Sm,
                    variant: move || {
                        if style.get() == preset.style {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| style.set(preset.style),
                ) {
                    Text(preset.label)
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "haptics-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_px(740.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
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
                        "NativeView Haptics Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-status",
                            variant: move || {
                                if enabled.get() {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Warning
                                }
                            },
                            label: move || {
                                if enabled.get() {
                                    "Enabled".to_owned()
                                } else {
                                    "Muted".to_owned()
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-trigger",
                            variant: BadgeVariant::Accent,
                            label: move || trigger_label(trigger.get()).to_owned(),
                        )
                        Badge(
                            test_id: "badge-preset",
                            variant: BadgeVariant::Neutral,
                            label: move || preset_label(style.get()).to_owned(),
                        )
                        Badge(
                            test_id: "badge-fires",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("Fires: {}", fired_count.get()),
                        )
                    }
                }

                Text(
                    "Declarative 1-word nv.haptic table, NodeHapticExt view! props, Switch C1 toggle haptics, and Web HapticWebSystem switch overlay.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    test_id: "haptic-trigger-pad",
                    aria: AriaProps::new()
                        .role(AriaRole::Button)
                        .label("Configurable declarative haptic pad"),
                    with: pad_haptic_modifier,
                    on_press: move |_| {
                        if enabled.peek() {
                            fired_count.set(fired_count.peek().saturating_add(1));
                        }
                    },
                    style: move || {
                        let theme = use_theme();
                        let bg = if enabled.get() {
                            theme.surface.raised
                        } else {
                            theme.surface.sunken
                        };
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(16.0)
                            .gap(4.0)
                            .radius(12.0)
                            .border(1.0, theme.border.default)
                            .bg(bg)
                    },
                ) {
                    Text(
                        move || {
                            if enabled.get() {
                                format!(
                                    "Tap Pad · {} → {}",
                                    trigger_label(trigger.get()),
                                    preset_label(style.get())
                                )
                            } else {
                                "Haptics Muted (nv.haptic row detached)".to_owned()
                            }
                        },
                        test_id: "haptic-pad-title",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(15.0)
                        },
                    )
                    Text(
                        "Triggers HapticWebSystem iOS switch overlay when Press Activate is armed; clears cleanly when switched or muted.",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.secondary)
                                .font_size(12.0)
                        },
                    )
                }

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .gap(8.0)
                        .flex_wrap(FlexWrap::Wrap),
                ) {
                    Node(
                        test_id: "decl-press-card",
                        aria: AriaProps::new()
                            .role(AriaRole::Button)
                            .label("Declarative haptic press prop"),
                        haptic: move || style.get(),
                        on_press: move |_| fired_count.set(fired_count.peek().saturating_add(1)),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_px(224.0)
                                .padding(12.0)
                                .gap(4.0)
                                .radius(10.0)
                                .border(1.0, theme.border.default)
                                .bg(theme.surface.raised)
                        },
                    ) {
                        Text(
                            "view! haptic:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(13.0)
                            },
                        )
                        Text(
                            move || format!("PressActivate ({})", preset_label(style.get())),
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(11.0)
                            },
                        )
                    }

                    Node(
                        test_id: "decl-down-card",
                        aria: AriaProps::new()
                            .role(AriaRole::Button)
                            .label("Declarative haptic down prop"),
                        haptic_down: PressHaptic::Impact(ImpactStyle::Light),
                        on_press: move |_| fired_count.set(fired_count.peek().saturating_add(1)),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_px(224.0)
                                .padding(12.0)
                                .gap(4.0)
                                .radius(10.0)
                                .border(1.0, theme.border.default)
                                .bg(theme.surface.raised)
                        },
                    ) {
                        Text(
                            "view! haptic_down:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(13.0)
                            },
                        )
                        Text(
                            "PressDown (Impact Light)",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(11.0)
                            },
                        )
                    }

                    Node(
                        test_id: "decl-long-press-card",
                        aria: AriaProps::new()
                            .role(AriaRole::Button)
                            .label("Declarative haptic long press prop"),
                        haptic_long_press: PressHaptic::LongPress,
                        on_press: move |_| fired_count.set(fired_count.peek().saturating_add(1)),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .width_px(224.0)
                                .padding(12.0)
                                .gap(4.0)
                                .radius(10.0)
                                .border(1.0, theme.border.default)
                                .bg(theme.surface.raised)
                        },
                    ) {
                        Text(
                            "view! haptic_long_press:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(13.0)
                            },
                        )
                        Text(
                            "LongPress (ContextMenu)",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(11.0)
                            },
                        )
                    }
                }

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Switch(
                        test_id: "haptic-demo-switch",
                        label: "Toggle Switch (C1 ToggleOn / ToggleOff)",
                        checked: move || switch_checked.get(),
                        on_change: move |next| switch_checked.set(next),
                    )
                    Button(
                        test_id: "toggle-haptics-enabled",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if enabled.get() {
                                ButtonVariant::Secondary
                            } else {
                                ButtonVariant::Primary
                            }
                        },
                        on_press: move |()| enabled.set(!enabled.peek()),
                    ) {
                        Text(move || {
                            if enabled.get() {
                                "Mute Haptics"
                            } else {
                                "Enable Haptics"
                            }
                        })
                    }
                }

                Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text(
                            "Trigger:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(12.0)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {trigger_buttons}
                        }
                    }

                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(6.0),
                    ) {
                        Text(
                            "Preset:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(12.0)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {preset_buttons}
                        }
                    }
                }
            }
        }
    }
}
