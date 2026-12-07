//! Interactive `view!` showcase UI driving `nv.canvas` (`Canvas` table + ephemeral `DrawList`
//! generation bumps) with scene/palette selectors, clip mask toggle, zoom cycle, and frame step.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_canvas::{Canvas, CanvasPaintSize};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, View, component, table_effect, view};

use crate::scenes::{build_showcase_draw_list, SceneMetrics, CANVAS_HEIGHT, CANVAS_WIDTH};
use crate::state::{SceneParams, ShowcasePalette, ShowcaseScene};

/// Root interactive `view!` component for the standalone Canvas showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let scene = LocalSignal::new(ShowcaseScene::Primitives);
    let palette = LocalSignal::new(ShowcasePalette::Ocean);
    let clip_enabled = LocalSignal::new(false);
    let zoom_percent = LocalSignal::new(100u16);
    let phase_step = LocalSignal::new(0u32);
    let generation_display = LocalSignal::new(1u32);
    let generation_counter = Rc::new(Cell::new(0u32));

    let params_memo = Memo::new(move || SceneParams {
        scene: scene.get(),
        palette: palette.get(),
        clip_enabled: clip_enabled.get(),
        zoom_percent: zoom_percent.get(),
        phase_step: phase_step.get(),
    });

    let draw_list_memo = Memo::new(move || {
        let params = params_memo.get();
        build_showcase_draw_list(CanvasPaintSize::new(CANVAS_WIDTH, CANVAS_HEIGHT), &params)
    });

    let gen_counter_effect = Rc::clone(&generation_counter);
    let canvas_modifier = table_effect(
        move || draw_list_memo.get(),
        move |tx, node, draw_list| {
            let next_gen = gen_counter_effect.get().wrapping_add(1).max(1);
            gen_counter_effect.set(next_gen);
            generation_display.set(next_gen);
            tx.edit::<Canvas>(node)
                .draw_list_ephemeral(draw_list)
                .generation(next_gen);
        },
    );

    let scene_buttons: Vec<AnyView> = ShowcaseScene::ALL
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

    let palette_buttons: Vec<AnyView> = ShowcasePalette::ALL
        .into_iter()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: item.test_id(),
                    size: ButtonSize::Sm,
                    variant: move || {
                        if palette.get() == item {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Outline
                        }
                    },
                    on_press: move |()| palette.set(item),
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
                // Header & live draw-list telemetry badges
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
                            "NativeView Canvas Showcase",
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
                            "Single-source DrawListRecorder + nv.canvas across Skia and Web Canvas2D",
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
                            test_id: "badge-ops",
                            variant: BadgeVariant::Accent,
                            label: move || {
                                let m = draw_list_memo.with(SceneMetrics::of);
                                format!("Ops: {}", m.op_count)
                            },
                        )
                        Badge(
                            test_id: "badge-bytes",
                            variant: BadgeVariant::Success,
                            label: move || {
                                let m = draw_list_memo.with(SceneMetrics::of);
                                format!("IR: {} B", m.byte_len)
                            },
                        )
                        Badge(
                            test_id: "badge-gen",
                            variant: BadgeVariant::Neutral,
                            label: move || format!("Gen: {}", generation_display.get()),
                        )
                    }
                }

                // Framed vector canvas surface (`nv.canvas` kept borderless & unrounded so
                // canvas-local coordinates map 1:1 to raster pixels without border/corner clip).
                Node(
                    test_id: "showcase-canvas-frame",
                    style: move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .width_px(CANVAS_WIDTH + 10.0)
                            .height_px(CANVAS_HEIGHT + 10.0)
                            .padding(4.0)
                            .radius(10.0)
                            .border(1.0, theme.border.default)
                            .bg(theme.surface.sunken)
                    },
                ) {
                    Node(
                        test_id: "showcase-canvas",
                        aria: AriaProps::new().label("Interactive vector canvas showcase"),
                        with: canvas_modifier,
                        style: TypedStyle::new()
                            .width_px(CANVAS_WIDTH)
                            .height_px(CANVAS_HEIGHT),
                    )
                }

                // Interactive scene, palette, clip, zoom, and phase-step controls
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify(FlexJustify::SpaceBetween)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {scene_buttons}
                    }
                    Node(style: TypedStyle::row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        {palette_buttons}
                    }
                }

                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .align(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Button(
                        test_id: "toggle-clip-btn",
                        size: ButtonSize::Sm,
                        variant: move || {
                            if clip_enabled.get() {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Outline
                            }
                        },
                        on_press: move |()| clip_enabled.set(!clip_enabled.peek()),
                    ) {
                        Text(move || {
                            if clip_enabled.get() {
                                "Clip Mask: On"
                            } else {
                                "Clip Mask: Off"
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
                    Button(
                        test_id: "step-phase-btn",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: move |()| {
                            phase_step.set(phase_step.peek().wrapping_add(1));
                        },
                    ) {
                        Text(move || format!("Step Frame ({})", phase_step.get()))
                    }
                }
            }
        }
    }
}
