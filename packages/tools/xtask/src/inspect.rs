//! `cargo xtask inspect` — headless `nativeview-view` surface probe dumping layout rects.

use std::time::Instant;

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::Signal;
use nativeview_style::TypedStyle;
use nativeview_view::{Node, ReactiveSurface, Text};

fn inspect_demo() -> Node {
    let count = Signal::new(0i32);
    Node::new()
        .style(
            TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(20.0)
                .gap(12.0)
                .bg(ColorRgba::rgb(15, 23, 42)),
        )
        .child(
            Text(move || format!("Counter: {}", count.get()))
                .style(TypedStyle::new().color(ColorRgba::WHITE).font_size(24.0)),
        )
        .child(
            Node::new()
                .style(
                    TypedStyle::new()
                        .width_px(140.0)
                        .height_px(44.0)
                        .bg(ColorRgba::rgb(37, 99, 235))
                        .radius(10.0),
                )
                .on_press(move |_| count.set(count.get() + 1))
                .child(
                    Text("Tap +1").style(TypedStyle::new().color(ColorRgba::WHITE).font_size(16.0)),
                ),
        )
}

fn new_probe(viewport: Viewport) -> (ReactiveSurface, HeadlessBackend) {
    let surface = ReactiveSurface::new(SurfaceId::ROOT, inspect_demo);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(SurfaceId::ROOT, viewport);
    (surface, backend)
}

fn commit_and_print(
    surface: &mut ReactiveSurface,
    backend: &mut HeadlessBackend,
    frame: u64,
    label: &str,
) {
    let t0 = Instant::now();
    let stats = surface
        .commit_to(FrameId(frame), backend)
        .expect("commit frame");
    let total_us = t0.elapsed().as_micros();
    println!(
        "=== Frame {frame} ({label}) | {} ops | total={total_us}us (layout={}us diff={}us) ===",
        stats.op_count, stats.layout_us, stats.diff_us
    );
    print!("{}", backend.render_ascii_tree(surface.store()));
}

/// Presses the button at `(60, 75)`, panicking when nothing is hit or the press is unhandled.
fn press_button(surface: &mut ReactiveSurface, backend: &HeadlessBackend) {
    let hit = backend
        .hit_test(surface.store(), 60.0, 75.0)
        .expect("expected button hit at (60, 75)");
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, hit, TimestampUs(1000), 60.0, 75.0);
    assert!(
        surface.dispatch_events(batch.as_validated()),
        "press event should be handled"
    );
}

pub(crate) fn cmd_inspect() {
    let (mut surface, mut backend) = new_probe(Viewport {
        width: 393.0,
        height: 852.0,
        scale_factor: 3.0,
    });
    commit_and_print(&mut surface, &mut backend, 1, "initial");
    println!("\n--> Simulated native Press at (60, 75)");
    press_button(&mut surface, &backend);
    println!();
    commit_and_print(&mut surface, &mut backend, 2, "after tap");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_demo_works_headlessly() {
        let (mut surface, mut backend) = new_probe(Viewport::default());
        surface.commit_to(FrameId(1), &mut backend).unwrap();
        assert!(
            backend
                .render_ascii_tree(surface.store())
                .contains("Counter: 0")
        );
        press_button(&mut surface, &backend);
        surface.commit_to(FrameId(2), &mut backend).unwrap();
        assert!(
            backend
                .render_ascii_tree(surface.store())
                .contains("Counter: 1")
        );
    }
}
