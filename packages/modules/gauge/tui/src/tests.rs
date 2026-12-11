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
