//! A travel card whose handle owns the vertical pan. The body and the
//! backdrop share the same position throughout a drag or spring.

use nativeview_motion::value::use_motion_value;
use nativeview_motion::{DragAxis, DragConfig, DragController, DragControls, NodeMotionExt};
use nativeview_reactive::LocalSignal;
use nativeview_tables::tables::{AriaOrientation, AriaRole, TouchAction};
use nativeview_view::{AriaProps, Text};

use super::*;

const NIGHT: &[u8] = include_bytes!("../../../../../nativeview-docs-site/assets/media/night.jpg");
const SUMMARY: f32 = 84.0;
const DETAILS: f32 = 68.0;
const PANEL: f32 = SUMMARY + DETAILS;
const OVERDRAG: f32 = HEIGHT - PANEL;
const DETENTS: [f32; 3] = [PANEL, DETAILS, 0.0];
const LABELS: [&str; 3] = ["Closed", "Summary", "Details"];

pub(crate) fn sheet() -> Node {
    let level = LocalSignal::new(1usize);
    let offset = use_motion_value(DETENTS[1]);
    let dim = mapped(offset, [0.0, PANEL], [0.55, 0.0]);
    let controls = DragControls::for_axis(DragAxis::Y);
    let drag = DragController::new(
        DragConfig::new()
            .axis(DragAxis::Y)
            .bounds_y(0.0, PANEL)
            .elastic_viewport(OVERDRAG)
            .snap_points_y(DETENTS)
            .drag_listener(false),
        use_motion_value(0.0),
        offset,
    )
    .on_end(move |state| {
        if !level.is_alive() {
            return;
        }
        if state.cancelled {
            settle(offset, DETENTS[level.peek()]);
        } else if let Some(next) = DETENTS.iter().position(|&y| y == state.target_y) {
            level.set(next);
            if reduced(offset) {
                offset.set(state.target_y);
            }
        }
    });
    let controls_for_go = controls.clone();
    let go = move |next: usize| {
        level.set(next);
        if controls_for_go.is_dragging() {
            controls_for_go.cancel();
        }
        settle(offset, DETENTS[next]);
    };
    let go_for_key = go.clone();
    let controls_for_key = controls.clone();
    let cycle = {
        let go = go.clone();
        move || go(if level.peek() == 1 { 2 } else { 1 })
    };
    let cycle_for_key = cycle.clone();
    let stage = keyboard(Node::new().test_id("mc-sheet"), move |key| {
        match key {
            "ArrowUp" => go_for_key((level.peek() + 1).min(2)),
            "ArrowDown" => go_for_key(level.peek().saturating_sub(1)),
            "Escape" => {
                if level.peek() == 0 && !controls_for_key.is_dragging() {
                    return false;
                }
                go_for_key(0);
            }
            "Home" => go_for_key(0),
            "End" => go_for_key(2),
            "Enter" | " " => cycle_for_key(),
            _ => return false,
        }
        true
    })
    .aria(
        AriaProps::new()
            .role(AriaRole::Slider)
            .label("Cabin details")
            .orientation(AriaOrientation::Vertical)
            .value_min(0.0)
            .value_max(2.0)
            .value_now(move || level.get() as f32)
            .value_text(move || LABELS[level.get()]),
    )
    .style(|| interactive(frame()));

    let handle = Node::new()
        .test_id("sheet-handle")
        .style(|| {
            TypedStyle::col()
                .align(FlexAlign::Center)
                .width_pct(100.0)
                .height_px(SUMMARY)
                .gap(8.0)
                .padding(10.0)
                .touch_action(TouchAction::PAN_X)
                .cursor(CursorKind::Pointer)
        })
        .drag_handle(controls.clone())
        .on_press(move |_| cycle())
        .child(Node::new().style(|| {
            TypedStyle::new()
                .width_px(36.0)
                .height_px(4.0)
                .radius(2.0)
                .bg(use_theme().text.secondary)
        }))
        .child(Text("Aurora cabin").style(|| {
            TypedStyle::new()
                .font_size(16.0)
                .font_weight(600)
                .color(use_theme().text.primary)
        }))
        .child(Text("Tromsø, Norway").style(|| caption().color(use_theme().text.secondary)));

    let panel = Node::new()
        .test_id("sheet-panel")
        .aria(AriaProps::new().hidden(move || level.get() == 0))
        .style(|| {
            TypedStyle::col()
                .position_absolute()
                .inset_top_px(HEIGHT - PANEL)
                .width_pct(100.0)
                .height_px(PANEL + OVERDRAG)
                .radius(18.0)
                .bg(use_theme().surface.raised)
        })
        .drag_controller_with_controls(drag, controls)
        .child(handle)
        .children(
            [("Check-in", "3 pm"), ("Check-out", "11 am")]
                .into_iter()
                .map(|(label, time)| {
                    Node::new()
                        .style(
                            TypedStyle::row()
                                .padding_x(16.0)
                                .height_px(DETAILS / 2.0)
                                .align(FlexAlign::Center)
                                .justify(FlexJustify::SpaceBetween),
                        )
                        .child(Text(label).style(|| caption().color(use_theme().text.secondary)))
                        .child(Text(time).style(|| caption().color(use_theme().text.primary)))
                })
                .collect::<Vec<_>>(),
        );

    stage
        .child(artwork(NIGHT))
        .child(
            Node::new()
                .test_id("sheet-backdrop")
                .style(fill().align(FlexAlign::Center).justify(FlexJustify::Center))
                .on_press(move |_| go(usize::from(level.peek() == 0)))
                .child(
                    Node::new()
                        .style(fill().bg(BLACK).pointer_events_none())
                        .motion_opacity(dim),
                )
                .child(
                    Node::new()
                        .test_id("sheet-view-stay")
                        .aria(AriaProps::new().hidden(move || level.get() != 0))
                        .style(move || {
                            pill()
                                .position_relative()
                                .pointer_events_none()
                                .opacity(if level.get() == 0 { 1.0 } else { 0.0 })
                        })
                        .child(Text("View stay").style(caption())),
                ),
        )
        .child(panel)
}
