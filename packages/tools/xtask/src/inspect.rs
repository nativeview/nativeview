//! `cargo xtask inspect` — headless Dioxus `rsx!` surface probe dumping ShadowTree layout rects.

use nativeview_abi::{EventBatchBuf, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::DioxusSurface;
use nativeview_engine::{StoreBackend, Viewport};

#[component]
pub(crate) fn InspectDemo() -> Element {
    let mut count = use_signal(|| 0i32);
    rsx! {
        view {
            nv_style: TypedStyle::new()
                .width_pct(100.0)
                .height_pct(100.0)
                .padding(20.0)
                .gap(12.0)
                .bg(ColorRgba::rgb(15, 23, 42)),
            text {
                nv_style: TypedStyle::new()
                    .color(ColorRgba::WHITE)
                    .font_size(24.0),
                "Counter: {count}"
            }
            pressable {
                nv_style: TypedStyle::new()
                    .width_px(140.0)
                    .height_px(44.0)
                    .bg(ColorRgba::rgb(37, 99, 235))
                    .radius(10.0),
                onpress: move |_| count += 1,
                text {
                    nv_style: TypedStyle::new()
                        .color(ColorRgba::WHITE)
                        .font_size(16.0),
                    "Tap +1"
                }
            }
        }
    }
}

pub(crate) fn cmd_inspect() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, InspectDemo);
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 393.0,
            height: 852.0,
            scale_factor: 3.0,
        },
    );

    let (rec_us, s1) = surface
        .commit_to_timed(FrameId(1), &mut backend)
        .expect("frame 1");
    let total1 = rec_us + s1.layout_us.0 + s1.diff_us.0 + s1.mount_us.0;
    println!(
        "=== Frame 1 (initial) | {} ops | total={}us (rec={}us layout={}us diff={}us) ===",
        s1.op_count, total1, rec_us, s1.layout_us, s1.diff_us
    );
    print!("{}", backend.render_ascii_tree(surface.store()));

    let hit = backend
        .hit_test(surface.store(), 60.0, 75.0)
        .expect("expected pressable button hit at (60, 75)");
    println!("\n--> Simulated native Press at (60, 75) hit Node#{hit}");

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, hit, TimestampUs(1000), 60.0, 75.0);
    let handled = surface.dispatch_events(batch.as_validated());
    assert!(handled, "press event should have been handled");

    let (rec2, s2) = surface
        .commit_to_timed(FrameId(2), &mut backend)
        .expect("frame 2");
    let total2 = rec2 + s2.layout_us.0 + s2.diff_us.0 + s2.mount_us.0;
    println!(
        "\n=== Frame 2 (after tap) | {} ops | total={}us (rec={}us layout={}us diff={}us) ===",
        s2.op_count, total2, rec2, s2.layout_us, s2.diff_us
    );
    print!("{}", backend.render_ascii_tree(surface.store()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_demo_works_headlessly() {
        let mut surface = DioxusSurface::new(SurfaceId::ROOT, InspectDemo);
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport::default());
        surface.commit_to(FrameId(1), &mut backend).unwrap();
        assert!(backend.render_ascii_tree(surface.store()).contains("Counter: 0"));

        let hit = backend
            .hit_test(surface.store(), 60.0, 75.0)
            .expect("hit button");
        let mut batch = EventBatchBuf::new();
        batch.push_press(SurfaceId::ROOT, hit, TimestampUs(1000), 60.0, 75.0);
        assert!(surface.dispatch_events(batch.as_validated()));
        surface.commit_to(FrameId(2), &mut backend).unwrap();
        assert!(backend.render_ascii_tree(surface.store()).contains("Counter: 1"));
    }
}
