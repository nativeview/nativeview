//! Pixel-parity verification between Skia software (`draw_inspector_overlays`) and real native
//! Skia `--features skia` (`GpuSurface::new_cpu` + `render_scene_cached_with_overlays`).
//!
//! Verifies at BOTH `1.0x` and HiDPI `2.0x` scale factors:
//! 1. Identical margin (amber), border (yellow), padding (emerald), and content (sky blue) RGBA
//!    overlay rendering on a `margin: auto` card.
//! 2. Visible amber paint-flash border parity at the card border edge.
//! 3. Visible stacking-context chip (`SC z=2`), box-model tooltip, and top-right HUD pill pixels
//!    rendered by both software and native Skia pipelines.
//! 4. Non-finite (`NaN`/`Inf`) overlay geometry rejection safety.

#![cfg(feature = "skia")]

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::raster::{draw_inspector_overlays, PixelBuffer};
use nve_backend_skia::{
    FrameDebugOverlays, GpuSurface, GpuSurfaceBackend, InspectorFlags, InspectorOverlayList,
    InspectorRect, SkiaBackend,
};
use nve_engine::{LayoutRect, StoreBackend, Viewport};
use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nve_tables::tables::{DebugId, FlexDirection, Layout, Position, Visual};

fn rgb_l1(a: (u8, u8, u8), b: (u8, u8, u8)) -> i32 {
    (a.0 as i32 - b.0 as i32).abs()
        + (a.1 as i32 - b.1 as i32).abs()
        + (a.2 as i32 - b.2 as i32).abs()
}

fn region_changed_pixels(
    base: &PixelBuffer,
    after: &PixelBuffer,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> usize {
    let mut changed = 0usize;
    for y in y0.min(base.height())..y1.min(base.height()) {
        for x in x0.min(base.width())..x1.min(base.width()) {
            let a = base.get_rgb(x, y).expect("base px");
            let b = after.get_rgb(x, y).expect("after px");
            if rgb_l1(a, b) > 20 {
                changed += 1;
            }
        }
    }
    changed
}

fn assert_inspector_parity_at_scale(scale: f32) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut backend = SkiaBackend::new();
    let vp = Viewport {
        width: 400.0,
        height: 240.0,
        scale_factor: scale,
    };
    backend.set_viewport(SurfaceId::ROOT, vp);
    let phys_w = (400.0 * scale).round() as u32;
    let phys_h = (240.0 * scale).round() as u32;

    let card = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(240.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(NodeId::ROOT)
            .background(Rgba::rgb(20, 24, 34));

        let card = tx.create();
        tx.edit::<DebugId>(card).test_id("parity-card");
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .margin_top(Length::points(40.0))
            .margin_left(Length::AUTO)
            .margin_right(Length::AUTO)
            .padding_top(Length::points(16.0))
            .padding_right(Length::points(16.0))
            .padding_bottom(Length::points(16.0))
            .padding_left(Length::points(16.0))
            .position(Position::Relative);
        tx.edit::<Visual>(card)
            .background(Rgba::rgb(30, 41, 59))
            .border_width(6.0)
            .border_color(Rgba::rgb(71, 85, 105))
            .z_index(Some(2));
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        card
    };

    backend.commit(&store, &changes).expect("initial commit");

    // Baseline frame (inspector OFF).
    let mut sw_off = PixelBuffer::new(phys_w, phys_h);
    backend.rasterize(&mut sw_off, ColorRgba::BLACK);

    // Enable inspector, pin card, trigger a PaintOnly flash so box-model + flash + SC + tooltip + HUD render.
    backend.set_inspector_flags_with_store(&store, InspectorFlags::ALL);
    backend.inspector_set_inspected_node(Some(card));
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(card).background(Rgba::rgb(32, 43, 61));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("paint flash commit");

    let snap = backend
        .inspector_node_snapshot(&store, card)
        .expect("card snapshot");
    assert_eq!(snap.edges.margin, [40.0, 100.0, 0.0, 100.0]);
    assert_eq!(snap.edges.border, [6.0, 6.0, 6.0, 6.0]);
    assert_eq!(snap.edges.padding, [16.0, 16.0, 16.0, 16.0]);
    assert!(snap.is_real_sc);
    assert_eq!(snap.z_index, Some(nve_backend_skia::ZOrder(2)));

    let _ = backend
        .build_inspector_overlays(&store, 350)
        .expect("overlay list built");

    // 1. Render via pure-Rust software pipeline.
    let mut sw_on = PixelBuffer::new(phys_w, phys_h);
    backend.rasterize_with_store(&store, &mut sw_on, ColorRgba::BLACK);
    {
        let overlays = backend.inspector_overlays().expect("overlays");
        draw_inspector_overlays(&mut sw_on, scale, overlays, backend.text_engine());
    }

    // 2. Render via real Skia `GpuSurface::new_cpu` (`SkiaCanvasRenderer::paint_inspector_overlays`).
    let mut gpu = GpuSurface::new_cpu(phys_w, phys_h).expect("cpu skia surface");
    let mut gpu_on = PixelBuffer::new(phys_w, phys_h);
    {
        let (scene, overlays, registry, events) = backend.scene_and_inspector_parts_mut();
        gpu.render_scene_cached_with_overlays(
            scene,
            scale,
            ColorRgba::BLACK,
            FrameDebugOverlays::inspector(overlays),
            Some((&store, registry, events)),
        )
        .expect("skia render with inspector overlays");
        gpu.copy_to_pixel_buffer(&mut gpu_on).expect("readback");
    }

    let s = |v: u32| ((v as f32) * scale).round() as u32;
    let samples = [
        ("margin (amber)", s(50), s(100)),
        ("border (yellow)", s(103), s(100)),
        ("padding (emerald)", s(114), s(100)),
        ("content (sky blue)", s(200), s(100)),
    ];
    for (name, x, y) in samples {
        let base = sw_off.get_rgb(x, y).expect("baseline pixel in bounds");
        let sw_px = sw_on.get_rgb(x, y).expect("software pixel in bounds");
        let gpu_px = gpu_on.get_rgb(x, y).expect("gpu pixel in bounds");
        assert!(
            rgb_l1(base, sw_px) > 25,
            "[scale={scale}] {name} pixel at ({x},{y}) must visibly change: {base:?} -> sw={sw_px:?}"
        );
        assert!(
            rgb_l1(sw_px, gpu_px) <= 6,
            "[scale={scale}] {name} sw={sw_px:?} and gpu={gpu_px:?} must match within tolerance at ({x},{y})"
        );
    }

    // Channel dominance sanity checks.
    let m_px = gpu_on.get_rgb(s(50), s(100)).expect("margin pixel");
    assert!(m_px.0 > m_px.2, "[scale={scale}] margin amber must be warm: {m_px:?}");
    let p_px = gpu_on.get_rgb(s(114), s(100)).expect("padding pixel");
    assert!(p_px.1 > p_px.0, "[scale={scale}] padding emerald must be green-dominant: {p_px:?}");
    let c_px = gpu_on.get_rgb(s(200), s(100)).expect("content pixel");
    assert!(c_px.2 > c_px.0, "[scale={scale}] content sky-blue must be blue-dominant: {c_px:?}");

    // Verify flash border, SC badge (`SC z=2` at card top-right), tooltip (above card), and
    // top-right HUD pill all visibly rendered on BOTH software and Skia GPU surfaces.
    let regions = [
        ("flash border (card bottom edge)", s(120), s(158), s(200), s(161)),
        ("SC z=2 badge (card top-right)", s(240), s(40), s(300), s(62)),
        ("tooltip pill (above card)", s(100), s(12), s(260), s(38)),
        ("HUD pill (top-right viewport)", s(240), s(6), s(396), s(34)),
    ];
    for (name, x0, y0, x1, y1) in regions {
        let sw_chg = region_changed_pixels(&sw_off, &sw_on, x0, y0, x1, y1);
        let gpu_chg = region_changed_pixels(&sw_off, &gpu_on, x0, y0, x1, y1);
        assert!(
            sw_chg > 10 && gpu_chg > 10,
            "[scale={scale}] {name} must render on both sw ({sw_chg} px) and gpu ({gpu_chg} px)"
        );
    }
}

#[test]
fn inspector_overlay_software_and_skia_gpu_surface_parity() {
    assert_inspector_parity_at_scale(1.0);
    assert_inspector_parity_at_scale(2.0);
}

#[test]
fn inspector_overlay_rejects_non_finite_geometry() {
    let mut list = InspectorOverlayList::with_default_capacity();
    list.push_rect(InspectorRect {
        rect: LayoutRect { x: f32::NAN, y: 10.0, width: 50.0, height: 20.0 },
        fill: ColorRgba::WHITE,
        stroke: ColorRgba::BLACK,
        stroke_width: 1.0,
        radius: 2.0,
    });
    list.push_rect(InspectorRect {
        rect: LayoutRect { x: 0.0, y: 0.0, width: 50.0, height: 20.0 },
        fill: ColorRgba::WHITE,
        stroke: ColorRgba::BLACK,
        stroke_width: f32::INFINITY,
        radius: 0.0,
    });
    list.push_label_fmt(
        f32::NAN,
        10.0,
        ColorRgba::BLACK,
        ColorRgba::WHITE,
        ColorRgba::WHITE,
        10.0,
        false,
        format_args!("ignored"),
    );
    assert!(list.is_empty(), "non-finite rects/labels must be dropped at ingress");
}
