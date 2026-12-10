use nativeview_backend_skia::{CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_svg::{Svg, SvgPicture};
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
            tx.edit::<Svg>(n).picture(Some(pic)).tint(tint);
            n
        })
        .collect();
    tx.set_children(NodeId::ROOT, &nodes);
    tx.commit_into(&mut changes);
    (store, nodes)
}

/// Paints `node` through [`SvgSkiaSystem`] onto a fresh black `w x h` Skia raster at `scale`.
fn paint_raster(store: &NodeStore, node: NodeId, (w, h): (f32, f32), scale: f32) -> PixelBuffer {
    paint_raster_dir(store, node, (w, h), scale, false)
}

fn paint_raster_dir(
    store: &NodeStore,
    node: NodeId,
    (w, h): (f32, f32),
    scale: f32,
    is_rtl: bool,
) -> PixelBuffer {
    let (pw, ph) = ((w * scale).ceil() as u32, (h * scale).ceil() as u32);
    let mut surface = CpuSkiaSurface::new_with_scale(pw, ph, scale).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    canvas.scale((scale, scale));
    let target = PluginCanvas::new(canvas, w, h, Rgba::WHITE).with_rtl(is_rtl);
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
    .unwrap()
    .0;
    cache.lock().lru.insert(
        key,
        CacheEntry {
            picture: foreign.clone(),
            words: Arc::from([0xDEAD_BEEFu32].as_slice()),
            has_current_color: true,
        },
        64,
    );
    let served = cache.get_or_record(view, red).expect("re-recorded");
    assert_ne!(served.unique_id(), foreign.unique_id());
}

#[test]
fn svg_cache_deduplicates_tint_invariant_pictures_across_tints() {
    use nativeview_svg::{VectorPathCmd, VectorShape};

    let cache = SvgCache::new(16, 1024 * 1024);
    let fixed_pic = SvgPicture::new(
        (0.0, 0.0, 24.0, 24.0),
        vec![VectorShape::filled(
            vec![
                VectorPathCmd::MoveTo(2.0, 2.0),
                VectorPathCmd::LineTo(22.0, 2.0),
                VectorPathCmd::LineTo(22.0, 22.0),
                VectorPathCmd::Close,
            ],
            ColorRgba::rgb(0xef, 0x44, 0x44),
        )],
    );
    let (store, nodes) = svg_store(&[fixed_pic], None);
    let view = store
        .resource::<SvgPicture>(store.try_row::<Svg>(nodes[0]).unwrap().picture())
        .unwrap();
    assert!(!view.has_current_color());

    let p_red = cache
        .get_or_record(view, Some(ColorRgba::rgb(255, 0, 0)))
        .expect("recorded once");
    let p_blue = cache
        .get_or_record(view, Some(ColorRgba::rgb(0, 0, 255)))
        .expect("reused across tint");
    let p_green = cache
        .get_or_record(view, Some(ColorRgba::rgb(0, 255, 0)))
        .expect("reused across tint 2");
    let p_none = cache.get_or_record(view, None).expect("reused untinted");

    assert_eq!(p_red.unique_id(), p_blue.unique_id());
    assert_eq!(p_red.unique_id(), p_green.unique_id());
    assert_eq!(p_red.unique_id(), p_none.unique_id());
    assert_eq!(cache.len(), 1, "tint-invariant picture must occupy 1 cache slot");
    assert_eq!(cache.hit_miss(), (3, 1));
}

#[test]
fn untinted_current_color_inherits_plugin_canvas_text_color() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M2 2 H22 V22 H2 Z"]);
    let (store, nodes) = svg_store(&[pic], None);
    let mut surface = CpuSkiaSurface::new_with_scale(24, 24, 1.0).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    let inherited = Rgba::rgb(0x22, 0xc5, 0x5e);
    let target = PluginCanvas::new(canvas, 24.0, 24.0, inherited);
    assert!(SvgSkiaSystem.paint(&store, nodes[0], &target));
    let mut buf = PixelBuffer::new(24, 24);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(
        buf.get_rgb(12, 12),
        Some((0x22, 0xc5, 0x5e)),
        "untinted currentColor must inherit PluginCanvas::inherited_text_color"
    );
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

/// The shared cross-host fixture (`packages/modules/svg/tests/fixtures`): Skia paints the pixels
/// every native host paints, untinted and under the fixture tint (which reaches only
/// `currentColor` paints).
#[test]
fn skia_paints_the_shared_native_fixture() {
    use nativeview_store::{FlatResource, ValidatedWords};
    use skia_safe::{AlphaType, ColorType, ImageInfo};

    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/fixtures/");
    let bytes = std::fs::read(format!("{dir}native_paint.svgpic")).expect("fixture picture");
    let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
    let view = SvgPicture::view(ValidatedWords::try_new(&words).expect("valid fixture"));
    let expect = std::fs::read_to_string(format!("{dir}native_paint.expect")).expect("fixture pixels");
    let mut lines = expect.lines().filter(|l| !l.is_empty() && !l.starts_with('#'));
    let rgba = |hex: &str| u32::from_str_radix(hex, 16).expect("RRGGBBAA").to_be_bytes();
    let [r, g, b, a] = rgba(lines.next().and_then(|l| l.strip_prefix("tint ")).expect("tint line"));
    let tint = ColorRgba::rgba(r, g, b, a);
    let pixels: Vec<(usize, usize, [u8; 4], [u8; 4])> = lines
        .filter(|l| !l.starts_with("round "))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f[0].parse().expect("x"), f[1].parse().expect("y"), rgba(f[2]), rgba(f[3]))
        })
        .collect();
    assert!(pixels.len() >= 16);

    for (label, tinted) in [("untinted", None), ("tinted", Some(tint))] {
        let (recorded, _) = record_svg_picture(view, tinted).expect("records");
        let mut surface = surfaces::raster_n32_premul((100, 100)).expect("raster");
        surface.canvas().clear(Color::TRANSPARENT);
        surface.canvas().draw_picture(&recorded, None, None);
        let info = ImageInfo::new((100, 100), ColorType::RGBA8888, AlphaType::Unpremul, None);
        let mut px = vec![0u8; 100 * 100 * 4];
        assert!(surface.read_pixels(&info, &mut px, 400, (0, 0)));
        for &(x, y, untinted, tinted_want) in &pixels {
            let want = if tinted.is_some() { tinted_want } else { untinted };
            let got = &px[(y * 100 + x) * 4..][..4];
            let ok = if want[3] == 0 {
                got[3] <= 3
            } else {
                got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 3)
            };
            assert!(ok, "{label} ({x},{y}) = {got:02x?}, want {want:02x?}");
        }
    }
}

/// `Svg::mirror_directional` (RTL) flips the drawing horizontally about the node box, after the
/// `xMidYMid meet` placement: a left bar lands on the mirrored side of the centered viewBox.
#[test]
fn mirror_directional_flips_the_picture_about_the_node_box() {
    let pic = SvgPicture::from_paths(24.0, 24.0, &["M0 0 H6 V24 H0 Z"]);
    let (mut store, nodes) = svg_store(&[pic], Some(Rgba::rgb(255, 0, 0)));
    let node = nodes[0];
    // 48x24 box: the viewBox sits at x 12..36, the bar at x 12..18 (LTR) or 30..36 (RTL).
    let ltr = paint_raster(&store, node, (48.0, 24.0), 1.0);
    assert_eq!(ltr.get_rgb(14, 12), Some((255, 0, 0)));
    assert_eq!(ltr.get_rgb(33, 12), Some((0, 0, 0)));

    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Svg>(node).mirror_directional(true);
        tx.commit_into(&mut changes);
    }
    // Even with `mirror_directional(true)`, LTR MUST NOT flip (parity with Web `[dir=rtl]`).
    let ltr_mirror = paint_raster_dir(&store, node, (48.0, 24.0), 1.0, false);
    assert_eq!(ltr_mirror.get_rgb(14, 12), Some((255, 0, 0)), "LTR stays unmirrored");
    assert_eq!(ltr_mirror.get_rgb(33, 12), Some((0, 0, 0)), "LTR mirrored side stays empty");

    for scale in [1.0, 2.0] {
        let rtl = paint_raster_dir(&store, node, (48.0, 24.0), scale, true);
        let at = |x: f32| rtl.get_rgb((x * scale) as u32, (12.0 * scale) as u32);
        assert_eq!(at(33.0), Some((255, 0, 0)), "@{scale}x mirrored bar");
        assert_eq!(at(14.0), Some((0, 0, 0)), "@{scale}x LTR side is empty");
        assert_eq!(at(29.0), Some((0, 0, 0)), "@{scale}x bar keeps its 6px width");
        assert_eq!(at(37.0), Some((0, 0, 0)), "@{scale}x meet letterbox stays empty");
    }
}

/// `SvgCache`'s byte budget counts path data: Skia's `Picture::approximate_bytes_used` alone
/// weighs a recorded path as its fixed-size handle.
#[test]
fn recorded_svg_bytes_count_path_points() {
    const SEGMENTS: usize = 20_000;
    let mut d = String::from("M0 0");
    for i in 1..=SEGMENTS {
        d.push_str(&format!(" L{} {}", i % 24, (i / 24) % 24));
    }
    let pic = SvgPicture::from_paths(24.0, 24.0, &[d.as_str()]);
    let (store, nodes) = svg_store(&[pic], Some(Rgba::rgb(255, 0, 0)));
    let view = store
        .resource::<SvgPicture>(store.try_row::<Svg>(nodes[0]).unwrap().picture())
        .unwrap();
    let (recorded, bytes) = record_svg_picture(view, None).expect("records");
    // Skia alone weighs the picture at well under a byte per segment; with the path storage it
    // is several bytes per segment (the SVG path model may merge some segments).
    assert!(recorded.approximate_bytes_used() < SEGMENTS, "Skia alone undercounts");
    assert!(bytes >= SEGMENTS * 6, "{bytes} bytes undercount {SEGMENTS} segments");
}

/// Regression guard for HiDPI/Retina crispness through the real `SkiaBackend` retained
/// `PictureRecorder` pipeline (`PluginCanvas` records at 1x logical coordinates and replays at
/// `scale_factor = 2.0`). A small 28x28pt diagonal stroke must render smooth 2x physical
/// anti-aliasing rather than nearest-neighbor doubled 2x2 pixel blocks from a 1x bitmap.
#[test]
fn skia_backend_retained_pipeline_renders_small_icons_at_full_2x_retina_resolution() {
    use nativeview_abi::SurfaceId;
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::Length;
    use nativeview_tables::tables::Layout;

    let pic = SvgPicture::from_stroked_paths(24.0, 24.0, 1.8, &["M3 3 L21 21"]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let icon = tx.create();
        tx.set_children(NodeId::ROOT, &[icon]);
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(28.0))
            .height(Length::points(28.0));
        tx.edit::<Layout>(icon)
            .width(Length::points(28.0))
            .height(Length::points(28.0));
        tx.edit::<Svg>(icon)
            .picture(Some(&pic))
            .tint(Some(Rgba::rgb(255, 255, 255)));
        tx.commit_into(&mut changes);
    }

    let mut backend = SkiaBackend::new();
    backend.register_table_system(SvgSkiaSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 28.0,
            height: 28.0,
            scale_factor: 2.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");

    let mut pixels = PixelBuffer::new(56, 56);
    backend.rasterize_with_store(&store, &mut pixels, ColorRgba::BLACK);

    let mut split_blocks = 0usize;
    let mut lit_blocks = 0usize;
    for ly in 0..28u32 {
        for lx in 0..28u32 {
            let p00 = pixels.get_rgb(lx * 2, ly * 2).unwrap().0;
            let p10 = pixels.get_rgb(lx * 2 + 1, ly * 2).unwrap().0;
            let p01 = pixels.get_rgb(lx * 2, ly * 2 + 1).unwrap().0;
            let p11 = pixels.get_rgb(lx * 2 + 1, ly * 2 + 1).unwrap().0;
            if p00 > 0 || p10 > 0 || p01 > 0 || p11 > 0 {
                lit_blocks += 1;
                if p00 != p10 || p00 != p01 || p00 != p11 {
                    split_blocks += 1;
                }
            }
        }
    }
    assert!(lit_blocks >= 20, "expected diagonal stroke pixels, got {lit_blocks}");
    assert!(
        split_blocks >= 15,
        "2x Retina icon must have sub-logical-pixel vector detail (split_blocks={split_blocks}, lit={lit_blocks}); \
         flat 2x2 blocks mean a 1x bitmap was baked into PluginCanvas"
    );
}
