use super::*;
use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer};
use nve_gauge::GaugeStyle;
use nve_store::{ChangeSet, Rgba};

nve_test_support::install_counting_allocator!();

#[test]
fn circular_and_linear_gauges_paint_pixels_with_zero_allocs() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let circ = tx.create();
    let lin = tx.create();
    tx.edit::<Gauge>(circ)
        .value(0.5)
        .min(0.0)
        .max(1.0)
        .style(GaugeStyle::Circular)
        .tint(Some(Rgba::rgb(255, 0, 0)));
    tx.edit::<Gauge>(lin)
        .value(50.0)
        .min(0.0)
        .max(100.0)
        .style(GaugeStyle::Linear)
        .tint(Some(Rgba::rgb(0, 200, 0)));
    tx.set_children(NodeId::ROOT, &[circ, lin]);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);

    // Linear gauge: left half green, right half dim track.
    let mut surf = CpuSkiaSurface::new_with_scale(80, 12, 1.0).expect("cpu surface");
    surf.canvas().clear(Color::BLACK);
    let target = PluginCanvas::new(surf.canvas(), 80.0, 12.0, Rgba::WHITE);
    let (painted, allocs) =
        nve_test_support::count_allocs(|| GaugeSkiaSystem.paint(&store, lin, &target));
    assert!(painted);
    assert_eq!(allocs, 0, "linear gauge paint must be 0-alloc");
    let mut buf = PixelBuffer::new(80, 12);
    surf.copy_to_pixel_buffer(&mut buf).expect("readback");
    let left = buf.get_rgb(20, 6).expect("left px");
    let right = buf.get_rgb(60, 6).expect("right px");
    assert!(left.1 > 180 && left.0 < 20, "left half filled green: {left:?}");
    assert!(right.1 < 80, "right half dim track: {right:?}");

    // Circular gauge: top-right arc painted red, left side dim track.
    let mut csurf = CpuSkiaSurface::new_with_scale(64, 64, 1.0).expect("cpu surface");
    csurf.canvas().clear(Color::BLACK);
    let ctarget = PluginCanvas::new(csurf.canvas(), 64.0, 64.0, Rgba::WHITE);
    let (cpainted, callocs) =
        nve_test_support::count_allocs(|| GaugeSkiaSystem.paint(&store, circ, &ctarget));
    assert!(cpainted);
    assert_eq!(callocs, 0, "circular gauge paint must be 0-alloc");
    let mut cbuf = PixelBuffer::new(64, 64);
    csurf.copy_to_pixel_buffer(&mut cbuf).expect("readback");
    let right_mid = cbuf.get_rgb(59, 32).expect("right ring px");
    let left_mid = cbuf.get_rgb(5, 32).expect("left ring px");
    assert!(right_mid.0 > 180, "right arc painted red at 50%: {right_mid:?}");
    assert!(left_mid.0 < 100, "left arc unpainted track at 50%: {left_mid:?}");

    // Degenerate target dimensions draw nothing.
    let zero = PluginCanvas::new(csurf.canvas(), 0.0, 64.0, Rgba::WHITE);
    assert!(!GaugeSkiaSystem.paint(&store, circ, &zero));
}

#[test]
fn circular_gauge_paints_centered_value_text() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let plain = tx.create();
    let labeled = tx.create();
    tx.edit::<Gauge>(plain)
        .value(0.5)
        .min(0.0)
        .max(1.0)
        .style(GaugeStyle::Circular)
        .tint(Some(Rgba::rgb(255, 0, 0)));
    tx.edit::<Gauge>(labeled)
        .value(0.5)
        .min(0.0)
        .max(1.0)
        .style(GaugeStyle::Circular)
        .value_text("50%")
        .tint(Some(Rgba::rgb(255, 0, 0)));
    tx.set_children(NodeId::ROOT, &[plain, labeled]);
    tx.commit_into(&mut ChangeSet::default());

    let paint_center_lit_pixels = |node: NodeId| -> usize {
        let mut surf = CpuSkiaSurface::new_with_scale(96, 96, 1.0).expect("cpu surface");
        surf.canvas().clear(Color::BLACK);
        let target = PluginCanvas::new(surf.canvas(), 96.0, 96.0, Rgba::WHITE);
        assert!(GaugeSkiaSystem.paint(&store, node, &target));
        let mut buf = PixelBuffer::new(96, 96);
        surf.copy_to_pixel_buffer(&mut buf).expect("readback");
        let mut lit = 0usize;
        for y in 30..66 {
            for x in 30..66 {
                let (r, g, b) = buf.get_rgb(x, y).expect("center px");
                if r > 32 && g > 32 && b > 32 {
                    lit += 1;
                }
            }
        }
        lit
    };

    assert_eq!(paint_center_lit_pixels(plain), 0, "unlabeled circular gauge center stays empty");
    assert!(
        paint_center_lit_pixels(labeled) > 20,
        "circular gauge with value_text must paint visible centered text pixels"
    );
}
