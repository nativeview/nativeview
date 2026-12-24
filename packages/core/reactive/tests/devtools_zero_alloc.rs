//! Updates allocate nothing while the devtools record them. A crate that turns `devtools` on turns
//! it on for the whole build, so without this test the cost shows up only in workspace runs.

nativeview_test_support::install_counting_allocator!();

use nativeview_reactive::devtools::MAX_FLUSH_TRACE_ENTRIES;
use nativeview_reactive::{create_effect, flush, FlushMode, Memo, ReactiveRuntime, Signal};
use nativeview_test_support::count_allocs;

#[test]
fn recorded_updates_allocate_nothing_from_the_second_flush_until_after_the_timeline_wrapped() {
    let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
    rt.run(|| {
        let signal = Signal::new(0u64);
        let doubled = Memo::new(move || signal.get() * 2);
        for _ in 0..4 {
            create_effect(move || {
                let _ = doubled.get();
            });
        }
        flush();
        signal.set(1);
        flush();
        let ((), allocs) = count_allocs(|| {
            for i in 2..(2 + 2 * MAX_FLUSH_TRACE_ENTRIES as u64) {
                signal.set(i);
                flush();
            }
        });
        assert_eq!(allocs, 0, "recording a flush must reuse the lists of the oldest entry");
    });
    let flushes = rt.devtools_graph_snapshot().flushes;
    assert_eq!(flushes.len(), MAX_FLUSH_TRACE_ENTRIES);
    assert!(flushes.iter().all(|f| f.ran_effects.len() == 4 && f.triggered_by.len() == 1));
}
