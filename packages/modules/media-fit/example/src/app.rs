//! Interactive `view!` showcase UI driving `nativeview-media-fit` across Skia desktop and Web/WASM.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_canvas::Canvas;
use nativeview_media_fit::{ImageFit, ImageSampling};
use nativeview_reactive::{LocalSignal, Memo};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::FlexWrap;
use nativeview_ui::{
    AppBrand, Appearance, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ThemeConfig,
    ThemeProvider, use_theme,
};
use nativeview_view::{AnyView, AriaProps, View, component, table_effect, view};

use crate::pattern::{build_source_map_draw_list, build_viewport_draw_list};
use crate::state::{
    ALL_FITS, ALL_SAMPLINGS, AnchorPreset, ContainerPreset, DecodeCapPreset, FitEvaluation,
    FitParams, STAGE_WELL_BG, SourcePreset, fit_label, fit_test_id, resolved_sampling_label,
    sampling_label, sampling_test_id,
};

const ACCENT_CYAN: ColorRgba = ColorRgba::rgb(56, 189, 248);
const STAGE_DARK_WELL: ColorRgba = ColorRgba::rgb(9, 14, 26);

fn selector_buttons<T: Copy + PartialEq + 'static>(
    items: &[T],
    signal: LocalSignal<T>,
    inactive: ButtonVariant,
    test_id: fn(T) -> &'static str,
    label: fn(T) -> &'static str,
) -> Vec<AnyView> {
    items
        .iter()
        .copied()
        .map(|item| {
            AnyView::new(view! {
                Button(
                    test_id: test_id(item),
                    size: ButtonSize::Sm,
                    variant: move || if signal.get() == item { ButtonVariant::Primary } else { inactive },
                    on_press: move |()| signal.set(item),
                ) {
                    Text(label(item))
                }
            })
        })
        .collect()
}

/// Root interactive `view!` component for the standalone `nativeview-media-fit` showcase.
#[component]
pub fn ShowcaseApp() -> impl View {
    let fit = LocalSignal::new(ImageFit::Contain);
    let sampling = LocalSignal::new(ImageSampling::Auto);
    let source = LocalSignal::new(SourcePreset::Landscape16x9);
    let container = LocalSignal::new(ContainerPreset::Square);
    let anchor = LocalSignal::new(AnchorPreset::Center);
    let decode_cap = LocalSignal::new(DecodeCapPreset::Full);

    let eval_memo = Memo::new(move || {
        FitEvaluation::evaluate(FitParams {
            fit: fit.get(),
            sampling: sampling.get(),
            source: source.get(),
            container: container.get(),
            anchor: anchor.get(),
            decode_cap: decode_cap.get(),
        })
    });

    let vp_gen = Rc::new(Cell::new(0u32));
    let vp_canvas_mod = table_effect(
        move || build_viewport_draw_list(&eval_memo.get()),
        move |tx, node, draw_list| {
            let next = vp_gen.get().wrapping_add(1).max(1);
            vp_gen.set(next);
            tx.edit::<Canvas>(node)
                .draw_list_ephemeral(draw_list)
                .generation(next);
        },
    );

    let map_gen = Rc::new(Cell::new(0u32));
    let map_canvas_mod = table_effect(
        move || build_source_map_draw_list(&eval_memo.get()),
        move |tx, node, draw_list| {
            let next = map_gen.get().wrapping_add(1).max(1);
            map_gen.set(next);
            tx.edit::<Canvas>(node)
                .draw_list_ephemeral(draw_list)
                .generation(next);
        },
    );

    let fit_buttons = selector_buttons(&ALL_FITS, fit, ButtonVariant::Outline, fit_test_id, fit_label);
    let sampling_buttons = selector_buttons(
        &ALL_SAMPLINGS,
        sampling,
        ButtonVariant::Outline,
        sampling_test_id,
        sampling_label,
    );
    let source_buttons = selector_buttons(
        &SourcePreset::ALL,
        source,
        ButtonVariant::Secondary,
        SourcePreset::test_id,
        SourcePreset::label,
    );
    let container_buttons = selector_buttons(
        &ContainerPreset::ALL,
        container,
        ButtonVariant::Outline,
        ContainerPreset::test_id,
        ContainerPreset::label,
    );
    let anchor_buttons = selector_buttons(
        &AnchorPreset::ALL,
        anchor,
        ButtonVariant::Outline,
        AnchorPreset::test_id,
        AnchorPreset::label,
    );
    let cap_buttons = selector_buttons(
        &DecodeCapPreset::ALL,
        decode_cap,
        ButtonVariant::Outline,
        DecodeCapPreset::test_id,
        DecodeCapPreset::label,
    );

    let theme = ThemeConfig::new(AppBrand::Default).resolve(Appearance::DARK);

    view! {
        ThemeProvider(theme: theme) {
            Node(
                test_id: "media-fit-showcase-root",
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .width_pct(100.0)
                        .height_pct(100.0)
                        .padding(14.0)
                        .gap(10.0)
                        .bg(t.surface.base)
                        .color(t.text.primary)
                },
            ) {
                // Header
                Node(
                    style: TypedStyle::row()
                        .width_pct(100.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .align_items(FlexAlign::Center)
                        .flex_wrap(FlexWrap::Wrap)
                        .gap(8.0),
                ) {
                    Node(style: TypedStyle::col().gap(2.0)) {
                        Text(
                            "NativeView Media Fit Showcase",
                            test_id: "showcase-title",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(18.0)
                                    .font_weight(700)
                                    .color(use_theme().text.primary)
                            },
                        )
                        Text(
                            "nativeview-media-fit · compute_placement, unclipped_image_dest_rect, scaling & sampling",
                            style: move || {
                                TypedStyle::new()
                                    .font_size(11.0)
                                    .color(use_theme().text.secondary)
                            },
                        )
                    }
                    Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(6.0)) {
                        Badge(
                            test_id: "badge-fit",
                            variant: BadgeVariant::Accent,
                            label: move || eval_memo.get().fit_badge(),
                        )
                        Badge(
                            test_id: "badge-status",
                            variant: BadgeVariant::Neutral,
                            label: move || eval_memo.get().status_badge(),
                        )
                    }
                }

                // Controls card
                Node(
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding(10.0)
                            .gap(6.0)
                            .radius(10.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    // Row 1: Fit + Sampling
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Fit:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {fit_buttons}
                            }
                        }
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Sampling:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {sampling_buttons}
                            }
                        }
                    }

                    // Row 2: Source + Viewport container
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Source:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {source_buttons}
                            }
                        }
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Viewport:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {container_buttons}
                            }
                        }
                    }

                    // Row 3: Anchor + Max Edge
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .align_items(FlexAlign::Center)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(8.0),
                    ) {
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Anchor:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {anchor_buttons}
                            }
                        }
                        Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                            Text(
                                "Max Edge:",
                                style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(use_theme().text.secondary),
                            )
                            Node(style: TypedStyle::row().align_items(FlexAlign::Center).gap(5.0)) {
                                {cap_buttons}
                            }
                        }
                    }
                }

                // Main visual stage row: Clipped Viewport (left) + Source Crop Map & Details (right)
                Node(style: TypedStyle::row().width_pct(100.0).gap(12.0)) {
                    // Left: Live Clipped Viewport
                    Node(
                        style: move || {
                            let t = use_theme();
                            TypedStyle::col()
                                .flex_grow(1.0)
                                .height_px(292.0)
                                .padding(10.0)
                                .gap(6.0)
                                .radius(10.0)
                                .bg(t.surface.raised)
                                .border(1.0, t.border.default)
                                .align_items(FlexAlign::Center)
                        },
                    ) {
                        Text(
                            move || {
                                let e = eval_memo.get();
                                format!("Clipped Viewport ({:.0}x{:.0}) · dst_rect overlay", e.container_w, e.container_h)
                            },
                            test_id: "viewport-caption",
                            style: move || TypedStyle::new().font_size(12.0).font_weight(600).color(use_theme().text.primary),
                        )
                        Node(
                            style: TypedStyle::col()
                                .width_px(356.0)
                                .height_px(252.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .radius(8.0)
                                .bg(STAGE_DARK_WELL),
                        ) {
                            Node(
                                test_id: "stage-viewport",
                                style: move || {
                                    let e = eval_memo.get();
                                    TypedStyle::new()
                                        .position_relative()
                                        .width_px(e.container_w)
                                        .height_px(e.container_h)
                                        .overflow_clip()
                                        .bg(STAGE_WELL_BG)
                                },
                            ) {
                                Node(
                                    test_id: "stage-canvas",
                                    aria: AriaProps::new().label("Live media-fit clipped viewport stage"),
                                    with: vp_canvas_mod,
                                    style: move || {
                                        let e = eval_memo.get();
                                        TypedStyle::new().width_px(e.container_w).height_px(e.container_h)
                                    },
                                )
                                Node(
                                    test_id: "stage-dst-rect",
                                    style: move || {
                                        let p = eval_memo.get().placement;
                                        TypedStyle::new()
                                            .position_absolute()
                                            .inset_left_px(p.dst_x)
                                            .inset_top_px(p.dst_y)
                                            .width_px(p.dst_w)
                                            .height_px(p.dst_h)
                                            .border(2.0, ACCENT_CYAN)
                                    },
                                )
                            }
                        }
                    }

                    // Right: Source Frame & Active Crop Window + Unclipped & Decoded readouts
                    Node(
                        style: move || {
                            let t = use_theme();
                            TypedStyle::col()
                                .width_px(388.0)
                                .height_px(292.0)
                                .padding(10.0)
                                .gap(8.0)
                                .radius(10.0)
                                .bg(t.surface.raised)
                                .border(1.0, t.border.default)
                        },
                    ) {
                        Text(
                            move || {
                                let e = eval_memo.get();
                                format!("Source Frame ({}x{}) · src_rect crop window", e.nat_w, e.nat_h)
                            },
                            test_id: "source-map-caption",
                            style: move || TypedStyle::new().font_size(12.0).font_weight(600).color(use_theme().text.primary),
                        )
                        Node(
                            style: TypedStyle::col()
                                .width_pct(100.0)
                                .height_px(152.0)
                                .align_items(FlexAlign::Center)
                                .justify_content(FlexJustify::Center)
                                .radius(8.0)
                                .bg(STAGE_DARK_WELL),
                        ) {
                            Node(
                                test_id: "source-map-frame",
                                style: move || {
                                    let m = eval_memo.get().source_map;
                                    TypedStyle::new()
                                        .position_relative()
                                        .width_px(m.map_w)
                                        .height_px(m.map_h)
                                        .overflow_clip()
                                        .bg(STAGE_WELL_BG)
                                },
                            ) {
                                Node(
                                    test_id: "source-map-canvas",
                                    aria: AriaProps::new().label("Uncropped source frame with active src_rect window"),
                                    with: map_canvas_mod,
                                    style: move || {
                                        let m = eval_memo.get().source_map;
                                        TypedStyle::new().width_px(m.map_w).height_px(m.map_h)
                                    },
                                )
                                Node(
                                    test_id: "source-crop-rect",
                                    style: move || {
                                        let m = eval_memo.get().source_map;
                                        TypedStyle::new()
                                            .position_absolute()
                                            .inset_left_px(m.crop_x)
                                            .inset_top_px(m.crop_y)
                                            .width_px(m.crop_w)
                                            .height_px(m.crop_h)
                                            .border(2.0, ACCENT_CYAN)
                                    },
                                )
                            }
                        }

                        Node(
                            style: TypedStyle::col()
                                .width_pct(100.0)
                                .padding_xy(10.0, 8.0)
                                .gap(5.0)
                                .radius(8.0)
                                .bg(STAGE_DARK_WELL),
                        ) {
                            Text(
                                move || {
                                    let u = eval_memo.get().unclipped_rect;
                                    format!("Unclipped: x={:.1} y={:.1} w={:.1} h={:.1}", u[0], u[1], u[2], u[3])
                                },
                                test_id: "telemetry-unclipped",
                                style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                            )
                            Text(
                                move || {
                                    let e = eval_memo.get();
                                    format!(
                                        "Decoded: {}x{} · Sampling: {} (exact={} minify={})",
                                        e.dec_w,
                                        e.dec_h,
                                        resolved_sampling_label(e.resolved_sampling),
                                        e.is_exact,
                                        e.is_minifying,
                                    )
                                },
                                test_id: "telemetry-decoded",
                                style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.primary),
                            )
                            Text(
                                move || {
                                    let sp = eval_memo.get().scaled_placement;
                                    format!("Scaled src: ({:.1}, {:.1}) {:.1}x{:.1}", sp.src_x, sp.src_y, sp.src_w, sp.src_h)
                                },
                                test_id: "telemetry-scaled-src",
                                style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                            )
                        }
                    }
                }

                // Live Telemetry & Invariants Strip
                Node(
                    test_id: "telemetry-strip",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .width_pct(100.0)
                            .padding_xy(12.0, 9.0)
                            .gap(6.0)
                            .radius(10.0)
                            .bg(t.surface.raised)
                            .border(1.0, t.border.default)
                    },
                ) {
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(10.0),
                    ) {
                        Text(
                            move || {
                                let p = eval_memo.get().placement;
                                format!("src_rect: ({:.1}, {:.1}) {:.1}x{:.1}", p.src_x, p.src_y, p.src_w, p.src_h)
                            },
                            test_id: "telemetry-src-rect",
                            style: move || TypedStyle::new().font_size(12.0).font_weight(600).color(use_theme().text.primary),
                        )
                        Text(
                            move || {
                                let p = eval_memo.get().placement;
                                format!("dst_rect: ({:.1}, {:.1}) {:.1}x{:.1}", p.dst_x, p.dst_y, p.dst_w, p.dst_h)
                            },
                            test_id: "telemetry-dst-rect",
                            style: move || TypedStyle::new().font_size(12.0).font_weight(600).color(use_theme().text.primary),
                        )
                        Text(
                            move || {
                                let e = eval_memo.get();
                                let kind = if e.is_stretched { "non-uniform" } else { "uniform" };
                                format!("Scale: {:.3}x x {:.3}x ({kind})", e.scale_x, e.scale_y)
                            },
                            test_id: "telemetry-scale",
                            style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.secondary),
                        )
                    }
                    Node(
                        style: TypedStyle::row()
                            .width_pct(100.0)
                            .justify_content(FlexJustify::SpaceBetween)
                            .flex_wrap(FlexWrap::Wrap)
                            .gap(10.0),
                    ) {
                        Text(
                            move || {
                                let e = eval_memo.get();
                                let (ax, ay) = e.params.anchor.normalized();
                                format!("Status: Clipped={} · Letterboxed={} · Anchor=({:.2}, {:.2})", e.is_clipped, e.is_letterboxed, ax, ay)
                            },
                            test_id: "telemetry-status",
                            style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                        )
                        Text(
                            move || {
                                if eval_memo.get().invariants_ok {
                                    "Invariants: PASS (dst<=vp, src<=nat, finite, aspect, parse)"
                                } else {
                                    "Invariants: FAIL"
                                }
                            },
                            test_id: "telemetry-invariants",
                            style: move || TypedStyle::new().font_size(11.0).font_weight(600).color(ACCENT_CYAN),
                        )
                    }
                }
            }
        }
    }
}
