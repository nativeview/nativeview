//! Motion section card showcasing 3D transforms (`rotate_x`, `rotate_y`, `translate_z`,
//! `perspective`, `preserve_3d`, `backface_hidden`), backface hit-test culling with interactive
//! buttons on both front and back faces, perspective depth presets, and `prefers-reduced-motion`
//! cross-fade fallback.

use nativeview_abi::{ColorRgba, Dimension, FlexAlign, FlexJustify};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Position;
use nativeview_tables::FlexWrap;
use nativeview_ui::{use_theme, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, Theme};
use nativeview_view::{component, view, View};

use crate::i18n_copy::copy;
use crate::sections::animation_card::row;
use crate::sections::{responsive_two_col, responsive_two_col_cell, DemoStage};
use crate::shell::AppHandle;

const FLIP_W: f32 = 256.0;
const FLIP_H: f32 = 164.0;
const TILT_W: f32 = 220.0;
const TILT_H: f32 = 132.0;

#[allow(clippy::large_unopt_stack_frames, reason = "one card, built once")]
#[component]
pub fn Transform3DCard(handle: AppHandle) -> impl View {
    let pseudo = move || handle.read_state().pseudo_locale;
    let flip_angle = LocalSignal::new(0.0f32);
    let front_clicks = LocalSignal::new(0u32);
    let back_clicks = LocalSignal::new(0u32);

    let tilt_rx = LocalSignal::new(-16.0f32);
    let tilt_ry = LocalSignal::new(22.0f32);
    let tilt_tz = LocalSignal::new(0.0f32);
    let persp_px = LocalSignal::new(800.0f32);

    let t = move |s: &'static str| move || copy(s, pseudo());

    view! {
        DemoStage(test_id: "ks-3d-transforms-card", title: t("3D Transforms & Backface Culling")) {
            Text(
                t("Perspective projection, preserve-3d card flip, backface-hidden hit-test culling, and reduced-motion cross-fade."),
                style: move || TypedStyle::new().font_size(12.0).color(use_theme().text.tertiary),
            )

            Node(style: move || responsive_two_col(use_theme().text_scale)) {
                // Column 1: Interactive 3D Card Flip with clickable actions on both faces.
                Node(style: move || responsive_two_col_cell(use_theme().text_scale).flex_col().gap(10.0)) {
                    Node(style: row().gap(6.0)) {
                        Button(
                            test_id: "ks-3d-flip-toggle",
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            on_press: move |()| {
                                let next = if flip_angle.peek() >= 90.0 { 0.0 } else { 180.0 };
                                flip_angle.set(next);
                            },
                        ) {
                            Text(move || copy(if flip_angle.get() >= 90.0 { "Flip to Front" } else { "Flip to Back" }, pseudo()))
                        }
                        for (id, deg) in [("0", 0.0f32), ("45", 45.0), ("135", 135.0), ("180", 180.0)] {
                            Button(
                                test_id: format!("ks-3d-angle-{id}"),
                                variant: move || {
                                    if (flip_angle.get() - deg).abs() < 1.0 {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Outline
                                    }
                                },
                                size: ButtonSize::Sm,
                                on_press: move |()| flip_angle.set(deg),
                            ) {
                                Text(format!("{id}°"))
                            }
                        }
                    }

                    // Perspective stage wrapping the preserve-3d flipper.
                    Node(
                        test_id: "ks-3d-flip-stage",
                        style: move || {
                            TypedStyle::new()
                                .width_px(FLIP_W)
                                .height_px(FLIP_H)
                                .margin_top(12.0)
                                .margin_bottom(12.0)
                                .perspective(900.0)
                        },
                    ) {
                        Node(
                            test_id: "ks-3d-flip-card",
                            style: move || {
                                let reduced = handle.read_state().reduced_motion;
                                let angle = if reduced { 0.0 } else { flip_angle.get() };
                                let mut s = TypedStyle::new()
                                    .width_px(FLIP_W)
                                    .height_px(FLIP_H)
                                    .preserve_3d()
                                    .rotate_y(angle);
                                if !reduced {
                                    s = s.transition_transform().duration_ms(420);
                                }
                                s
                            },
                        ) {
                            // Front face: visible 0..90 deg, hidden & non-hittable past 90 deg.
                            Node(
                                test_id: "ks-3d-front-face",
                                style: move || {
                                    let reduced = handle.read_state().reduced_motion;
                                    let show_front = flip_angle.get() < 90.0;
                                    let mut s = TypedStyle::new()
                                        .position(Position::Absolute)
                                        .inset_top(Dimension::Points(0.0))
                                        .inset_left(Dimension::Points(0.0))
                                        .width_px(FLIP_W)
                                        .height_px(FLIP_H)
                                        .flex_col()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .padding(14.0)
                                        .radius(14.0)
                                        .bg(Theme::DARK.status.accent.solid)
                                        .border(2.0, Theme::DARK.status.accent.border)
                                        .backface_hidden();
                                    if reduced {
                                        s = s.opacity(if show_front { 1.0 } else { 0.0 });
                                        if !show_front {
                                            s = s.pointer_events_none();
                                        }
                                    }
                                    s
                                },
                            ) {
                                Node(style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center)) {
                                    Text(
                                        "Front Face",
                                        style: TypedStyle::new().font_size(15.0).font_weight(700).color(ColorRgba::WHITE),
                                    )
                                    Badge(label: "0°", variant: BadgeVariant::Accent)
                                }
                                Text(
                                    "backface-hidden · clickable only when facing forward",
                                    style: TypedStyle::new().font_size(11.0).color(Theme::DARK.status.accent.on_solid.with_alpha(215)),
                                )
                                Button(
                                    test_id: "ks-3d-front-action",
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| front_clicks.set(front_clicks.peek() + 1),
                                ) {
                                    Text(move || format!("Front Action ({})", front_clicks.get()))
                                }
                            }

                            // Back face: rotated 180 deg around Y, visible & clickable when card flips past 90 deg.
                            Node(
                                test_id: "ks-3d-back-face",
                                style: move || {
                                    let reduced = handle.read_state().reduced_motion;
                                    let show_back = flip_angle.get() >= 90.0;
                                    let mut s = TypedStyle::new()
                                        .position(Position::Absolute)
                                        .inset_top(Dimension::Points(0.0))
                                        .inset_left(Dimension::Points(0.0))
                                        .width_px(FLIP_W)
                                        .height_px(FLIP_H)
                                        .flex_col()
                                        .justify_content(FlexJustify::SpaceBetween)
                                        .padding(14.0)
                                        .radius(14.0)
                                        .bg(Theme::DARK.status.success.solid)
                                        .border(2.0, Theme::DARK.status.success.border)
                                        .backface_hidden();
                                    if reduced {
                                        s = s.opacity(if show_back { 1.0 } else { 0.0 });
                                        if !show_back {
                                            s = s.pointer_events_none();
                                        }
                                    } else {
                                        s = s.rotate_y(180.0);
                                    }
                                    s
                                },
                            ) {
                                Node(style: TypedStyle::new().flex_row().justify_content(FlexJustify::SpaceBetween).align_items(FlexAlign::Center)) {
                                    Text(
                                        "Back Face",
                                        style: TypedStyle::new().font_size(15.0).font_weight(700).color(ColorRgba::WHITE),
                                    )
                                    Badge(label: "180°", variant: BadgeVariant::Success)
                                }
                                Text(
                                    "rotateY(180deg) · front face culled so this button receives clicks",
                                    style: TypedStyle::new().font_size(11.0).color(Theme::DARK.status.accent.on_solid.with_alpha(215)),
                                )
                                Button(
                                    test_id: "ks-3d-back-action",
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    on_press: move |()| back_clicks.set(back_clicks.peek() + 1),
                                ) {
                                    Text(move || format!("Back Action ({})", back_clicks.get()))
                                }
                            }
                        }
                    }

                    Text(
                        move || {
                            let mode = if handle.read_state().reduced_motion {
                                "reduced-motion cross-fade"
                            } else {
                                "3D preserve-3d flip"
                            };
                            format!(
                                "Angle {:.0}° ({mode}) · Front clicks: {} · Back clicks: {}",
                                flip_angle.get(),
                                front_clicks.get(),
                                back_clicks.get()
                            )
                        },
                        test_id: "ks-3d-hit-readout",
                        style: move || TypedStyle::new().font_size(11.0).color(use_theme().text.secondary),
                    )
                }

                // Column 2: Interactive 3D Tilt & Perspective Depth preview.
                Node(style: move || responsive_two_col_cell(use_theme().text_scale).flex_col().gap(10.0)) {
                    Node(style: TypedStyle::new().flex_row().flex_wrap(FlexWrap::Wrap).gap(6.0)) {
                        Button(
                            test_id: "ks-3d-tilt-flat",
                            variant: move || if tilt_rx.get().abs() < 1.0 && tilt_ry.get().abs() < 1.0 { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| { tilt_rx.set(0.0); tilt_ry.set(0.0); },
                        ) { Text("Flat") }
                        Button(
                            test_id: "ks-3d-tilt-tl",
                            variant: move || if tilt_rx.get() < -1.0 { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| { tilt_rx.set(-18.0); tilt_ry.set(22.0); },
                        ) { Text("Tilt TL") }
                        Button(
                            test_id: "ks-3d-tilt-br",
                            variant: move || if tilt_rx.get() > 1.0 { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| { tilt_rx.set(18.0); tilt_ry.set(-22.0); },
                        ) { Text("Tilt BR") }
                        Button(
                            test_id: "ks-3d-tilt-z",
                            variant: move || if tilt_tz.get() > 1.0 { ButtonVariant::Primary } else { ButtonVariant::Outline },
                            size: ButtonSize::Sm,
                            on_press: move |()| tilt_tz.set(if tilt_tz.peek() > 1.0 { 0.0 } else { 32.0 }),
                        ) { Text("Z +32px") }
                    }

                    Node(style: row().gap(6.0)) {
                        for (label, p) in [("400px", 400.0f32), ("800px", 800.0), ("1600px", 1600.0)] {
                            Button(
                                test_id: format!("ks-3d-persp-{}", p as u32),
                                variant: move || if (persp_px.get() - p).abs() < 1.0 { ButtonVariant::Primary } else { ButtonVariant::Outline },
                                size: ButtonSize::Sm,
                                on_press: move |()| persp_px.set(p),
                            ) {
                                Text(format!("Persp {label}"))
                            }
                        }
                    }

                    Node(
                        test_id: "ks-3d-tilt-stage",
                        style: TypedStyle::new()
                            .width_px(TILT_W + 32.0)
                            .height_px(TILT_H + 32.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center),
                    ) {
                        Node(
                            test_id: "ks-3d-tilt-card",
                            style: move || {
                                let reduced = handle.read_state().reduced_motion;
                                let mut s = TypedStyle::new()
                                    .width_px(TILT_W)
                                    .height_px(TILT_H)
                                    .flex_col()
                                    .justify_content(FlexJustify::SpaceBetween)
                                    .padding(14.0)
                                    .radius(14.0)
                                    .bg(Theme::DARK.status.info.solid)
                                    .border(2.0, Theme::DARK.status.info.border);
                                if !reduced {
                                    s = s
                                        .perspective(persp_px.get())
                                        .rotate_x(tilt_rx.get())
                                        .rotate_y(tilt_ry.get())
                                        .translate_z(tilt_tz.get());
                                }
                                s
                            },
                        ) {
                            Text(
                                "Perspective Tilt",
                                style: TypedStyle::new().font_size(14.0).font_weight(700).color(ColorRgba::WHITE),
                            )
                            Text(
                                move || format!(
                                    "rx={:.0}° ry={:.0}° tz={:.0}px p={:.0}px",
                                    tilt_rx.get(), tilt_ry.get(), tilt_tz.get(), persp_px.get()
                                ),
                                test_id: "ks-3d-tilt-readout",
                                style: TypedStyle::new().font_size(11.0).color(Theme::DARK.status.info.on_solid.with_alpha(220)),
                            )
                        }
                    }
                }
            }
        }
    }
}
