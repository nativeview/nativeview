use nve_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas};
use nve_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nve_svg::{Svg, SvgPicture};
use skia_safe::{Color, surfaces};

use super::*;

fn svg_store(pictures: &[SvgPicture], tint: Option<Rgba>) -> (NodeStore, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let nodes: Vec<NodeId> = pictures
        .iter()
        .map(|pic| {
            let n = tx.create();
            tx.edit::<Svg>(n).picture(Some(pic.clone())).tint(tint);
            n
        })
        .collect();
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut changes);
    (store, nodes)
}

/// Paints `node` through [`SvgSkiaSystem`] onto a fresh black `w x h` Skia raster at `scale`.
fn paint_raster(store: &NodeStore, node: NodeId, (w, h): (f32, f32), scale: f32) -> PixelBuffer {
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut surface = CpuSkiaSurface::new_with_scale(pw, ph, scale).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    canvas.scale((scale, scale));
    let target = PluginCanvas::new(canvas, w, h, Rgba::WHITE);
    assert!(SvgSkiaSystem.paint(store, node, &target));
    let mut buf = PixelBuffer::new(pw, ph);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
}

#[test]
fn svg_skia_system_draws_tinted_vector_shape_with_meet_transform() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M2 2 H22 V22 H2 Z"]);
    let (store, nodes) = svg_store(&[pic], Some(Rgba::rgb(255, 0, 0)));
    let buf = paint_raster(&store, nodes[0], (48.0, 24.0), 1.0);
    // xMidYMid meet: 24x24 viewBox centered in 48x24 -> x offset 12.
    assert_eq!(buf.get_rgb(24, 12), Some((255, 0, 0)));
    assert_eq!(
        buf.get_rgb(8, 12),
        Some((0, 0, 0)),
        "meet letterbox must stay empty"
    );
    assert_eq!(
        buf.get_rgb(40, 12),
        Some((0, 0, 0)),
        "meet letterbox must stay empty"
    );
}

#[test]
fn svg_picture_is_resolution_independent_and_crisp_at_every_scale() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 H12 V24 H0 Z"]);
    let (store, nodes) = svg_store(&[pic], Some(Rgba::rgb(0, 255, 0)));
    for scale in [1.0f32, 1.5, 2.0, 3.0] {
        let buf = paint_raster(&store, nodes[0], (24.0, 24.0), scale);
        let edge = (12.0 * scale) as u32;
        let mid = (12.0 * scale) as u32;
        assert_eq!(
            buf.get_rgb(edge - 1, mid),
            Some((0, 255, 0)),
            "@{scale}x inside edge"
        );
        assert_eq!(
            buf.get_rgb(edge, mid),
            Some((0, 0, 0)),
            "@{scale}x outside edge"
        );
    }
}

#[test]
fn svg_cache_records_once_per_content_and_tint_and_guards_hash_collisions() {
    let cache = SvgCache::new(16, 1024 * 1024);
    let p1 = SvgPicture::from_paths(24.0, 24.0, &["M2 2 H22 V22 H2 Z"]);
    let (store, nodes) = svg_store(&[p1], None);
    let view = store
        .resource::<SvgPicture>(store.try_row::<Svg>(nodes[0]).unwrap().picture())
        .unwrap();
    let red = Some(ColorRgba::rgb(255, 0, 0));
    let a = cache.get_or_record(view, red).expect("recorded");
    let b = cache.get_or_record(view, red).expect("hit");
    assert_eq!(
        a.unique_id(),
        b.unique_id(),
        "same content + tint must share one picture"
    );
    assert_eq!(cache.hit_miss(), (1, 1));
    let blue = cache
        .get_or_record(view, Some(ColorRgba::rgb(0, 0, 255)))
        .expect("tint miss");
    assert_ne!(blue.unique_id(), a.unique_id());
    assert_eq!(cache.len(), 2);

    // A colliding entry (same key, different canonical words) must never be served.
    let key = SvgCacheKey::new(view.content_hash(), red);
    let foreign = record_svg_picture(
        store
            .resource::<SvgPicture>(store.try_row::<Svg>(nodes[0]).unwrap().picture())
            .unwrap(),
        Some(ColorRgba::rgb(9, 9, 9)),
    )
    .unwrap();
    cache.lock().lru.insert(
        key,
        CacheEntry {
            picture: foreign.clone(),
            words: Arc::from([0xDEAD_BEEFu32].as_slice()),
        },
        64,
    );
    let served = cache.get_or_record(view, red).expect("re-recorded");
    assert_ne!(served.unique_id(), foreign.unique_id());
}

#[test]
fn svg_cache_trims_under_memory_pressure() {
    let cache = SvgCache::new(64, 1024 * 1024);
    let paths = [
        "M2 2 H22 V22 H2 Z",
        "M4 4 H20 V20 H4 Z",
        "M6 6 H18 V18 H6 Z",
        "M8 8 H16 V16 H8 Z",
    ];
    let pictures: Vec<SvgPicture> = paths
        .iter()
        .map(|p| SvgPicture::from_paths(24.0, 24.0, &[p]))
        .collect();
    let (store, nodes) = svg_store(&pictures, None);
    for &n in &nodes {
        let view = store
            .resource::<SvgPicture>(store.try_row::<Svg>(n).unwrap().picture())
            .unwrap();
        cache.get_or_record(view, None).expect("recorded");
    }
    assert_eq!(cache.len(), 4);
    let full = cache.total_bytes();
    assert!(full > 0);
    cache.trim_memory(MemoryPressureLevel::Moderate);
    assert!(cache.total_bytes() <= full.min(cache.max_bytes / 2));
    cache.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!((cache.len(), cache.total_bytes()), (0, 0));
}

#[test]
fn empty_pictures_and_empty_targets_draw_nothing_while_zero_view_box_falls_back_to_24() {
    let empty = SvgPicture::from_paths(24.0, 24.0, &[]);
    let zero_box = SvgPicture::from_paths(0.0, 0.0, &["M2 2 H22 V22 H2 Z"]);
    let (store, nodes) = svg_store(&[empty, zero_box], Some(Rgba::rgb(255, 0, 0)));
    let mut surface = surfaces::raster_n32_premul((24, 24)).expect("raster surface");
    let target = PluginCanvas::new(surface.canvas(), 24.0, 24.0, Rgba::WHITE);
    assert!(!SvgSkiaSystem.paint(&store, nodes[0], &target), "no shapes");
    // A non-positive viewBox sanitizes to the default 24x24 (matching the Web leaf).
    assert!(SvgSkiaSystem.paint(&store, nodes[1], &target));
    for (w, h) in [(0.0, 24.0), (24.0, 0.0), (f32::NAN, 24.0)] {
        let empty_target = PluginCanvas::new(surface.canvas(), w, h, Rgba::WHITE);
        assert!(
            !SvgSkiaSystem.paint(&store, nodes[1], &empty_target),
            "{w}x{h} target"
        );
    }
}
