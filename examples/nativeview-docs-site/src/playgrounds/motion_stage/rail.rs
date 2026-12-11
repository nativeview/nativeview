//! Draggable & pressable spring rail with 3 detents, rubber-band bounds, and a spring-following
//! echo trail (`use_spring` + `DragController`).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_motion::value::{use_spring, with_spring};
use nativeview_motion::{DragController, MotionValue, NodeMotionExt, SpringSpec};
use nativeview_reactive::LocalSignal;
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{AriaRole, BoxShadow};
use nativeview_ui::{use_theme, with_alpha};
use nativeview_view::{AnyView, AriaProps, KeyedRemount, Node};

use super::curve::{DETENTS, drag_config_for, quantized_spec_key, trailing_spec};

const RAIL_WIDTH: f32 = 216.0;
const PUCK_SIZE: f32 = 34.0;
const TRAIL_SIZE: f32 = 20.0;

#[allow(clippy::too_many_arguments)]
pub(super) fn spring_rail(
    stiffness: LocalSignal<f64>,
    damping: LocalSignal<f64>,
    mass: LocalSignal<f64>,
    detent_idx: LocalSignal<usize>,
    puck_x: MotionValue<f32>,
    puck_y: MotionValue<f32>,
    puck_scale: MotionValue<f32>,
    puck_tint: MotionValue<ColorRgba>,
    fire_impulse: impl Fn() + Copy + 'static,
) -> Node {
    let detents: Vec<AnyView> = DETENTS
        .into_iter()
        .enumerate()
        .map(|(idx, dx)| {
            let left_px = (RAIL_WIDTH * 0.5) + dx - 10.0;
            AnyView::new(
                Node::new()
                    .test_id(format!("pg-mod-motion-detent-{idx}"))
                    .aria(
                        AriaProps::new()
                            .role(AriaRole::Button)
                            .label(format!("Snap puck to detent {}", idx + 1)),
                    )
                    .style(
                        TypedStyle::row()
                            .position_absolute()
                            .inset_left_px(left_px)
                            .inset_top_px(10.0)
                            .width_px(20.0)
                            .height_px(20.0)
                            .align_items(FlexAlign::Center)
                            .justify_content(FlexJustify::Center),
                    )
                    .on_press(move |_| {
                        detent_idx.set(idx);
                        let spec = SpringSpec::new(
                            stiffness.peek() as f32,
                            damping.peek() as f32,
                            mass.peek() as f32,
                        );
                        puck_x.animate(with_spring(dx, spec).reduced_motion_instant(true));
                    })
                    .child(Node::new().style(move || {
                        let theme = use_theme();
                        let active = detent_idx.get() == idx;
                        let sz = if active { 8.0 } else { 6.0 };
                        TypedStyle::new()
                            .width_px(sz)
                            .height_px(sz)
                            .radius(4.0)
                            .bg(if active { theme.status.accent.solid } else { theme.border.strong })
                    })),
            )
        })
        .collect();

    Node::new()
        .test_id("pg-mod-motion-rail")
        .style(
            TypedStyle::row()
                .width_pct(100.0)
                .height_px(44.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .position_relative()
                        .width_px(RAIL_WIDTH)
                        .height_px(40.0)
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center),
                )
                .child(Node::new().style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(24.0)
                        .inset_top_px(19.0)
                        .width_px(RAIL_WIDTH - 48.0)
                        .height_px(2.0)
                        .radius(1.0)
                        .bg(theme.border.default)
                }))
                .children(detents)
                .child(KeyedRemount::new(
                    move || {
                        quantized_spec_key(SpringSpec::new(
                            stiffness.get() as f32,
                            damping.get() as f32,
                            mass.get() as f32,
                        ))
                    },
                    move |_: &(i32, i32, i32)| {
                        let spec = SpringSpec::new(
                            stiffness.peek() as f32,
                            damping.peek() as f32,
                            mass.peek() as f32,
                        );
                        let trail_x = use_spring(puck_x, trailing_spec(spec));
                        let drag_moved = Rc::new(Cell::new(false));
                        let mark_moved = Rc::clone(&drag_moved);
                        let end_moved = Rc::clone(&drag_moved);
                        let drag_ctrl = DragController::new(drag_config_for(spec), puck_x, puck_y)
                            .on_start(move |_| mark_moved.set(true))
                            .on_end(move |state| {
                                end_moved.set(true);
                                let nearest = DETENTS
                                    .iter()
                                    .enumerate()
                                    .min_by(|(_, a), (_, b)| {
                                        (*a - state.target_x)
                                            .abs()
                                            .total_cmp(&(*b - state.target_x).abs())
                                    })
                                    .map_or(1, |(i, _)| i);
                                detent_idx.set(nearest);
                            });
                        let grip_bar = || {
                            Node::new().style(
                                TypedStyle::new()
                                    .width_px(2.0)
                                    .height_px(10.0)
                                    .radius(1.0)
                                    .bg(ColorRgba::rgba(255, 255, 255, 190)),
                            )
                        };

                        Node::new()
                            .style(
                                TypedStyle::row()
                                    .position_relative()
                                    .width_px(PUCK_SIZE)
                                    .height_px(PUCK_SIZE)
                                    .align_items(FlexAlign::Center)
                                    .justify_content(FlexJustify::Center),
                            )
                            .child(
                                Node::new()
                                    .test_id("pg-mod-motion-trail")
                                    .motion_x(trail_x)
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::new()
                                            .position_absolute()
                                            .width_px(TRAIL_SIZE)
                                            .height_px(TRAIL_SIZE)
                                            .radius(TRAIL_SIZE * 0.5)
                                            .bg(with_alpha(theme.status.accent.solid, 46))
                                            .border(1.5, with_alpha(theme.status.accent.solid, 140))
                                    }),
                            )
                            .child(
                                Node::new()
                                    .test_id("pg-mod-motion-puck")
                                    .aria(
                                        AriaProps::new()
                                            .role(AriaRole::Button)
                                            .label("Draggable spring puck"),
                                    )
                                    .motion_scale(puck_scale)
                                    .motion_bg(puck_tint)
                                    .drag_with(drag_ctrl)
                                    .on_press(move |_| {
                                        if drag_moved.replace(false) {
                                            return;
                                        }
                                        fire_impulse();
                                    })
                                    .style(move || {
                                        let theme = use_theme();
                                        TypedStyle::row()
                                            .position_relative()
                                            .z_index(2)
                                            .width_px(PUCK_SIZE)
                                            .height_px(PUCK_SIZE)
                                            .radius(PUCK_SIZE * 0.5)
                                            .align_items(FlexAlign::Center)
                                            .justify_content(FlexJustify::Center)
                                            .gap(3.0)
                                            .border(
                                                1.5,
                                                ColorRgba::rgba(
                                                    255,
                                                    255,
                                                    255,
                                                    if theme.is_dark() { 90 } else { 180 },
                                                ),
                                            )
                                            .box_shadows([BoxShadow::new(
                                                0.0,
                                                2.0,
                                                8.0,
                                                Rgba::new(0, 0, 0, if theme.is_dark() { 100 } else { 42 }),
                                            )])
                                    })
                                    .child(grip_bar())
                                    .child(grip_bar()),
                            )
                    },
                )),
        )
}
