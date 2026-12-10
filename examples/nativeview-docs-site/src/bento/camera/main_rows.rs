//! Middle & bottom Apple Keynote mosaic tiles (Tiles 5–12):
//! Focal length ladder, dead-center multi-lens centerpiece, zoom capsule, Center Stage,
//! Portrait & Studio Light, P010 pixel formats, floating aperture ruler, and AF reticle.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, BoxShadow, TextAlign};
use nativeview_ui::{use_theme, with_alpha};
use nativeview_view::{AnyView, AriaProps, Node, Text};

use crate::bento::BentoPalette;
use crate::bento::camera::art::{
    icon_af_reticle, icon_center_stage, icon_portrait, minimal_exposure_ruler,
};
use crate::bento::camera::lens::camera_plateau_hardware;
use crate::bento::camera::top_row::with_docs_nav;
use crate::bento::camera::{
    ACCENT, CameraSignals, FOCUS_PRESETS, ZOOM_PRESETS, map_demo_view_to_sensor_norm,
};
use crate::bento::primitives::{
    TileGlow, bento_svg_reactive, mosaic_label, mosaic_sublabel, mosaic_tile,
};

/// Tile 5 (`col 1..3, row 3..6`): Tall skinny focal-length ladder (`13/24/48/120 mm`).
pub(super) fn build_focal_tower_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let rungs: Vec<AnyView> = ZOOM_PRESETS
        .iter()
        .enumerate()
        .map(|(i, (_, mm, _, _, _))| {
            let mm = *mm;
            AnyView::new(
                Node::new()
                    .test_id(format!("camera-bento-focal-{i}"))
                    .aria(AriaProps::new().role(AriaRole::Button).label(format!("{mm}mm lens")))
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.zoom_idx.set(i);
                    })
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let active = sig.zoom_idx.get() == i;
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .padding_y(if is_marketing { 5.0 } else { 3.5 })
                            .radius(10.0)
                            .bg(if active { p.accent_soft } else { ColorRgba::TRANSPARENT })
                            .border(
                                1.0,
                                if active { p.accent_border } else { ColorRgba::TRANSPARENT },
                            )
                    })
                    .child(Text(mm).style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let active = sig.zoom_idx.get() == i;
                        TypedStyle::new()
                            .font_size(if active {
                                if is_marketing { 30.0 } else { 22.0 }
                            } else if is_marketing {
                                22.0
                            } else {
                                16.0
                            })
                            .font_weight(if active { 800 } else { 600 })
                            .letter_spacing(-1.0)
                            .color(if active { p.accent } else { p.ink_muted })
                    })),
            )
        })
        .collect();

    let tile = mosaic_tile(
        "camera-bento-focal-tower",
        ACCENT,
        TileGlow::None,
        (1, 3),
        (3, 6),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .width_pct(100.0)
                            .flex_1()
                            .flex_col()
                            .justify_content(FlexJustify::Center)
                            .gap(if is_marketing { 6.0 } else { 4.0 }),
                    )
                    .children(rungs),
            ),
            mosaic_label("Multi-cam", if is_marketing { 12.5 } else { 10.5 }, ACCENT),
            mosaic_sublabel("mm lenses", if is_marketing { 10.5 } else { 9.0 }, ACCENT),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/devices-and-formats",
        "Devices and Formats guide",
        "camera-devices",
        "bento-camera-devices",
    )
}

/// Tile 6 (`col 3..9, row 3..6`): DEAD-CENTER sculptural multi-element Pro Camera Plateau.
pub(super) fn build_centerpiece_lens_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let scale = if is_marketing { 0.98 } else { 0.72 };
    let tile = mosaic_tile(
        "camera-bento-hero",
        ACCENT,
        TileGlow::None,
        (3, 9),
        (3, 6),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .test_id("camera-bento-torch")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Toggle camera flash torch"))
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.torch_on.set(!sig.torch_on.get());
                    })
                    .style(
                        TypedStyle::new()
                            .flex_1()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center),
                    )
                    .child(camera_plateau_hardware(scale, Some(sig.torch_on), false)),
            ),
            AnyView::new(
                Node::new()
                    .style(
                        TypedStyle::new()
                            .flex_col()
                            .align_items(FlexAlign::Center)
                            .gap(2.0),
                    )
                    .child(Text("nativeview-camera").style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .font_size(if is_marketing { 21.0 } else { 16.0 })
                            .font_weight(700)
                            .letter_spacing(-0.5)
                            .color(p.ink)
                    }))
                    .child(
                        Text(move || {
                            let (_, mm, ap, _, _) = ZOOM_PRESETS[sig.zoom_idx.get()];
                            let torch = if sig.torch_on.get() { " · Torch On" } else { "" };
                            format!("CameraPreviewTable · {mm}mm {ap}{torch}")
                        })
                        .style(move || {
                            let theme = use_theme();
                            let p = BentoPalette::resolve(&theme, ACCENT);
                            TypedStyle::new()
                                .font_size(if is_marketing { 12.0 } else { 10.0 })
                                .font_weight(500)
                                .color(p.ink_muted)
                        }),
                    ),
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/preview-and-coordinates",
        "Camera Preview and Coordinates guide",
        "camera-preview",
        "bento-camera-preview",
    )
}

/// Tile 7 (`col 9..13, row 3..4`): Apple iPhone Camera-style `.5  1×  2×  5×` sculpted zoom capsule.
pub(super) fn build_zoom_capsule_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let btn_d = if is_marketing { 44.0 } else { 32.0 };
    let pills: Vec<AnyView> = ZOOM_PRESETS
        .iter()
        .enumerate()
        .map(|(i, (label, _, _, _, _))| {
            let label = *label;
            AnyView::new(
                Node::new()
                    .test_id(format!("camera-bento-zoom-{i}"))
                    .aria(AriaProps::new().role(AriaRole::Button).label(label))
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.zoom_idx.set(i);
                    })
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let active = sig.zoom_idx.get() == i;
                        TypedStyle::new()
                            .width_px(btn_d)
                            .height_px(btn_d)
                            .radius(999.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .bg(if active {
                                p.capsule_active
                            } else {
                                ColorRgba::TRANSPARENT
                            })
                            .box_shadows(if active {
                                vec![BoxShadow::new(
                                    0.0,
                                    4.0,
                                    10.0,
                                    BentoPalette::shadow(p.shadow_black, 70),
                                )]
                            } else {
                                Vec::new()
                            })
                    })
                    .child(Text(label).style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let active = sig.zoom_idx.get() == i;
                        TypedStyle::new()
                            .font_size(if active {
                                if is_marketing { 15.0 } else { 11.5 }
                            } else if is_marketing {
                                13.5
                            } else {
                                10.5
                            })
                            .font_weight(700)
                            .color(if active {
                                p.stage_accent
                            } else {
                                p.ink_muted
                            })
                    })),
            )
        })
        .collect();

    let tile = mosaic_tile(
        "camera-bento-zoom",
        ACCENT,
        TileGlow::None,
        (9, 13),
        (3, 4),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        TypedStyle::new()
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .gap(if is_marketing { 12.0 } else { 6.0 })
                            .padding_xy(if is_marketing { 10.0 } else { 6.0 }, 5.0)
                            .radius(999.0)
                            .bg(p.capsule_track)
                            .box_shadows([BoxShadow::new(
                                0.0,
                                2.0,
                                6.0,
                                BentoPalette::shadow(p.shadow_black, if p.is_dark { 120 } else { 24 }),
                            )
                            .inset()])
                    })
                    .children(pills),
            ),
            mosaic_label("Smooth ramp_zoom", if is_marketing { 12.5 } else { 10.5 }, ACCENT),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/controls-and-effects",
        "Smooth ramp_zoom controls guide",
        "camera-controls",
        "bento-camera-zoom",
    )
}

/// Tile 8 (`col 9..11, row 4..6`): Square iconic `Center Stage` emblem tile.
pub(super) fn build_center_stage_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let badge_d = if is_marketing { 68.0 } else { 48.0 };
    let icon_d = if is_marketing { 34.0 } else { 24.0 };
    let tile = mosaic_tile(
        "camera-bento-center-stage",
        ACCENT,
        TileGlow::Cyan,
        (9, 11),
        (4, 6),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .test_id("camera-bento-fx-center")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Center Stage"))
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.center_stage.set(!sig.center_stage.get());
                    })
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let on = sig.center_stage.get();
                        TypedStyle::new()
                            .width_px(badge_d)
                            .height_px(badge_d)
                            .radius(999.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .bg(if on {
                                with_alpha(p.secondary, 38)
                            } else {
                                with_alpha(p.ink_muted, 24)
                            })
                            .border(
                                1.5,
                                if on {
                                    with_alpha(p.secondary, 160)
                                } else {
                                    with_alpha(p.ink_muted, 70)
                                },
                            )
                    })
                    .child(bento_svg_reactive((None, Some(icon_d)), icon_d, move |theme| {
                        let p = BentoPalette::resolve(theme, ACCENT);
                        let c = if sig.center_stage.get() { p.secondary } else { p.ink_muted };
                        (icon_center_stage(), Some(c))
                    })),
            ),
            mosaic_label("Center Stage", if is_marketing { 14.0 } else { 11.5 }, ACCENT),
            mosaic_sublabel("Auto framing", if is_marketing { 11.0 } else { 9.5 }, ACCENT),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/controls-and-effects",
        "OS Video Effects guide",
        "camera-controls",
        "bento-camera-center-stage",
    )
}

/// Tile 9 (`col 11..13, row 4..6`): Square iconic `Portrait & Studio Light` emblem tile.
pub(super) fn build_portrait_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let badge_d = if is_marketing { 68.0 } else { 48.0 };
    let icon_d = if is_marketing { 34.0 } else { 24.0 };
    let tile = mosaic_tile(
        "camera-bento-portrait",
        ACCENT,
        TileGlow::Amber,
        (11, 13),
        (4, 6),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .test_id("camera-bento-fx-portrait")
                    .aria(AriaProps::new().role(AriaRole::Button).label("Portrait effect"))
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.portrait_on.set(!sig.portrait_on.get());
                    })
                    .style(move || {
                        let theme = use_theme();
                        let p = BentoPalette::resolve(&theme, ACCENT);
                        let on = sig.portrait_on.get();
                        TypedStyle::new()
                            .width_px(badge_d)
                            .height_px(badge_d)
                            .radius(999.0)
                            .flex_row()
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center)
                            .bg(if on {
                                with_alpha(p.accent_solid, 36)
                            } else {
                                with_alpha(p.ink_muted, 24)
                            })
                            .border(
                                1.5,
                                if on {
                                    with_alpha(p.accent, 160)
                                } else {
                                    with_alpha(p.ink_muted, 70)
                                },
                            )
                    })
                    .child(bento_svg_reactive((None, Some(icon_d)), icon_d, move |theme| {
                        let p = BentoPalette::resolve(theme, ACCENT);
                        let c = if sig.portrait_on.get() { p.accent } else { p.ink_muted };
                        (icon_portrait(), Some(c))
                    })),
            ),
            mosaic_label("Portrait", if is_marketing { 14.0 } else { 11.5 }, ACCENT),
            mosaic_sublabel(
                "Studio Light · 8 reactions",
                if is_marketing { 10.5 } else { 9.0 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/controls-and-effects",
        "Portrait, Studio Light and Reactions guide",
        "camera-controls",
        "bento-camera-portrait",
    )
}

/// Tile 10 (`col 1..4, row 6..7`): Giant typographic `P010` 10-bit HDR pixel pipeline tile.
pub(super) fn build_p010_tile(is_marketing: bool, pad: f32, radius: f32) -> Node {
    let tile = mosaic_tile(
        "camera-bento-p010",
        ACCENT,
        TileGlow::None,
        (1, 4),
        (6, 7),
        pad,
        radius,
        vec![
            AnyView::new(Text("P010").style(move || {
                let theme = use_theme();
                let p = BentoPalette::resolve(&theme, ACCENT);
                TypedStyle::new()
                    .font_size(if is_marketing { 42.0 } else { 30.0 })
                    .font_weight(800)
                    .letter_spacing(-1.6)
                    .line_height_ratio(1.0)
                    .color(p.accent)
            })),
            mosaic_sublabel(
                "NV12 · BGRA8 · YUV420_888",
                if is_marketing { 11.0 } else { 9.5 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/frame-processors",
        "Frame pixel formats guide",
        "camera-frames",
        "bento-camera-p010",
    )
}

/// Tile 11 (`col 4..10, row 6..7`): Apple iPhone Camera `f 1.6`-style floating tick ruler strip.
pub(super) fn build_exposure_ruler_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let tile = mosaic_tile(
        "camera-bento-controls",
        ACCENT,
        TileGlow::None,
        (4, 10),
        (6, 7),
        pad,
        radius,
        vec![
            AnyView::new(
                Text(move || {
                    let (_, _, ap, exp, _) = ZOOM_PRESETS[sig.zoom_idx.get()];
                    format!("{ap}   ·   {exp}   ·   5600K")
                })
                .style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(if is_marketing { 13.0 } else { 10.5 })
                        .font_weight(600)
                        .font_family(theme.typography.code.family.css())
                        .text_align(TextAlign::Center)
                        .color(p.ink)
                }),
            ),
            bento_svg_reactive(
                (Some(100.0), None),
                if is_marketing { 30.0 } else { 24.0 },
                move |theme| {
                    let p = BentoPalette::resolve(theme, ACCENT);
                    let (_, _, _, _, ratio) = ZOOM_PRESETS[sig.zoom_idx.get()];
                    (minimal_exposure_ruler(&p, ratio), None)
                },
            ),
            mosaic_sublabel(
                "Manual ISO, Kelvin & AF / AE / AWB locks",
                if is_marketing { 12.0 } else { 10.0 },
                ACCENT,
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/controls-and-effects",
        "Manual exposure, white balance and 3A locks guide",
        "camera-controls",
        "bento-camera-controls",
    )
}

/// Tile 12 (`col 10..13, row 6..7`): Apple `Face ID`-inspired glowing AF/AE focus reticle tile.
pub(super) fn build_focus_reticle_tile(
    sig: CameraSignals,
    is_marketing: bool,
    pad: f32,
    radius: f32,
) -> Node {
    let tile = mosaic_tile(
        "camera-bento-focus",
        ACCENT,
        TileGlow::Amber,
        (10, 13),
        (6, 7),
        pad,
        radius,
        vec![
            AnyView::new(
                Node::new()
                    .test_id("camera-bento-reticle")
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label("Cycle tap-to-focus coordinate"),
                    )
                    .on_press(move |cx| {
                        cx.stop_propagation();
                        sig.focus_idx
                            .set((sig.focus_idx.get() + 1) % FOCUS_PRESETS.len());
                    })
                    .child(bento_svg_reactive(
                        (None, Some(if is_marketing { 64.0 } else { 48.0 })),
                        if is_marketing { 48.0 } else { 36.0 },
                        |theme| {
                            let p = BentoPalette::resolve(theme, ACCENT);
                            (icon_af_reticle(), Some(p.accent))
                        },
                    )),
            ),
            mosaic_label("Tap-to-Focus", if is_marketing { 12.5 } else { 10.5 }, ACCENT),
            AnyView::new(
                Text(move || {
                    let (vx, vy) = FOCUS_PRESETS[sig.focus_idx.get()];
                    let (sx, sy) = map_demo_view_to_sensor_norm(vx, vy);
                    format!("({vx:.2}, {vy:.2}) ↔ ({sx:.2}, {sy:.2})")
                })
                .style(move || {
                    let theme = use_theme();
                    let p = BentoPalette::resolve(&theme, ACCENT);
                    TypedStyle::new()
                        .font_size(if is_marketing { 10.0 } else { 8.5 })
                        .font_family(theme.typography.code.family.css())
                        .color(p.ink_muted)
                }),
            ),
        ],
    );
    with_docs_nav(
        tile,
        is_marketing,
        "/docs/modules/camera/preview-and-coordinates",
        "View to Sensor coordinate transform guide",
        "camera-preview",
        "bento-camera-focus",
    )
}
