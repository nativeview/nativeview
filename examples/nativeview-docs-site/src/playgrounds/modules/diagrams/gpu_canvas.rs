//! `module-gpu-canvas`: choosing seats on a map that moves and zooms.

use nativeview_docs::DemoPanel;

use crate::playgrounds::source::region;

// region: demo
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_canvas::{CanvasPaintSize, CanvasPainter, DirectCanvasRegistry, write_canvas};
use nativeview_gpu_canvas::{Camera2D, ColorRgba32, GpuScene2D, PrimitiveId, RoundedRectInstance};
use nativeview_reactive::{LocalSignal, try_use_context};
use nativeview_style::TypedStyle;
use nativeview_ui::{Button, ButtonSize, ButtonVariant, PanEvent, PanNodeExt, PanPhase, use_theme};
use nativeview_view::modifier::table_effect;
use nativeview_view::{View, component, view};

const MAP: (f32, f32) = (300.0, 200.0);
const ROWS: u32 = 12;
const SEATS: u32 = 24;
const SEAT: f32 = 14.0;

/// Where a seat is on the map, its size, and its color.
type DrawnSeat = ([f32; 2], f32, ColorRgba);

fn is_taken(id: u32) -> bool {
    (id / SEATS * 7 + id % SEATS * 5) % 11 < 3
}

/// `C12` is seat 12 in the third row.
fn seat_name(id: u32) -> String {
    format!("{}{}", char::from(b'A' + (id / SEATS) as u8), id % SEATS + 1)
}

/// A hall with an aisle in the middle and rows that bend around the stage.
fn hall() -> GpuScene2D {
    let mut scene = GpuScene2D::new(Camera2D::new([MAP.0, MAP.1]));
    for id in 0..ROWS * SEATS {
        let (row, seat) = (id / SEATS, id % SEATS);
        let aisle = if seat < SEATS / 2 { -14.0 } else { 14.0 };
        let x = (seat as f32 - (SEATS - 1) as f32 / 2.0) * 18.0 + aisle;
        let y = row as f32 * 22.0 - x * x / 900.0;
        scene.push_rounded_rect(RoundedRectInstance::new(
            PrimitiveId(id),
            [x - SEAT / 2.0, y - SEAT / 2.0],
            [SEAT, SEAT],
            4.0,
            ColorRgba32::WHITE,
            ColorRgba32::WHITE,
            0.0,
        ));
    }
    scene.fit_scene(8.0);
    scene
}

/// Zooms around the middle of the map, between the whole hall and single seats.
fn zoom(scene: &mut GpuScene2D, factor: f32) {
    let factor = factor.clamp(0.6 / scene.camera().zoom, 3.0 / scene.camera().zoom);
    scene.zoom_at([MAP.0 / 2.0, MAP.1 / 2.0], factor);
}

/// Moves the map with the finger, but never past the last seat.
fn drag(scene: &mut GpuScene2D, by: [f32; 2]) {
    scene.pan_by_screen(by);
    if let Some(bounds) = scene.scene_bounds() {
        let mut camera = *scene.camera();
        camera.pan[0] = camera.pan[0].clamp(bounds.min[0], bounds.max[0]);
        camera.pan[1] = camera.pan[1].clamp(bounds.min[1], bounds.max[1]);
        scene.set_camera(camera);
    }
}

#[component]
pub fn SeatMap() -> impl View {
    let scene = Rc::new(RefCell::new(hall()));
    let moves = LocalSignal::new(0u32);
    let chosen = LocalSignal::new(Vec::<u32>::new());
    let direct = try_use_context::<DirectCanvasRegistry>();

    let visible = {
        let scene = Rc::clone(&scene);
        // Only the seats on the map: the scene finds them in its spatial index.
        move || {
            let _ = moves.get();
            let (mut scene, mut seats) = (scene.borrow_mut(), Vec::new());
            scene.cull_visible(&mut seats);
            let (camera, chosen, theme) = (*scene.camera(), chosen.get(), use_theme());
            seats
                .iter()
                .filter_map(|seat| scene.rects().get(seat.index as usize))
                .map(|seat| {
                    let color = if chosen.contains(&seat.id) {
                        theme.status.accent.solid
                    } else if is_taken(seat.id) {
                        theme.border.default
                    } else {
                        theme.status.success.solid
                    };
                    (camera.world_to_screen(seat.origin), seat.size[0] * camera.zoom, color)
                })
                .collect::<Vec<DrawnSeat>>()
        }
    };
    let draw = table_effect(visible, move |tx, node, seats: &Vec<DrawnSeat>| {
        let seats = seats.clone();
        write_canvas(tx, node, direct.as_ref(), CanvasPaintSize::new(MAP.0, MAP.1), move |p, _| {
            for &([x, y], size, color) in &seats {
                p.fill_rounded_rect(x, y, size, size, size * 0.3, color);
            }
        });
    });

    let touch = {
        let scene = Rc::clone(&scene);
        move |pan: PanEvent| {
            let tapped = pan.max_abs_dx.max(pan.max_abs_dy) < 6.0;
            match (pan.phase, pan.norm_x, pan.norm_y) {
                (PanPhase::Move, ..) if !tapped => {
                    drag(&mut scene.borrow_mut(), [pan.dx, pan.dy]);
                    moves.set(moves.peek() + 1);
                }
                (PanPhase::End, Some(x), Some(y)) if tapped => {
                    let hit = scene.borrow_mut().pick_screen([x * MAP.0, y * MAP.1], 6.0);
                    let Some(seat) = hit.map(|hit| hit.id.0) else { return };
                    let mut seats = chosen.peek();
                    match seats.iter().position(|&other| other == seat) {
                        Some(index) => _ = seats.remove(index),
                        None if !is_taken(seat) => seats.push(seat),
                        None => {}
                    }
                    chosen.set(seats);
                }
                _ => {}
            }
        }
    };
    let zoom_by = move |factor: f32| {
        let scene = Rc::clone(&scene);
        move |()| {
            zoom(&mut scene.borrow_mut(), factor);
            moves.set(moves.peek() + 1);
        }
    };

    view! {
        Node(style: TypedStyle::col().width_px(MAP.0).gap(12.0)) {
            Node(
                test_id: "seat-map",
                with: draw,
                on_pan: touch,
                style: TypedStyle::new()
                    .width_px(MAP.0)
                    .height_px(MAP.1)
                    .capture_on_primary_down(),
            ) {}
            Node(style: TypedStyle::row().align_items(FlexAlign::Center).justify_content(FlexJustify::SpaceBetween).gap(8.0)) {
                Text(
                    move || {
                        let seats = chosen.get();
                        if seats.is_empty() {
                            return "Tap a green seat.".to_owned();
                        }
                        let names: Vec<String> = seats.iter().map(|&seat| seat_name(seat)).collect();
                        format!("Your seats: {}", names.join(", "))
                    },
                    test_id: "seat-names",
                    style: move || TypedStyle::new().flex_shrink(1.0).font_size(14.0).color(use_theme().text.primary),
                )
                Node(style: TypedStyle::row().flex_shrink(0.0).gap(6.0)) {
                    Button(
                        label: "−",
                        accessibility_label: "Zoom out",
                        test_id: "seat-zoom-out",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: zoom_by(1.0 / 1.5),
                    )
                    Button(
                        label: "+",
                        accessibility_label: "Zoom in",
                        test_id: "seat-zoom-in",
                        size: ButtonSize::Sm,
                        variant: ButtonVariant::Secondary,
                        on_press: zoom_by(1.5),
                    )
                }
            }
        }
    }
}
// endregion: demo

pub(super) fn source() -> &'static str {
    region(include_str!("gpu_canvas.rs"), "demo")
}

#[component]
pub fn ModuleGpuCanvasDemo() -> impl View {
    DemoPanel::new("pg-mod-gpu-canvas-root").demo(SeatMap::new()).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center_of(scene: &GpuScene2D, id: u32) -> [f32; 2] {
        let seat = &scene.rects()[id as usize];
        scene.camera().world_to_screen([seat.origin[0] + SEAT / 2.0, seat.origin[1] + SEAT / 2.0])
    }

    #[test]
    fn the_whole_hall_fits_and_every_seat_can_be_tapped() {
        let mut scene = hall();
        for id in 0..ROWS * SEATS {
            let at = center_of(&scene, id);
            assert!(at[0] > 0.0 && at[0] < MAP.0 && at[1] > 0.0 && at[1] < MAP.1, "{} at {at:?}", seat_name(id));
            assert_eq!(scene.pick_screen(at, 6.0).map(|hit| hit.id.0), Some(id), "{}", seat_name(id));
        }
    }

    #[test]
    fn zoom_and_drag_stay_within_the_hall() {
        let mut scene = hall();
        for _ in 0..20 {
            zoom(&mut scene, 1.5);
        }
        assert!((scene.camera().zoom - 3.0).abs() < 0.01);
        for _ in 0..50 {
            drag(&mut scene, [400.0, 400.0]);
        }
        let mut seen = Vec::new();
        assert!(scene.cull_visible(&mut seen).rects > 0, "a corner of the hall stays on the map");
        for _ in 0..20 {
            zoom(&mut scene, 1.0 / 1.5);
        }
        assert!((scene.camera().zoom - 0.6).abs() < 0.01);
    }

    #[test]
    fn seats_have_names() {
        assert_eq!((seat_name(0), seat_name(SEATS * 2 + 11), seat_name(ROWS * SEATS - 1)), ("A1".into(), "C12".into(), "L24".into()));
    }
}
