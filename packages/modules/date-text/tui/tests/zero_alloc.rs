//! Non-vacuous zero-allocation steady-state paint, ANSI flush & measure-hook guard for
//! `nativeview-date-text-tui`.

use std::hint::black_box;

use nativeview_backend_tui::{CellMetrics, CellTextMeasurer, TuiBackend};
use nativeview_date_text::{DateTextMode, DateTextValue, RelativeTimestampStyle};
use nativeview_date_text_tui::DateTextTuiMeasureHook;
use nativeview_engine::StoreBackend;
use nativeview_layout::{AvailableSpace, LeafMeasureContext, LeafMeasureHook, Size, TextStyle};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

fn build_scene(countdown_target: i64, timer_start: i64, long_fallback: &str) -> (NodeStore, ChangeSet, Vec<NodeId>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut ids = Vec::with_capacity(7);
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(80.0 * 8.0))
            .height(Length::points(8.0 * 16.0));

        let specs = [
            (1_000, countdown_target, DateTextMode::BoundedCountdown, "0:00"),
            (timer_start, 0, DateTextMode::Timer, ""),
            (0, 1_030 + 135 * 60, DateTextMode::Relative, ""),
            (0, 1_030 - 300, DateTextMode::Offset, ""),
            (0, 1_709_215_509, DateTextMode::Time, ""),
            (0, 1_709_215_509, DateTextMode::Date, ""),
        ];
        for (start, target, mode, fb) in specs {
            let id = tx.create();
            DateTextValue {
                start_epoch_s: start,
                target_epoch_s: target,
                mode,
                relative_style: RelativeTimestampStyle::Compact,
                fallback: fb.to_owned(),
                time_zone: String::new(),
                locale: String::new(),
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        let fb_id = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 0,
            mode: DateTextMode::Timer,
            relative_style: RelativeTimestampStyle::Compact,
            fallback: long_fallback.to_owned(),
            time_zone: String::new(),
            locale: String::new(),
        }
        .write(&mut tx, fb_id);
        ids.push(fb_id);

        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }
    (store, changes, ids)
}

#[test]
fn steady_state_date_text_tui_paint_flush_and_measure_are_zero_alloc() {
    let long_fallback = format!("{}END", "a".repeat(72));
    let (store_a, changes_a, ids_a) = build_scene(1_095, 1_000, &long_fallback);
    let (store_b, _, _) = build_scene(1_094, 1_001, &long_fallback);

    let mut backend = TuiBackend::new(80, 8);
    nativeview_date_text_tui::register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store_a, &changes_a).expect("warm commit");

    // Non-vacuous check: confirm all modes and the >64 B fallback actually painted before counting.
    let snap = backend.snapshot_text();
    assert!(snap.contains("1:05"));
    assert!(snap.contains("0:30"));
    assert!(snap.contains("2h 15m"));
    assert!(snap.contains("-5m"));
    assert!(snap.contains("14:05"));
    assert!(snap.contains("2024-02-29"));
    assert!(snap.contains(&long_fallback));

    let mut ansi = Vec::with_capacity(16 * 1024);
    backend.flush(None, &mut ansi);

    // Alternate two committed DateText states so every single paint + flush mutates cells and
    // emits non-empty ANSI diff bytes under CountingAlloc.
    let (total_dirty, AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        let mut dirty_sum = 0usize;
        for iter in 0..64 {
            let store = if iter % 2 == 0 { &store_b } else { &store_a };
            backend.paint_with_store(store);
            ansi.clear();
            let dirty = backend.flush(None, &mut ansi);
            assert!(dirty > 0, "iteration {iter}: flush must observe dirty cells");
            assert!(!ansi.is_empty(), "iteration {iter}: flush must emit ANSI diff bytes");
            dirty_sum += dirty;
            black_box(ansi.len());
        }
        dirty_sum
    });
    assert!(total_dirty >= 64 * 2, "expected real cell diffs across 64 iterations");
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state DateTextTuiSystem paint + ANSI diff flush must not allocate"
    );

    // Also verify DateTextTuiMeasureHook::measure is strictly zero-alloc across all 6 modes + fallback.
    let hook = DateTextTuiMeasureHook::with_fixed_now(CellMetrics::default(), 1_030);
    let measurer = CellTextMeasurer::new(CellMetrics::default(), true);
    let resolved_text = TextStyle::default();
    let (measured_sum, AllocStats { allocs: m_allocs, bytes: m_bytes, .. }) = measure_allocs(|| {
        let mut sum_w = 0.0f32;
        for _ in 0..64 {
            for &node in &ids_a {
                let ctx = LeafMeasureContext {
                    store: &store_a,
                    node,
                    known_dimensions: Size { width: None, height: None },
                    available_space: Size {
                        width: AvailableSpace::MaxContent,
                        height: AvailableSpace::MaxContent,
                    },
                    text_measurer: &measurer,
                    resolved_text: &resolved_text,
                    aspect_ratio: None,
                };
                let sz = hook.measure(&ctx).expect("DateText measure");
                assert!(sz.width > 0.0 && sz.height > 0.0);
                sum_w += sz.width;
            }
        }
        black_box(sum_w)
    });
    assert!(measured_sum > 0.0);
    assert_eq!(
        (m_allocs, m_bytes),
        (0, 0),
        "DateTextTuiMeasureHook::measure must not allocate"
    );
}
