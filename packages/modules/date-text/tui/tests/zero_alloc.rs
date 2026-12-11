//! Non-vacuous zero-allocation steady-state paint & flush guard for `nativeview-date-text-tui`.

use std::hint::black_box;

use nativeview_backend_tui::TuiBackend;
use nativeview_date_text::{DateTextMode, DateTextValue};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};
use nativeview_test_support::{measure_allocs, AllocStats};

nativeview_test_support::install_counting_allocator!();

#[test]
fn steady_state_date_text_tui_paint_and_flush_are_zero_alloc() {
    let long_fallback = format!("{}END", "a".repeat(72));
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(80.0 * 8.0))
            .height(Length::points(8.0 * 16.0));

        let specs = [
            (1_000, 1_095, DateTextMode::BoundedCountdown, "0:00"),
            (1_000, 0, DateTextMode::Timer, ""),
            (0, 1_030 + 135 * 60, DateTextMode::Relative, ""),
            (0, 1_030 - 300, DateTextMode::Offset, ""),
            (0, 1_709_215_509, DateTextMode::Time, ""),
            (0, 1_709_215_509, DateTextMode::Date, ""),
        ];
        let mut ids = Vec::with_capacity(specs.len() + 1);
        for (start, target, mode, fb) in specs {
            let id = tx.create();
            DateTextValue {
                start_epoch_s: start,
                target_epoch_s: target,
                mode,
                fallback: fb.to_owned(),
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        let fb_id = tx.create();
        DateTextValue {
            start_epoch_s: 0,
            target_epoch_s: 0,
            mode: DateTextMode::Timer,
            fallback: long_fallback.clone(),
        }
        .write(&mut tx, fb_id);
        ids.push(fb_id);

        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(80, 8);
    nativeview_date_text_tui::register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store, &changes).expect("warm commit");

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

    let ((), AllocStats { allocs, bytes, .. }) = measure_allocs(|| {
        for _ in 0..64 {
            backend.paint_with_store(&store);
            ansi.clear();
            black_box(backend.flush(None, &mut ansi));
        }
    });
    assert_eq!(
        (allocs, bytes),
        (0, 0),
        "steady-state DateTextTuiSystem paint + flush must not allocate"
    );
}
