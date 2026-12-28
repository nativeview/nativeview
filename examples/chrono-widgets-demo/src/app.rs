//! Full `native-view-engine` (`view!`, `TypedStyle`, Taffy Flexbox, `nv.motion` infinite
//! `@keyframes`, `nv.chrono.effect`, `nv.gauge`, `nv.progress`, `nv.canvas`, `nv.widget.action`,
//! `nv.link`) widgets compiled straight into iOS 27 `.chrono-timeline` archives.

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_canvas::{Canvas, DrawList};
use nativeview_gauge::{Gauge, GaugeStyle};
use nativeview_hash::Key64;
use nativeview_linking::Link;
use nativeview_motion::{
    write_animations, AnimationDirection, AnimationSpec, EasingCurve, KeyframeStep,
};
use nativeview_progress::Progress;
use nativeview_store::{NodeId, Rgba, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::paint::{
    BackgroundFill, GradientStop as TableGradStop, LinearGradient, RadialGradient,
};
use nativeview_tables::tables::{BackgroundFillRes, CornerCurve, Overflow, Visual};
use nativeview_view::{table_fn, view, Modifier, View};
use nativeview_widgets::tables::{WidgetAction, WidgetActionCodec, WidgetActionPayload};
use nativeview_widgets_chrono_archive::{
    ChronoAppHost, ChronoCompileOptions, ChronoEffect, ChronoError,
};

use crate::model::DemoState;

/// Compiles the requested widget kind (`holo_studio`, `live_glass`, `metaballs`) into the
/// staging `.chrono-timeline` template using full NativeView `view!` + Taffy layout.
pub fn compile_widget_archive(
    kind: &str,
    dummy_archive: &[u8],
    state: &DemoState,
) -> Result<Vec<u8>, ChronoError> {
    let st = state.clone();
    let opts = |url: &str| ChronoCompileOptions {
        stable_id_seed: Key64::of(kind).0,
        widget_url: Some(url.into()),
    };
    match kind {
        "live_glass" => {
            let mut host = ChronoAppHost::from_view(164.333_33, 164.333_33, 3.0, move || {
                build_live_glass_widget(st.clone())
            });
            host.splice_into_archive(dummy_archive, opts("nvchrono://live-glass"))
        }
        "metaballs" => {
            let mut host = ChronoAppHost::from_view(164.333_33, 164.333_33, 3.0, move || {
                build_metaballs_widget(st.clone())
            });
            host.splice_into_archive(dummy_archive, opts("nvchrono://metaballs"))
        }
        _ => {
            let mut host = ChronoAppHost::from_view(349.666_66, 164.333_33, 3.0, move || {
                build_holo_studio_widget(st.clone())
            });
            host.splice_into_archive(dummy_archive, opts("nvchrono://holo-studio"))
        }
    }
}

/// Attaches a `WidgetAction` row carrying `(action_id, payload)` for `ArchivableButtonAppIntentModifier`.
fn button_action_mod(action_id: &'static str, payload: &'static str) -> impl Modifier {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.set(node, WidgetAction::ACTION_ID, Key64::of(action_id).0);
        tx.set(node, WidgetAction::ACTION_SCHEMA_HASH, Key64::of(action_id).0);
        tx.set(node, WidgetAction::ACTION_FLAGS, nativeview_widgets::WidgetActionFlags::EMPTY);
        tx.set(node, WidgetAction::CODEC, WidgetActionCodec::NvCodec);
        tx.set_str(node, WidgetAction::ROUTE, action_id);
        let res = WidgetActionPayload::new(payload.as_bytes().to_vec());
        tx.set_resource(node, WidgetAction::PAYLOAD, Some(&res));
    })
}

/// Attaches an `nv.link` deep-link hotspot (`ArchivableLinkModifier`).
fn link_mod(href: &'static str) -> impl Modifier {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.set_str(node, Link::HREF, href);
    })
}

/// Writes a linear gradient `BackgroundFillRes` onto `Visual::BACKGROUND_FILL`.
fn write_linear_grad(tx: &mut Transaction<'_>, node: NodeId, angle_deg: f32, stops: &[(f32, Rgba)]) {
    let gstops: Vec<TableGradStop> = stops
        .iter()
        .map(|&(position, color)| TableGradStop::new(
            position,
            ColorRgba::rgba(color.r(), color.g(), color.b(), color.a()),
        ))
        .collect();
    let fill = BackgroundFillRes(BackgroundFill::Linear(LinearGradient::new(angle_deg, gstops)));
    tx.set_resource(node, Visual::BACKGROUND_FILL, Some(&fill));
    tx.set(node, Visual::CORNER_CURVE, CornerCurve::Continuous);
}

/// Attaches an infinite continuous `nv.motion` `@keyframes` offset animation (Effect tag 11).
fn infinite_float_mod(
    id: &'static str,
    dx_from: f32,
    dy_from: f32,
    dx_to: f32,
    dy_to: f32,
    duration_ms: u32,
) -> impl Modifier {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        let spec = AnimationSpec::new(
            id,
            duration_ms,
            [
                KeyframeStep::at(0.0).translate_x(dx_from).translate_y(dy_from),
                KeyframeStep::at(1.0).translate_x(dx_to).translate_y(dy_to),
            ],
        )
        .easing(EasingCurve::EaseInOut)
        .infinite()
        .direction(AnimationDirection::Alternate);
        write_animations(tx, node, &[spec]);
    })
}

/// 1. Medium Widget: "NV Holo Studio" — full NativeView Flexbox app with 3D `CATransform3D` `m34`
/// levitating holographic pass, live metrics tab (Gauge + Progress + Canvas bars), and interactive
/// AppIntent buttons.
fn build_holo_studio_widget(state: DemoState) -> impl View {
    let tab_label = if state.holo_tab == 0 { "Metrics" } else { "3D Pass" };
    let show_metrics = state.holo_tab == 1;

    let root_style = TypedStyle::new()
        .flex_row()
        .width_pct(100.0)
        .height_pct(100.0)
        .padding(14.0)
        .gap(12.0)
        .align_items(FlexAlign::Center)
        .background(ColorRgba::rgba(18, 20, 44, 255));

    let left_col = TypedStyle::new()
        .flex_col()
        .flex_grow(1.0)
        .height_pct(100.0)
        .align_items(FlexAlign::FlexStart)
        .justify_content(FlexJustify::SpaceBetween);

    let badge_style = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .padding_xy(8.0, 3.0)
        .border_radius(10.0)
        .background(ColorRgba::rgba(62, 46, 98, 210));

    let badge_text = TypedStyle::new()
        .font_size(9.5)
        .font_weight(600)
        .color(ColorRgba::rgba(226, 206, 255, 255));

    let title_style = TypedStyle::new()
        .font_size(16.5)
        .font_weight(700)
        .color(ColorRgba::rgba(255, 255, 255, 255));

    let subtitle_style = TypedStyle::new()
        .font_size(10.5)
        .font_weight(400)
        .color(ColorRgba::rgba(184, 192, 224, 235));

    let btn_row = TypedStyle::new().flex_row().gap(6.0).align_items(FlexAlign::Center);

    let mint_btn = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .padding_xy(10.0, 6.0)
        .border_radius(14.0)
        .background(ColorRgba::rgba(236, 72, 153, 255));

    let tab_btn = TypedStyle::new()
        .flex_row()
        .align_items(FlexAlign::Center)
        .justify_content(FlexJustify::Center)
        .padding_xy(8.0, 6.0)
        .border_radius(14.0)
        .background(ColorRgba::rgba(45, 52, 92, 240));

    let btn_text = TypedStyle::new()
        .font_size(10.5)
        .font_weight(700)
        .color(ColorRgba::rgba(255, 255, 255, 255));

    let edition_num = state.edition;
    let root_grad_mod = table_fn(|tx: &mut Transaction<'_>, node: NodeId| {
        write_linear_grad(
            tx,
            node,
            135.0,
            &[
                (0.0, Rgba::new(16, 18, 42, 255)),
                (1.0, Rgba::new(28, 22, 58, 255)),
            ],
        );
    });

    view! {
        Node(style: root_style, with: root_grad_mod) {
            Node(style: left_col) {
                Node(style: badge_style, with: link_mod("nvchrono://holo-studio/docs")) {
                    Node(style: badge_text) { Text("Tag 22 · CATransform3D") }
                }
                Node(style: TypedStyle::new().flex_col().gap(3.0)) {
                    Node(style: title_style) { Text("3D Floating Pass") }
                    Node(style: subtitle_style) { Text("NativeView Flexbox + m34 + 120fps loop") }
                }
                Node(style: btn_row) {
                    Node(style: mint_btn, with: button_action_mod("mint_edition", "1")) {
                        Node(style: btn_text.clone()) { Text("★ Mint +1") }
                    }
                    Node(style: tab_btn, with: button_action_mod("switch_tab", "toggle")) {
                        Node(style: btn_text) { Text(tab_label) }
                    }
                }
            }
            if show_metrics {
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .width_px(134.0)
                        .height_px(124.0)
                        .padding(10.0)
                        .gap(6.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .border_radius(18.0)
                        .background(ColorRgba::rgba(28, 34, 68, 255))
                        .border(1.0, ColorRgba::rgba(120, 150, 255, 80))
                ) {
                    Node(style: TypedStyle::new().flex_row().align_items(FlexAlign::Center).gap(8.0)) {
                        Node(
                            style: TypedStyle::new().width_px(38.0).height_px(38.0),
                            with: table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
                                let pct = ((edition_num % 10) as f32 + 2.0) / 12.0;
                                tx.set(node, Gauge::VALUE, pct);
                                tx.set(node, Gauge::MIN, 0.0);
                                tx.set(node, Gauge::MAX, 1.0);
                                tx.set(node, Gauge::STYLE, GaugeStyle::Circular);
                                tx.set(node, Gauge::TINT, Some(Rgba::new(56, 189, 248, 255)));
                            })
                        ) {}
                        Node(style: TypedStyle::new().flex_col().gap(2.0)) {
                            Node(style: TypedStyle::new().font_size(10.0).font_weight(700).color(ColorRgba::rgba(240, 244, 255, 255))) {
                                Text("NV GPU")
                            }
                            Node(style: TypedStyle::new().font_size(9.0).color(ColorRgba::rgba(148, 163, 184, 255))) {
                                Text(format!("VIP #{edition_num:02}"))
                            }
                        }
                    }
                    Node(
                        style: TypedStyle::new().width_pct(100.0).height_px(8.0),
                        with: table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
                            tx.set(node, Progress::VALUE, ((edition_num % 8) as f32 + 2.0) / 10.0);
                            tx.set(node, Progress::TOTAL, 1.0);
                            tx.set(node, Progress::TINT, Some(Rgba::new(236, 72, 153, 255)));
                        })
                    ) {}
                    Node(
                        style: TypedStyle::new().width_pct(100.0).height_px(34.0),
                        with: table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
                            let dl = DrawList::record(|r| {
                                let vals = [0.42f32, 0.78, 0.56, 0.94, 0.68, 0.88];
                                for (i, v) in vals.iter().enumerate() {
                                    let bh = 32.0 * v;
                                    r.fill_rounded_rect(
                                        (i as f32) * 18.0,
                                        32.0 - bh,
                                        12.0,
                                        bh,
                                        3.0,
                                        ColorRgba::rgba(129, 140, 248, 240),
                                    );
                                }
                            });
                            tx.set_resource(node, Canvas::DRAW_LIST, Some(&dl));
                        })
                    ) {}
                }
            } else {
                Node(
                    style: TypedStyle::new()
                        .flex_col()
                        .width_px(134.0)
                        .height_px(124.0)
                        .padding(12.0)
                        .justify_content(FlexJustify::SpaceBetween)
                        .border_radius(18.0)
                        .border(1.2, ColorRgba::rgba(255, 255, 255, 95)),
                    with: table_fn(|tx: &mut Transaction<'_>, node: NodeId| {
                        write_linear_grad(
                            tx,
                            node,
                            135.0,
                            &[
                                (0.0, Rgba::new(139, 92, 246, 255)),
                                (0.55, Rgba::new(236, 72, 153, 255)),
                                (1.0, Rgba::new(251, 146, 60, 255)),
                            ],
                        );
                        ChronoEffect::perspective_3d(-1.0 / 320.0, 0.0, -26.0).apply_to(tx, node);
                        let float_spec = AnimationSpec::new(
                            "holo_float",
                            2_600,
                            [
                                KeyframeStep::at(0.0).translate_y(-5.0),
                                KeyframeStep::at(1.0).translate_y(5.0),
                            ],
                        )
                        .easing(EasingCurve::EaseInOut)
                        .infinite()
                        .direction(AnimationDirection::Alternate);
                        write_animations(tx, node, &[float_spec]);
                    })
                ) {
                    Node(style: TypedStyle::new().font_size(8.5).font_weight(700).color(ColorRgba::rgba(255, 240, 250, 220))) {
                        Text("HOLO PASS · 2027")
                    }
                    Node(style: TypedStyle::new().font_size(22.0).font_weight(800).color(ColorRgba::rgba(255, 255, 255, 255))) {
                        Text(format!("VIP #{edition_num:02}"))
                    }
                    Node(style: TypedStyle::new().font_size(8.5).font_weight(600).color(ColorRgba::rgba(255, 236, 242, 210))) {
                        Text("CATransform3D m34")
                    }
                }
            }
        }
    }
}

/// Writes a soft radial-gradient glowing orb fill (smooth feathered edge, zero aliasing).
fn write_radial_orb(tx: &mut Transaction<'_>, node: NodeId, core: ColorRgba) {
    let mid = ColorRgba::rgba(core.r, core.g, core.b, 185);
    let edge = ColorRgba::rgba(core.r, core.g, core.b, 0);
    let fill = BackgroundFillRes(BackgroundFill::Radial(RadialGradient::new(
        0.5,
        0.5,
        1.0,
        vec![
            TableGradStop::new(0.0, core),
            TableGradStop::new(0.52, mid),
            TableGradStop::new(1.0, edge),
        ],
    )));
    tx.set_resource(node, Visual::BACKGROUND_FILL, Some(&fill));
}

/// 2. Small Widget: "NV Live Glass" — flicker-free Apple Liquid Glass (`CABackdropLayer`
/// with opaque dithered blur + saturation boost + meniscus sheen + directional specular bevel rim)
/// floating over soft radial-glow drifting orbs.
fn build_live_glass_widget(state: DemoState) -> impl View {
    let btn_label = format!("✦ Refract #{}", state.refract_count);
    let palette = state.refract_count % 3;
    let (orb1_c, orb2_c, orb3_c) = match palette {
        1 => (
            ColorRgba::rgba(56, 189, 248, 255),
            ColorRgba::rgba(168, 85, 247, 255),
            ColorRgba::rgba(251, 146, 60, 255),
        ),
        2 => (
            ColorRgba::rgba(52, 211, 153, 255),
            ColorRgba::rgba(59, 130, 246, 255),
            ColorRgba::rgba(244, 63, 94, 255),
        ),
        _ => (
            ColorRgba::rgba(244, 63, 94, 255),
            ColorRgba::rgba(56, 189, 248, 255),
            ColorRgba::rgba(52, 211, 153, 255),
        ),
    };

    let root_style = TypedStyle::new()
        .flex_col()
        .width_pct(100.0)
        .height_pct(100.0)
        .padding(12.0)
        .justify_content(FlexJustify::SpaceBetween)
        .background(ColorRgba::rgba(14, 13, 34, 255));

    let glass_mod = table_fn(|tx: &mut Transaction<'_>, node: NodeId| {
        // Real Apple iOS 26/27 GPU Liquid Glass (`Effect` tag 24 `SDFLayer` + `CASDFGlassDisplacementEffect`
        // + `displacementMap` + `chromaticAberrationMap` + dual `CASDFGlassHighlightEffect`).
        // Light blur (6.0 pt) lets the edge optical refraction & chromatic dispersion shine crisply!
        ChronoEffect::live_glass(6.0, 0.5).apply_to(tx, node);
    });

    let root_bg_mod = table_fn(|tx: &mut Transaction<'_>, node: NodeId| {
        tx.set(node, Visual::OVERFLOW_X, Overflow::Hidden);
        tx.set(node, Visual::OVERFLOW_Y, Overflow::Hidden);
        write_linear_grad(
            tx,
            node,
            145.0,
            &[
                (0.0, Rgba::new(14, 12, 34, 255)),
                (0.55, Rgba::new(26, 18, 56, 255)),
                (1.0, Rgba::new(12, 16, 38, 255)),
            ],
        );
    });

    let orb1_mod = table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        write_radial_orb(tx, node, orb1_c);
        let spec = AnimationSpec::new(
            "glass_orb_1",
            3_600,
            [
                KeyframeStep::at(0.0).translate_x(-8.0).translate_y(-6.0),
                KeyframeStep::at(1.0).translate_x(18.0).translate_y(12.0),
            ],
        )
        .easing(EasingCurve::EaseInOut)
        .infinite()
        .direction(AnimationDirection::Alternate);
        write_animations(tx, node, &[spec]);
    });

    let orb2_mod = table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        write_radial_orb(tx, node, orb2_c);
        let spec = AnimationSpec::new(
            "glass_orb_2",
            4_200,
            [
                KeyframeStep::at(0.0).translate_x(12.0).translate_y(-8.0),
                KeyframeStep::at(1.0).translate_x(-14.0).translate_y(14.0),
            ],
        )
        .easing(EasingCurve::EaseInOut)
        .infinite()
        .direction(AnimationDirection::Alternate);
        write_animations(tx, node, &[spec]);
    });

    let orb3_mod = table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        write_radial_orb(tx, node, orb3_c);
        let spec = AnimationSpec::new(
            "glass_orb_3",
            3_000,
            [
                KeyframeStep::at(0.0).scale_x(0.88).scale_y(0.88),
                KeyframeStep::at(1.0).scale_x(1.18).scale_y(1.18),
            ],
        )
        .easing(EasingCurve::EaseInOut)
        .infinite()
        .direction(AnimationDirection::Alternate);
        write_animations(tx, node, &[spec]);
    });

    view! {
        Node(style: root_style, with: root_bg_mod) {
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(2.0)
                    .inset_top_px(8.0)
                    .width_px(92.0)
                    .height_px(92.0)
                    .border_radius(46.0),
                with: orb1_mod
            ) {}
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(44.0)
                    .inset_top_px(24.0)
                    .width_px(88.0)
                    .height_px(88.0)
                    .border_radius(44.0),
                with: orb2_mod
            ) {}
            Node(
                style: TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(86.0)
                    .inset_top_px(2.0)
                    .width_px(76.0)
                    .height_px(76.0)
                    .border_radius(38.0),
                with: orb3_mod
            ) {}
            Node(
                style: TypedStyle::new()
                    .flex_col()
                    .width_px(108.0)
                    .height_px(96.0)
                    .padding(12.0)
                    .justify_content(FlexJustify::Center)
                    .border_radius(22.0),
                with: glass_mod
            ) {
                Node(style: TypedStyle::new().font_size(15.0).font_weight(700).color(ColorRgba::rgba(255, 255, 255, 255))) {
                    Text("Live\nGlass")
                }
            }
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .width_pct(100.0)
                    .padding_xy(10.0, 7.0)
                    .justify_content(FlexJustify::Center)
                    .align_items(FlexAlign::Center)
                    .border_radius(16.0)
                    .background(ColorRgba::rgba(255, 255, 255, 250)),
                with: button_action_mod("cycle_refract", "next")
            ) {
                Node(style: TypedStyle::new().font_size(11.0).font_weight(700).color(ColorRgba::rgba(18, 20, 36, 255))) {
                    Text(btn_label)
                }
            }
        }
    }
}

/// 3. Small Widget: "NV Liquid Metaballs" — real-time 60/120fps `CompositingGroup` + `CAFilter`
/// Gaussian blur + `AlphaThreshold` (Filter tag 21) snapping moving alpha fields.
fn build_metaballs_widget(state: DemoState) -> impl View {
    let btn_label = format!("✦ Metaball #{}", state.metaball_count);
    let accent = match state.metaball_count % 3 {
        1 => ColorRgba::rgba(244, 63, 94, 255),
        2 => ColorRgba::rgba(168, 85, 247, 255),
        _ => ColorRgba::rgba(14, 165, 233, 255),
    };

    let root_style = TypedStyle::new()
        .flex_col()
        .width_pct(100.0)
        .height_pct(100.0)
        .padding(12.0)
        .justify_content(FlexJustify::SpaceBetween)
        .background(ColorRgba::rgba(12, 16, 26, 255));

    let metaball_mod = table_fn(|tx: &mut Transaction<'_>, node: NodeId| {
        ChronoEffect::metaball_group(11.0, 0.5).apply_to(tx, node);
    });

    view! {
        Node(style: root_style) {
            Node(
                style: TypedStyle::new()
                    .width_pct(100.0)
                    .height_px(96.0),
                with: metaball_mod
            ) {
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(46.0)
                        .inset_top_px(26.0)
                        .width_px(46.0)
                        .height_px(46.0)
                        .border_radius(23.0)
                        .background(ColorRgba::rgba(56, 189, 248, 255)),
                    with: infinite_float_mod("meta_a", -24.0, -4.0, 22.0, 6.0, 2200)
                ) {}
                Node(
                    style: TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(54.0)
                        .inset_top_px(32.0)
                        .width_px(34.0)
                        .height_px(34.0)
                        .border_radius(17.0)
                        .background(ColorRgba::rgba(56, 189, 248, 255)),
                    with: infinite_float_mod("meta_b", 26.0, 6.0, -24.0, -6.0, 2200)
                ) {}
            }
            Node(
                style: TypedStyle::new()
                    .flex_row()
                    .width_pct(100.0)
                    .padding_xy(10.0, 7.0)
                    .justify_content(FlexJustify::Center)
                    .align_items(FlexAlign::Center)
                    .border_radius(16.0)
                    .background(accent),
                with: button_action_mod("cycle_metaball", "next")
            ) {
                Node(style: TypedStyle::new().font_size(11.0).font_weight(700).color(ColorRgba::rgba(255, 255, 255, 255))) {
                    Text(btn_label)
                }
            }
        }
    }
}
