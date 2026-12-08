//! Interactive `view!` showcase UI driving `nv.image` (`Image`, `ImageFit`, `ImageSampling`,
//! `ImageSrc`, `Image::tint`, and dynamic `alt`) across Skia desktop and Web `<img>`.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_image::{ImageFit, ImageSampling, ImageSrc};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Image,
    ThemeConfig, ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, View, component, view};

use crate::state::{
    ALL_FITS, ALL_SAMPLINGS, ImagePreset, StageShape, TintPreset, compare_fit_test_id, fit_label,
    fit_test_id, format_alt_text, sampling_label, sampling_test_id,
};

/// Dark slate backdrop behind every image viewport so `Contain`/`None`/`ScaleDown` letterbox
/// margins and `AlphaBadge` transparency contrast clearly against the image pixels.
pub const STAGE_BACKDROP: ColorRgba = ColorRgba::rgb(15, 23, 42);

/// Border highlight for the active fit card in the 5-fit comparison strip.
const ACCENT_BORDER: ColorRgba = ColorRgba::rgb(56, 189, 248);

/// Root interactive `view!` component for the standalone `Image` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let preset = LocalSignal::new(ImagePreset::LandscapeBands);
    let fit = LocalSignal::new(ImageFit::Contain);
    let sampling = LocalSignal::new(ImageSampling::Auto);
    let tint = LocalSignal::new(TintPreset::Original);
    let stage_shape = LocalSignal::new(StageShape::Square);
    let rounded = LocalSignal::new(false);

    let preset_buttons: Vec<AnyView> = ImagePreset::ALL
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

    let fit_buttons: Vec<AnyView> = ALL_FITS
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: fit_test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if fit.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| fit.set(item),
                ) {
                    Text(fit_label(item))
                }
            })
        })
        .collect();

    let sampling_buttons: Vec<AnyView> = ALL_SAMPLINGS
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: sampling_test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if sampling.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| sampling.set(item),
                ) {
                    Text(sampling_label(item))
                }
            })
        })
        .collect();

    let tint_buttons: Vec<AnyView> = TintPreset::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if tint.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| tint.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let shape_buttons: Vec<AnyView> = StageShape::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if stage_shape.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| stage_shape.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let compare_cards: Vec<AnyView> = ALL_FITS
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Node(
                    style: move || {
                        let theme = use_theme();
                        let border_color = if fit.get() == item {
                            ACCENT_BORDER
                        } else {
                            theme.border.default
                        };
                        TypedStyle::col()
                            .width_px(132.0)
                            .padding(8.0)
                            .gap(6.0)
                            .radius(8.0)
                            .border(1.0, border_color)
                            .bg(theme.surface.sunken)
                            .align(FlexAlign::Center)
                    },
                ) {
                    Text(
                        fit_label(item),
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(11.0)
                                .font_weight(600)
                                .color(if fit.get() == item {
                                    ACCENT_BORDER
                                } else {
                                    theme.text.tertiary
                                })
                        },
                    )
                    Image(
                        test_id: compare_fit_test_id(item),
                        src: move || ImageSrc::Url(preset.get().asset().data_uri.clone()),
                        alt: move || format_alt_text(preset.get(), item, sampling.get(), tint.get()),
                        fit: item,
                        sampling: move || sampling.get(),
                        tint: move || tint.get().color(),
                        intrinsic_width: move || Some(preset.get().asset().width),
                        intrinsic_height: move || Some(preset.get().asset().height),
                        nv_style: move || {
                            TypedStyle::new()
                                .width_px(110.0)
                                .height_px(64.0)
                                .bg(STAGE_BACKDROP)
                                .radius(if rounded.get() { 10.0 } else { 0.0 })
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
                style: move || {
                    let theme = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(18.0)
                        .gap(12.0)
                        .bg(theme.surface.canvas)
                },
            ) {
                Node(
                    style: TypedStyle::row()
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::SpaceBetween)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Text(
                        "NativeView Image Showcase",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new()
                                .font_size(19.0)
                                .font_weight(700)
                                .color(theme.text.primary)
                        },
                    )
                    Node(style: TypedStyle::row().gap(6.0).flex_wrap(FlexWrap::Wrap)) {
                        Badge(
                            test_id: "asset-badge",
                            label: move || {
                                let asset = preset.get().asset();
                                format!("{}x{} · {} B PNG", asset.width, asset.height, asset.png_bytes.len())
                            },
                            variant: BadgeVariant::Accent,
                        )
                        Badge(
                            test_id: "mode-badge",
                            label: move || {
                                format!(
                                    "{} · {} · {}",
                                    fit_label(fit.get()),
                                    sampling_label(sampling.get()),
                                    tint.get().label(),
                                )
                            },
                            variant: BadgeVariant::Neutral,
                        )
                    }
                }

                // Controls card: presets, fit modes, sampling modes, tint presets, and stage frame.
                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .padding(12.0)
                            .gap(8.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                    },
                ) {
                    Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text(
                            "Asset:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {preset_buttons}
                        }
                    }
                    Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text(
                            "Fit:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {fit_buttons}
                        }
                    }
                    Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text(
                            "Sampling:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {sampling_buttons}
                        }
                        Text(
                            "Tint:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {tint_buttons}
                        }
                    }
                    Node(style: TypedStyle::row().align(FlexAlign::Center).flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Text(
                            "Stage:",
                            style: move || {
                                let theme = use_theme();
                                TypedStyle::new().font_size(12.0).font_weight(600).color(theme.text.secondary)
                            },
                        )
                        Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                            {shape_buttons}
                        }
                        Button(
                            test_id: "toggle-rounded",
                            size: ButtonSize::Sm,
                            variant: move || {
                                if rounded.get() {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            on_press: move |()| rounded.set(!rounded.get()),
                        ) {
                            Text(move || if rounded.get() { "Corners: 18px" } else { "Corners: Sharp" })
                        }
                    }
                }

                // Primary Image stage + dynamic alt readout.
                Node(
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::col()
                            .padding(14.0)
                            .gap(8.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.raised)
                            .align(FlexAlign::Center)
                    },
                ) {
                    Node(
                        style: TypedStyle::col()
                            .width_px(260.0)
                            .height_px(204.0)
                            .align(FlexAlign::Center)
                            .justify(FlexJustify::Center)
                            .radius(8.0)
                            .bg(ColorRgba::rgb(9, 14, 26)),
                    ) {
                        Image(
                            test_id: "showcase-image",
                            src: move || ImageSrc::Url(preset.get().asset().data_uri.clone()),
                            alt: move || format_alt_text(preset.get(), fit.get(), sampling.get(), tint.get()),
                            fit: move || fit.get(),
                            sampling: move || sampling.get(),
                            tint: move || tint.get().color(),
                            intrinsic_width: move || Some(preset.get().asset().width),
                            intrinsic_height: move || Some(preset.get().asset().height),
                            nv_style: move || {
                                let (w, h) = stage_shape.get().size();
                                TypedStyle::new()
                                    .width_px(w)
                                    .height_px(h)
                                    .bg(STAGE_BACKDROP)
                                    .radius(if rounded.get() { 18.0 } else { 0.0 })
                            },
                        )
                    }
                    Text(
                        move || format_alt_text(preset.get(), fit.get(), sampling.get(), tint.get()),
                        test_id: "alt-readout",
                        style: move || {
                            let theme = use_theme();
                            TypedStyle::new().font_size(12.0).color(theme.text.secondary)
                        },
                    )
                }

                // 5-fit live side-by-side comparison strip.
                Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(8.0)) {
                    {compare_cards}
                }
            }
        }
    }
}
