//! Interactive `view!` showcase UI driving `nv.date_text` (`DateText` + `DateTextMode`)
//! across all 6 modes, 5 timestamp presets, 3 UTC reference epochs, target nudges, and a live
//! 6-mode comparison strip.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_date_text::{DateText, DateTextMode};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, TextAlign};
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, View, component, table_effect, view};

use crate::state::{
    ALL_MODES, DateTextSpec, EpochPreset, NUDGE_STEP_S, REFERENCE_EPOCH_S, TimestampPreset,
    compare_test_id, mode_description, mode_label, mode_test_id,
};

/// Explicit pixel width of the primary borderless `DateText` viewport (`showcase-date-text`).
pub const STAGE_WIDTH: f32 = 380.0;
/// Explicit pixel height of the primary borderless `DateText` viewport (`showcase-date-text`).
pub const STAGE_HEIGHT: f32 = 64.0;

/// High-contrast cyan glyph color used on the primary `DateText` stage so cropped Skia pixel
/// verification stays clearly distinct from the dark card background.
const STAGE_TEXT_COLOR: ColorRgba = ColorRgba::rgb(56, 189, 248);

/// Root interactive `view!` component for the standalone `DateText` showcase.
///
/// Defaults to [`REFERENCE_EPOCH_S`] (`2024-02-29T14:05:09Z`) for deterministic headless
/// rendering and tests. Pass an explicit `initial_anchor_s` (e.g. current wall-clock epoch) for
/// live interactive desktop or browser sessions.
#[component]
pub fn ShowcaseApp(#[prop(default = REFERENCE_EPOCH_S)] initial_anchor_s: i64) -> impl View {
    let mode = LocalSignal::new(DateTextMode::BoundedCountdown);
    let preset = LocalSignal::new(TimestampPreset::SoonFuture);
    let anchor_epoch_s = LocalSignal::new(initial_anchor_s);
    let nudge_s = LocalSignal::new(0i64);

    let primary_modifier = table_effect(
        move || {
            DateTextSpec::resolve(
                preset.get(),
                anchor_epoch_s.get(),
                nudge_s.get(),
                mode.get(),
            )
        },
        |tx, node, spec: &DateTextSpec| {
            tx.edit::<DateText>(node)
                .start_epoch_s(spec.start_epoch_s)
                .target_epoch_s(spec.target_epoch_s)
                .mode(spec.mode)
                .fallback(spec.fallback);
        },
    );

    let mode_buttons: Vec<AnyView> = ALL_MODES
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: mode_test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if mode.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| mode.set(item),
                ) {
                    Text(mode_label(item))
                }
            })
        })
        .collect();

    let preset_buttons: Vec<AnyView> = TimestampPreset::ALL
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
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| {
                        preset.set(item);
                        nudge_s.set(0);
                    },
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let epoch_buttons: Vec<AnyView> = EpochPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if anchor_epoch_s.get() == item.epoch_s() {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| {
                        anchor_epoch_s.set(item.epoch_s());
                        nudge_s.set(0);
                    },
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let compare_cards: Vec<AnyView> = ALL_MODES
        .into_iter()
        .map(|item| {
            let item_modifier = table_effect(
                move || {
                    DateTextSpec::resolve(
                        preset.get(),
                        anchor_epoch_s.get(),
                        nudge_s.get(),
                        item,
                    )
                },
                |tx, node, spec: &DateTextSpec| {
                    tx.edit::<DateText>(node)
                        .start_epoch_s(spec.start_epoch_s)
                        .target_epoch_s(spec.target_epoch_s)
                        .mode(spec.mode)
                        .fallback(spec.fallback);
                },
            );
            AnyView::new(view! {
                Node(
                    style: move || {
                        let theme = use_theme();
                        let border_color = if mode.get() == item {
                            STAGE_TEXT_COLOR
                        } else {
                            theme.border.default
                        };
                        TypedStyle::col()
                            .width_px(114.0)
                            .padding(8.0)
                            .gap(4.0)
                            .radius(8.0)
                            .border(1.0, border_color)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Text(
                        mode_label(item),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(600)
                                .color(theme.text.tertiary)
                        },
                    )
                    Node(
                        test_id: compare_test_id(item),
                        aria: AriaProps::new().label(mode_label(item)),
                        with: item_modifier,
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .width_px(98.0)
                                .height_px(22.0)
                                .font_size(13.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(16.0)
                        .gap(12.0)
                        .bg(theme.surface.base)
                },
            ) {
                // Header and live formatted metadata badges
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView DateText Showcase",
                            test_id: "showcase-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(theme.text.primary)
                            },
                        )
                        Text(
                            move || mode_description(mode.get()),
                            test_id: "mode-description",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .font_size(12.0)
                                    .color(theme.text.tertiary)
                            },
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .flex_wrap(FlexWrap::Wrap)
                            .align(FlexAlign::Center)
                            .gap(6.0),
                    ) {
                        Badge(
                            test_id: "badge-mode",
                            variant: BadgeVariant::Accent,
                            label: move || format!("Mode: {}", mode.get().as_str()),
                        )
                        Badge(
                            test_id: "badge-iso",
                            variant: BadgeVariant::Success,
                            label: move || {
                                let spec = DateTextSpec::resolve(
                                    preset.get(),
                                    anchor_epoch_s.get(),
                                    nudge_s.get(),
                                    mode.get(),
                                );
                                format!("ISO: {}", spec.iso8601_label())
                            },
                        )
                        Badge(
                            test_id: "badge-time-varying",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                let spec = DateTextSpec::resolve(
                                    preset.get(),
                                    anchor_epoch_s.get(),
                                    nudge_s.get(),
                                    mode.get(),
                                );
                                if spec.is_time_varying() {
                                    "Clock: live"
                                } else {
                                    "Clock: static"
                                }
                            },
                        )
                        Badge(
                            test_id: "badge-preview",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                let anchor = anchor_epoch_s.get();
                                let spec = DateTextSpec::resolve(
                                    preset.get(),
                                    anchor,
                                    nudge_s.get(),
                                    mode.get(),
                                );
                                format!("Ref: {}", spec.format_preview(anchor))
                            },
                        )
                    }
                }

                // Primary framed DateText stage (inner `showcase-date-text` stays borderless
                // so cropped Skia pixel verification maps 1:1 to glyph pixels).
                Node(
                    test_id: "showcase-date-text-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .width_px(STAGE_WIDTH + 24.0)
                            .padding(12.0)
                            .gap(6.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Node(
                        test_id: "showcase-date-text",
                        aria: AriaProps::new().label("Primary formatted DateText display"),
                        with: primary_modifier,
                        style: TypedStyle::new()
                            .width_px(STAGE_WIDTH)
                            .height_px(STAGE_HEIGHT)
                            .font_size(36.0)
                            .font_weight(700)
                            .text_align(TextAlign::Left)
                            .color(STAGE_TEXT_COLOR),
                    )
                    Text(
                        move || {
                            let spec = DateTextSpec::resolve(
                                preset.get(),
                                anchor_epoch_s.get(),
                                nudge_s.get(),
                                mode.get(),
                            );
                            format!(
                                "start={} target={} fallback=\"{}\" nudge={:+}s",
                                spec.start_epoch_s,
                                spec.target_epoch_s,
                                spec.fallback,
                                nudge_s.get()
                            )
                        },
                        test_id: "stage-metadata",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .color(theme.text.tertiary)
                        },
                    )
                }

                // All 6 DateTextMode nodes rendered side by side for the active preset & epoch
                Node(
                    test_id: "compare-strip",
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    {compare_cards}
                }

                // Row 1: DateTextMode switcher
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                ) {
                    {mode_buttons}
                }

                // Row 2: Timestamp presets
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                ) {
                    {preset_buttons}
                }

                // Row 3: Reference UTC epoch switcher (left) + Target nudge controls (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {epoch_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "nudge-minus-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| nudge_s.set(nudge_s.peek().saturating_sub(NUDGE_STEP_S)),
                        ) {
                            Text("-60s")
                        }
                        Button(
                            test_id: "nudge-plus-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| nudge_s.set(nudge_s.peek().saturating_add(NUDGE_STEP_S)),
                        ) {
                            Text("+60s")
                        }
                        Button(
                            test_id: "reset-nudge-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| nudge_s.set(0),
                        ) {
                            Text("Reset")
                        }
                    }
                }
            }
        }
    }
}
