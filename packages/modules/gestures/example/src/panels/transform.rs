//! Panel 1: a transform canvas. Pinch, rotation and pan run together
//! (`Simultaneous(Pinch, Rotate, Pan)`); a double tap resets the transform and a single tap,
//! which waits for the double-tap window, toggles the HUD (`Exclusive(DoubleTap, Tap)`).

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::tables::{Display, Overflow, UserSelect};
use nativeview_ui::use_theme;
use nativeview_view::{AnyView, View, view};

use super::chrome::{logged, panel, readout_style};
use crate::state::{CanvasState, GestureLog};

const SOURCE: &str = "Canvas";

/// The stage's gestures, writing into `canvas` and `log`. The activating event already carries
/// the gesture's value (a short trackpad pinch may activate and end without an update), so
/// `on_start` applies it as well as `on_update`.
pub fn canvas_gestures(canvas: LocalSignal<CanvasState>, log: LocalSignal<GestureLog>) -> (Gesture, Gesture) {
    let taps = Gesture::exclusive(
        logged(Gesture::double_tap(), log, SOURCE, Some("DoubleTap"))
            .on_end(move |_| canvas.with_mut(CanvasState::reset)),
        logged(Gesture::tap(), log, SOURCE, None).on_end(move |_| canvas.with_mut(CanvasState::tap)),
    );
    let transform = Gesture::simultaneous3(
        logged(Gesture::pinch(), log, SOURCE, None)
            .on_start(move |e| canvas.with_mut(|c| c.pinch = e.scale))
            .on_update(move |e| canvas.with_mut(|c| c.pinch = e.scale))
            .on_end(move |e| canvas.with_mut(|c| c.pinch = e.scale))
            .on_finalize(move |_| canvas.with_mut(CanvasState::commit_pinch)),
        logged(Gesture::rotate(), log, SOURCE, None)
            .on_start(move |e| canvas.with_mut(|c| c.rotation_deg = e.rotation_rad.to_degrees()))
            .on_update(move |e| canvas.with_mut(|c| c.rotation_deg = e.rotation_rad.to_degrees()))
            .on_end(move |e| canvas.with_mut(|c| c.rotation_deg = e.rotation_rad.to_degrees()))
            .on_finalize(move |_| canvas.with_mut(CanvasState::commit_rotation)),
        logged(Gesture::pan(), log, SOURCE, None)
            .on_start(move |e| canvas.with_mut(|c| c.pan = [e.translation_x, e.translation_y]))
            .on_update(move |e| canvas.with_mut(|c| c.pan = [e.translation_x, e.translation_y]))
            .on_end(move |e| canvas.with_mut(|c| c.pan = [e.translation_x, e.translation_y]))
            .on_finalize(move |_| canvas.with_mut(CanvasState::commit_pan)),
    );
    (taps, transform)
}

fn art_tile(color: fn(&nativeview_ui::Theme) -> ColorRgba, label: &'static str) -> AnyView {
    AnyView::new(view! {
        Node(
            style: move || {
                let t = use_theme();
                TypedStyle::row()
                    .width_px(44.0)
                    .height_px(44.0)
                    .radius(12.0)
                    .align(FlexAlign::Center)
                    .justify(FlexJustify::Center)
                    .bg(color(&t))
            },
        ) {
            Text(label, style: TypedStyle::new().font_size(13.0).font_weight(700).color(ColorRgba::WHITE))
        }
    })
}

pub fn transform_panel(log: LocalSignal<GestureLog>) -> impl View {
    let canvas = LocalSignal::new(CanvasState::default());
    let (taps, transform) = canvas_gestures(canvas, log);
    let tiles = vec![
        art_tile(|t| t.status.danger.solid, "Pi"),
        art_tile(|t| t.status.warning.solid, "Ro"),
        art_tile(|t| t.status.success.solid, "Pa"),
    ];

    let body = AnyView::new(view! {
        Node(style: TypedStyle::col().width_pct(100.0).gap(8.0)) {
            Node(
                test_id: "transform-stage",
                gesture: taps,
                simultaneous_gesture: transform,
                style: move || {
                    let t = use_theme();
                    TypedStyle::col()
                        .position_relative()
                        .user_select(UserSelect::None)
                        .width_pct(100.0)
                        .height_px(250.0)
                        .align(FlexAlign::Center)
                        .justify(FlexJustify::Center)
                        .radius(12.0)
                        .overflow(Overflow::Clip)
                        .border(1.0, t.border.subtle)
                        .bg(t.surface.sunken)
                },
            ) {
                Node(
                    test_id: "transform-art",
                    style: move || {
                        let t = use_theme();
                        let c = canvas.get().current();
                        TypedStyle::col()
                            .width_px(168.0)
                            .height_px(168.0)
                            .padding(16.0)
                            .gap(10.0)
                            .radius(24.0)
                            .justify(FlexJustify::SpaceBetween)
                            .linear_gradient(135.0, vec![
                                GradientStop::new(0.0, t.status.accent.solid),
                                GradientStop::new(1.0, t.status.info.solid),
                            ])
                            .translate(c.dx, c.dy)
                            .scale(c.scale)
                            .rotate(c.angle_deg)
                    },
                ) {
                    Text("Gesture Lab", style: TypedStyle::new().font_size(18.0).font_weight(700).color(ColorRgba::WHITE))
                    Node(style: TypedStyle::row().gap(8.0)) { {tiles} }
                    Text("pinch · rotate · pan", style: TypedStyle::new().font_size(11.0).color(ColorRgba::rgba(255, 255, 255, 210)))
                }
                Node(
                    test_id: "transform-hud",
                    style: move || {
                        let t = use_theme();
                        TypedStyle::col()
                            .position_absolute()
                            .inset_left_px(10.0)
                            .inset_top_px(10.0)
                            .padding_xy(10.0, 6.0)
                            .gap(2.0)
                            .radius(8.0)
                            .bg(t.surface.overlay)
                            .border(1.0, t.border.default)
                            .display(if canvas.get().hud { Display::Flex } else { Display::None })
                    },
                ) {
                    Text(
                        move || canvas.get().current().readout(),
                        test_id: "transform-readout",
                        style: move || TypedStyle::new().font_size(12.0).font_weight(550).color(use_theme().text.primary),
                    )
                }
            }
            Text(
                move || {
                    let c = canvas.get();
                    format!(
                        "taps {} · double taps {} · HUD {}",
                        c.taps,
                        c.double_taps,
                        if c.hud { "shown" } else { "hidden" }
                    )
                },
                test_id: "transform-taps",
                style: readout_style,
            )
        }
    });
    panel(
        "panel-transform",
        "Transform canvas",
        "Simultaneous(Pinch, Rotate, Pan) + Exclusive(DoubleTap, Tap). Pinch or rotate with two fingers or a trackpad, drag to move, double tap to reset, tap to toggle the HUD.",
        body,
    )
}
