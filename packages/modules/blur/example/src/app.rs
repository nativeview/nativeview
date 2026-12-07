//! Interactive `view!` UI for the standalone Blur showcase.

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{FlexWrap, Overflow};
use nativeview_ui::{
    use_theme, AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant,
    ThemeConfig, ThemeProvider,
};
use nativeview_view::{component, table_effect, view, AnyView, AriaProps, View};

use crate::state::{
    effective_blur_px, material_label, material_test_id, next_material, BlurIntensity, BlurTint,
    ALL_MATERIALS, BACKDROP_LAYERS,
};

/// Root interactive `view!` component exercising declarative `nv.blur_surface` materials,
/// variable blur intensity, and tint overlays over a vivid layered backdrop.
#[component]
pub fn BlurShowcaseApp() -> impl View {
    let material = LocalSignal::new(BlurMaterial::Regular);
    let intensity = LocalSignal::new(BlurIntensity::Full);
    let tint = LocalSignal::new(BlurTint::FrostedLight);

    let blur_modifier = table_effect(
        move || (material.get(), intensity.get(), tint.get()),
        move |tx, node, &(cur_material, cur_intensity, cur_tint)| {
            tx.edit::<BlurSurface>(node)
                .material(cur_material)
                .intensity(cur_intensity.factor())
                .tint(cur_tint.rgba());
        },
    );

    let backdrop_shapes: Vec<AnyView> = BACKDROP_LAYERS
        .into_iter()
        .map(|layer| {
            AnyView::new(view! {
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(layer.left_px)
                        .inset_top_px(layer.top_px)
                        .width_px(layer.width_px)
                        .height_px(layer.height_px)
                        .radius(layer.radius_px)
                        .bg(layer.color),
                )
            })
        })
        .collect();

    let material_buttons: Vec<AnyView> = ALL_MATERIALS
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: material_test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if material.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| material.set(item),
                ) {
                    Text(material_label(item))
                }
            })
        })
        .collect();

    let intensity_buttons: Vec<AnyView> = BlurIntensity::ALL
        .into_iter()
        .map(|preset| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if intensity.get() == preset {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| intensity.set(preset),
                ) {
                    Text(preset.label())
                }
            })
        })
        .collect();

    let tint_buttons: Vec<AnyView> = BlurTint::ALL
        .into_iter()
        .map(|preset| {
            AnyView::new(view! {
                Button(
                    test_id: preset.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if tint.get() == preset {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| tint.set(preset),
                ) {
                    Text(preset.label())
                }
            })
        })
        .collect();

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "blur-showcase-root",
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .max_width_px(740.0)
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
                        "NativeView Blur Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .color(theme.text.primary)
                                .font_size(18.0)
                        },
                    )
                    Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-material",
                            variant: BadgeVariant::Accent,
                            label: move || material_label(material.get()).to_owned(),
                        )
                        Badge(
                            test_id: "badge-intensity",
                            variant: BadgeVariant::Success,
                            label: move || {
                                let px = effective_blur_px(material.get(), intensity.get());
                                format!("{} ({px:.1}px)", intensity.get().label())
                            },
                        )
                        Badge(
                            test_id: "badge-tint",
                            variant: BadgeVariant::Neutral,
                            label: move || tint.get().label().to_owned(),
                        )
                    }
                }

                Text(
                    "Declarative nv.blur_surface table driving CSS backdrop-filter on Web, Skia backdrop SaveLayer on Desktop Skia, and native visual effect views on Apple, SwiftUI, and Flutter.",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.secondary)
                            .font_size(12.0)
                    },
                )

                Node(
                    test_id: "blur-stage-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::row()
                            .position_relative()
                            .overflow(Overflow::Hidden)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::Center)
                            .width_pct(100.0)
                            .height_px(220.0)
                            .radius(14.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    {backdrop_shapes}
                    Node(
                        test_id: "blur-surface-card",
                        aria: AriaProps::new().label("Backdrop blur surface card"),
                        with: blur_modifier,
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::col()
                                .position_relative()
                                .z_index(1)
                                .width_pct(88.0)
                                .max_width_px(360.0)
                                .padding(18.0)
                                .gap(6.0)
                                .radius(16.0)
                                .border(1.0, theme.border.default)
                        },
                    ) {
                        Text(
                            move || format!("{} Material", material_label(material.get())),
                            test_id: "blur-card-title",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(17.0)
                            },
                        )
                        Text(
                            move || {
                                let px = effective_blur_px(material.get(), intensity.get());
                                format!(
                                    "Backdrop blur: {px:.1}px · Intensity {} · Tint: {}",
                                    intensity.get().label(),
                                    tint.get().label()
                                )
                            },
                            test_id: "blur-card-readout",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.secondary)
                                    .font_size(12.0)
                            },
                        )
                        Text(
                            "Foreground typography stays razor-sharp above the blurred backdrop.",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new()
                                    .color(theme.text.primary)
                                    .font_size(12.0)
                            },
                        )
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
                        {material_buttons}
                        Button(
                            test_id: "action-cycle-material",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Secondary,
                            on_press: move |()| material.set(next_material(material.peek())),
                        ) {
                            Text("Cycle Material")
                        }
                    }

                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify(FlexJustify::SpaceBetween)
                            .align(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                            Text(
                                "Intensity:",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .color(theme.text.secondary)
                                        .font_size(12.0)
                                },
                            )
                            Node(style: TypedStyle::row().gap(6.0)) {
                                {intensity_buttons}
                            }
                        }

                        Node(style: TypedStyle::row().align(FlexAlign::Center).gap(6.0)) {
                            Text(
                                "Tint:",
                                style: move || {
                                    let theme = use_theme();
                                    TypedStyle::new()
                                        .color(theme.text.secondary)
                                        .font_size(12.0)
                                },
                            )
                            Node(style: TypedStyle::row().gap(6.0)) {
                                {tint_buttons}
                            }
                        }
                    }
                }
            }
        }
    }
}
