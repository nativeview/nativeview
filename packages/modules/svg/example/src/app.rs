//! Interactive `view!` showcase UI driving `nv.svg` (`Svg` table + `SvgPicture` flat resource)
//! with 4 vector scenes, tint/inherited `currentColor` presets, `Direction::Ltr`/`Rtl` toggle
//! exercising `mirror_directional`, and zoom presets (`75%`/`100%`/`125%`).

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_svg::Svg;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, View, component, table_effect, view};

use crate::scenes::{build_showcase_picture, SceneMetrics, SVG_HEIGHT, SVG_WIDTH};
use crate::state::{INHERITED_TEXT_COLOR, SceneParams, SvgScene, ShowcaseTint};

/// Root interactive `view!` component for the standalone SVG showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let scene = LocalSignal::new(SvgScene::IconsTint);
    let tint = LocalSignal::new(ShowcaseTint::Ocean);
    let is_rtl = LocalSignal::new(false);
    let zoom_percent = LocalSignal::new(100u16);

    // Key picture generation strictly on `(scene, zoom_percent)` so tint/RTL toggles never
    // rebuild `SvgPicture` or dirty `Svg::PICTURE` (preserving Web's zero-HTML-rewrite CSS path).
    let picture_memo = Memo::new(move || {
        let params = SceneParams {
            scene: scene.get(),
            tint: ShowcaseTint::Ocean,
            is_rtl: false,
            zoom_percent: zoom_percent.get(),
        };
        build_showcase_picture(&params)
    });

    let picture_modifier = table_effect(
        move || picture_memo.get(),
        |tx, node, pic| {
            tx.edit::<Svg>(node).picture(Some(pic));
        },
    );

    let style_modifier = table_effect(
        move || (tint.get(), scene.get().mirror_directional()),
        |tx, node, (active_tint, mirror_directional)| {
            tx.edit::<Svg>(node)
                .tint(active_tint.rgba())
                .mirror_directional(*mirror_directional);
        },
    );

    let scene_buttons: Vec<AnyView> = SvgScene::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if scene.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Secondary
                        }
                    },
                    on_press: move |()| scene.set(item),
                ) {
                    Text(item.label())
                }
            })
        })
        .collect();

    let tint_buttons: Vec<AnyView> = ShowcaseTint::ALL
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
                // Header & live SvgPicture telemetry badges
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
                            "NativeView SVG Showcase",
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
                            "Single-source SvgPicture + nv.svg across Skia and Web inline SVG",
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
                            test_id: "badge-shapes",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                let m = picture_memo.with(SceneMetrics::of);
                                format!("Shapes: {}", m.shape_count)
                            },
                        )
                        Badge(
                            test_id: "badge-cmds",
                            variant: BadgeVariant::Success,
                            label: move || {
                                let m = picture_memo.with(SceneMetrics::of);
                                format!("Cmds: {}", m.cmd_count)
                            },
                        )
                        Badge(
                            test_id: "badge-tint",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("Tint: {}", tint.get().label()),
                        )
                        Badge(
                            test_id: "badge-dir",
                            variant: BadgeVariant::Neutral,
                            label: move || {
                                if is_rtl.get() { "Dir: RTL" } else { "Dir: LTR" }
                            },
                        )
                    }
                }

                // Framed SVG viewport (`showcase-svg` kept borderless & unrounded so
                // cropped interior pixel verification maps 1:1 to vector output).
                Node(
                    test_id: "showcase-svg-frame",
                    style: move || {
                        let theme = use_theme();
                        let base = TypedStyle::new()
                            .width_px(SVG_WIDTH + 10.0)
                            .height_px(SVG_HEIGHT + 10.0)
                            .padding(4.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                            .color(INHERITED_TEXT_COLOR);
                        if is_rtl.get() { base.rtl() } else { base.ltr() }
                    },
                ) {
                    Node(
                        test_id: "showcase-svg",
                        aria: AriaProps::new().label("Interactive vector SVG showcase"),
                        with: (picture_modifier, style_modifier),
                        style: move || {
                            let base = TypedStyle::new()
                                .width_px(SVG_WIDTH)
                                .height_px(SVG_HEIGHT);
                            if is_rtl.get() { base.rtl() } else { base.ltr() }
                        },
                    )
                }

                // Row 1: Scene switcher
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(6.0),
                ) {
                    {scene_buttons}
                }

                // Row 2: Tint presets (left) + Direction (LTR/RTL) & Zoom controls (right)
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {tint_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "toggle-dir-btn",
                            size: ButtonSize::Sm,
                            variant: move || {
                                if is_rtl.get() {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Outline
                                }
                            },
                            on_press: move |()| is_rtl.set(!is_rtl.peek()),
                        ) {
                            Text(move || {
                                if is_rtl.get() {
                                    "Direction: RTL"
                                } else {
                                    "Direction: LTR"
                                }
                            })
                        }
                        Button(
                            test_id: "cycle-zoom-btn",
                            size: ButtonSize::Sm,
                            variant: ButtonVariant::Outline,
                            on_press: move |()| {
                                let next = SceneParams::next_zoom(zoom_percent.peek());
                                zoom_percent.set(next);
                            },
                        ) {
                            Text(move || format!("Zoom: {}%", zoom_percent.get()))
                        }
                    }
                }
            }
        }
    }
}
