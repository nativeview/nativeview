//! Interactive `view!` showcase UI driving `nv.shader` (`shader_modifier`, `ShaderView`,
//! `ShaderPreset`, `ShaderUniforms`, and custom multi-target `ShaderSource`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_shader::{ShaderView, shader_modifier};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{CornerCurve, FlexWrap};
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use crate::state::{
    ShaderMode, ShaderPalette, ShaderShowcaseParams, build_shader_view, SHADER_HEIGHT,
    SHADER_WIDTH,
};

/// Root interactive `view!` component for the standalone Shader showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let mode = LocalSignal::new(ShaderMode::MeshGradient);
    let palette = LocalSignal::new(ShaderPalette::Oceanic);
    let time_s = LocalSignal::new(0.75f32);
    let animate = LocalSignal::new(false);
    let paused = LocalSignal::new(false);
    let clip_to_bounds = LocalSignal::new(true);
    let continuous_squircle = LocalSignal::new(true);

    let params_memo = Memo::new(move || ShaderShowcaseParams {
        mode: mode.get(),
        palette: palette.get(),
        time_s: time_s.get(),
        animate: animate.get(),
        paused: paused.get(),
        clip_to_bounds: clip_to_bounds.get(),
        continuous_squircle: continuous_squircle.get(),
        intensity: 1.0,
    });

    let shader_view_memo: Memo<ShaderView> = Memo::new(move || build_shader_view(params_memo.get()));

    let mode_buttons: Vec<AnyView> = ShaderMode::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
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
                    Text(item.label())
                }
            })
        })
        .collect();

    let shader_mod = shader_modifier(move || shader_view_memo.get());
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
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Shader Showcase",
                        test_id: "showcase-title",
                        style: TypedStyle::new()
                            .font_size(18.0)
                            .font_weight(600)
                            .color(ColorRgba::rgb(226, 232, 240)),
                    )
                    Badge(
                        test_id: "badge-status",
                        variant: BadgeVariant::Accent,
                        label: move || {
                            let p = params_memo.get();
                            format!(
                                "{} · {} · t={:.2}s",
                                p.mode.label(),
                                p.palette.label(),
                                p.time_s
                            )
                        },
                    )
                }

                Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    {mode_buttons}
                }

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::Center)
                        .padding(8.0),
                ) {
                    Node(
                        test_id: "showcase-shader",
                        with: shader_mod,
                        style: move || {
                            let p = params_memo.get();
                            TypedStyle::new()
                                .width_px(SHADER_WIDTH)
                                .height_px(SHADER_HEIGHT)
                                .radius(if p.clip_to_bounds { 24.0 } else { 0.0 })
                                .corner_curve(if p.continuous_squircle {
                                    CornerCurve::Continuous
                                } else {
                                    CornerCurve::Circular
                                })
                                .border(1.5, ColorRgba::rgba(148, 163, 184, 96))
                        },
                    )
                }

                Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    Button(
                        test_id: "btn-palette",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| palette.set(palette.get().next()),
                    ) {
                        Text(move || format!("Palette: {}", palette.get().label()))
                    }
                    Button(
                        test_id: "btn-step-time",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| time_s.set(time_s.get() + 0.25),
                    ) {
                        Text("Step +0.25s")
                    }
                    Button(
                        test_id: "btn-animate",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if animate.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Secondary
                            }
                        },
                        on_press: move |()| animate.set(!animate.get()),
                    ) {
                        Text(move || if animate.get() { "Animate: On" } else { "Animate: Off" })
                    }
                    Button(
                        test_id: "btn-pause",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| paused.set(!paused.get()),
                    ) {
                        Text(move || if paused.get() { "Paused" } else { "Running" })
                    }
                    Button(
                        test_id: "btn-clip",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| clip_to_bounds.set(!clip_to_bounds.get()),
                    ) {
                        Text(move || if clip_to_bounds.get() { "Clip: Rounded" } else { "Clip: Off" })
                    }
                    Button(
                        test_id: "btn-curve",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| continuous_squircle.set(!continuous_squircle.get()),
                    ) {
                        Text(move || {
                            if continuous_squircle.get() {
                                "Curve: Squircle"
                            } else {
                                "Curve: Circular"
                            }
                        })
                    }
                }
            }
        }
    }
}
