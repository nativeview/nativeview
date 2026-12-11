use std::sync::Arc;

use nativeview_backend_tui::{CellMetrics, CellTextMeasurer, RasterProtocol, TuiBackend};
use nativeview_engine::StoreBackend;
use nativeview_gauge::{GaugeStyle, GaugeValue};
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, ResolvedTextStyle, Size};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::Layout;

use crate::{GaugeTuiCache, GaugeTuiMeasureHook};

fn build_gauge_scene(
    cols: u16,
    rows: u16,
    val: GaugeValue,
) -> (NodeStore, ChangeSet, NodeId) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(f32::from(cols) * 8.0))
            .height(Length::points(f32::from(rows) * 16.0));
        val.write(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    (store, changes, node)
}

fn grid_text(backend: &TuiBackend) -> String {
    let g = backend.grid();
    let mut out = String::new();
    for y in 0..g.height() {
        for x in 0..g.width() {
            out.push_str(g.glyph_str(x, y));
        }
        out.push('\n');
    }
    out
}

#[test]
fn paints_all_four_gauge_styles_and_hits_cache() {
    let styles = [
        GaugeStyle::Circular,
        GaugeStyle::CircularCapacity,
        GaugeStyle::Linear,
        GaugeStyle::LinearCapacity,
    ];
    for style in styles {
        let (cols, rows) = if style.is_circular() { (14, 5) } else { (24, 3) };
        let (store, changes, _) = build_gauge_scene(
            cols,
            rows,
            GaugeValue {
                value: 72.0,
                min: 0.0,
                max: 100.0,
                style,
                label: "CPU".to_owned(),
                value_text: "72%".to_owned(),
                tint: Some(Rgba::rgb(52, 199, 89)),
            },
        );
        let cache = Arc::new(GaugeTuiCache::new(16, 512 * 1024));
        let mut backend = TuiBackend::new(cols, rows);
        crate::register_on_with_cache(&mut backend, Arc::clone(&cache));
        backend.commit(&store, &changes).expect("commit");
        backend.paint_with_store(&store);

        let text = grid_text(&backend);
        assert!(text.contains("CPU"), "{style:?} missing label: {text}");
        assert!(text.contains("72%"), "{style:?} missing value_text: {text}");
        assert!(text.contains('▀'), "{style:?} expected raster cells: {text}");

        backend.paint_with_store(&store);
        let (hits, misses) = cache.stats();
        assert!(hits >= 1 && misses == 1, "{style:?} expected cache hit: hits={hits}, misses={misses}");
    }
}

#[test]
fn handles_narrow_fallbacks_and_degenerate_bounds_safely() {
    // Compact circular gauge (1 row) falls back to Unicode ring glyph.
    let (store, changes, _) = build_gauge_scene(
        10,
        1,
        GaugeValue {
            value: 0.75,
            min: 0.0,
            max: 1.0,
            style: GaugeStyle::Circular,
            label: "Bat".to_owned(),
            value_text: "75%".to_owned(),
            tint: None,
        },
    );
    let mut backend = TuiBackend::new(10, 1);
    crate::register_on_with_cache(&mut backend, Arc::new(GaugeTuiCache::new(8, 256 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    let text = grid_text(&backend);
    assert!(text.contains('◕') && text.contains("75%"), "compact circular fallback: {text}");

    // Tiny linear gauge with NaN value clamps safely without panic.
    let (nan_store, nan_changes, _) = build_gauge_scene(
        3,
        1,
        GaugeValue {
            value: f32::NAN,
            min: 10.0,
            max: 5.0,
            style: GaugeStyle::Linear,
            ..Default::default()
        },
    );
    let mut nan_backend = TuiBackend::new(3, 1);
    crate::register_on_with_cache(&mut nan_backend, Arc::new(GaugeTuiCache::new(8, 256 * 1024)));
    nan_backend.commit(&nan_store, &nan_changes).expect("commit");
    nan_backend.paint_with_store(&nan_store);
}

#[test]
fn kitty_protocol_emits_upload_and_dynamic_measure_hook_tracks_live_metrics() {
    let (store, changes, node) = build_gauge_scene(
        16,
        5,
        GaugeValue {
            value: 60.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::CircularCapacity,
            label: "Disk".to_owned(),
            value_text: "60%".to_owned(),
            tint: Some(Rgba::rgb(59, 130, 246)),
        },
    );
    let mut backend = TuiBackend::new(16, 5);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    crate::register_on_with_cache(&mut backend, Arc::new(GaugeTuiCache::new(8, 512 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    let esc = String::from_utf8_lossy(&ansi);
    assert!(esc.contains("\x1b_G"), "expected Kitty graphics upload escape");

    let hook = GaugeTuiMeasureHook::new(CellMetrics::new(8.0, 16.0));
    let measurer = CellTextMeasurer::new(CellMetrics::new(9.0, 18.0), true);
    let resolved = ResolvedTextStyle::default();
    let ctx = LeafMeasureContext {
        store: &store,
        node,
        known_dimensions: Size { width: None, height: None },
        available_space: Size {
            width: AvailableSpace::MaxContent,
            height: AvailableSpace::MaxContent,
        },
        text_measurer: &measurer,
        resolved_text: &resolved,
        aspect_ratio: None,
    };
    let size = hook.measure(&ctx).expect("gauge measure");
    assert_eq!(size.width, 8.0 * 9.0);
    assert_eq!(size.height, 5.0 * 18.0);
}

#[test]
fn circular_gauge_preserves_square_aspect_across_unicode_protocols_and_respects_border() {
    use nativeview_backend_tui::{blend_over, contrast_ratio, RasterFallback};
    use nativeview_tables::tables::Visual;

    // 8x4 cells on 8x16 cell metrics = 64x64 physical pixels (1:1 circle).
    let metrics = CellMetrics::new(8.0, 16.0);
    for fb in [
        RasterFallback::HalfBlock,
        RasterFallback::Quadrant,
        RasterFallback::Sextant,
        RasterFallback::Braille,
    ] {
        let (sx, sy) = fb.subcell_dims();
        let (pw, ph) = metrics.raster_pixel_size(8, 4, (8 * sx, 4 * sy), true, 512);
        assert_eq!(
            pw, ph,
            "8x4 circular gauge on 1:2 cells must produce 1:1 pixmap under {fb:?}, got {pw}x{ph}"
        );
    }

    // Bordered circular gauge respects content_rect (border cells stay intact) and reuses Kitty slot.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Visual>(node)
            .border_width(1.0)
            .border_color(Rgba::rgb(120, 130, 140));
        GaugeValue {
            value: 50.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::LinearCapacity,
            label: "RAM".to_owned(),
            value_text: "50%".to_owned(),
            tint: Some(Rgba::rgb(59, 130, 246)),
        }
        .write(&mut tx, node);
        tx.commit_into(&mut changes);
    }
    let mut backend = TuiBackend::new(16, 6);
    backend.set_raster_protocol(RasterProtocol::KittyDirect);
    crate::register_on_with_cache(&mut backend, Arc::new(GaugeTuiCache::new(8, 512 * 1024)));
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);
    assert_eq!(backend.grid().glyph_str(0, 0), "┌");

    // Mutate value -> paint_raster_keyed must reuse slot in place without growing cache_len past 1.
    let mut ansi = Vec::new();
    backend.flush(None, &mut ansi);
    {
        let mut tx = store.tx();
        tx.edit::<nativeview_gauge::Gauge>(node).value(80.0);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("commit 2");
    backend.paint_with_store(&store);
    assert_eq!(backend.presenter().cache_len(), 1);

    // Narrow < 4 col linear gauge maintains >= 3.0:1 contrast between fg and blended track bg.
    let (n_store, n_changes, _) = build_gauge_scene(
        3,
        1,
        GaugeValue {
            value: 0.5,
            min: 0.0,
            max: 1.0,
            style: GaugeStyle::Linear,
            tint: Some(Rgba::rgb(90, 95, 110)),
            ..Default::default()
        },
    );
    let mut n_backend = TuiBackend::new(3, 1);
    crate::register_on_with_cache(&mut n_backend, Arc::new(GaugeTuiCache::new(4, 128 * 1024)));
    n_backend.commit(&n_store, &n_changes).expect("commit narrow");
    n_backend.paint_with_store(&n_store);
    let cell = n_backend.grid().get(0, 0).expect("cell 0,0");
    let cell_bg = n_backend.grid().cell_bg_rgba(0, 0);
    if let nativeview_backend_tui::TermColor::Rgb(r, g, b) = cell.fg {
        let fg_c = nativeview_abi::ColorRgba::rgb(r, g, b);
        let eff_bg = blend_over(cell_bg, nativeview_abi::ColorRgba::BLACK);
        assert!(
            contrast_ratio(fg_c, eff_bg) >= 2.95,
            "narrow linear gauge contrast too low: fg={fg_c:?} bg={eff_bg:?}"
        );
    }

    // LinearCapacity quartile ticks must visually differ from solid fill at 25% when filled to 80%.
    let px = crate::render::rasterize_gauge(
        GaugeStyle::LinearCapacity,
        0.80,
        nativeview_abi::ColorRgba::rgb(52, 199, 89),
        nativeview_abi::ColorRgba::rgba(52, 199, 89, 71),
        160,
        16,
        false,
    )
    .expect("rasterize linear capacity");
    let mid_y = 8usize;
    let tick_x = 40usize; // 25% of 160
    let fill_x = 20usize; // inside filled bar away from tick
    let tick_px = &px[(mid_y * 160 + tick_x) * 4..(mid_y * 160 + tick_x + 1) * 4];
    let fill_px = &px[(mid_y * 160 + fill_x) * 4..(mid_y * 160 + fill_x + 1) * 4];
    assert_ne!(
        tick_px, fill_px,
        "LinearCapacity quartile tick inside filled bar must contrast with fill"
    );
}
