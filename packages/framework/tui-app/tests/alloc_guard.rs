//! Allocation guards for `nativeview-tui-app` configuration and snapshot rendering.

use nativeview_test_support::measure_allocs;
use nativeview_tui_app::{snapshot, TuiAppOptions, TuiAppSource, TuiSystems};
use nativeview_view::Text;

nativeview_test_support::install_counting_allocator!();

fn no_systems() -> TuiSystems {
    TuiSystems {
        register: |_| {},
        set_wake: |_| {},
    }
}

#[test]
fn default_options_and_systems_allocate_nothing() {
    let ((_opts, _sys), stats) = measure_allocs(|| (TuiAppOptions::default(), no_systems()));
    assert_eq!(stats.allocs, 0, "default options/systems must not allocate");
}

#[test]
fn snapshot_renders_with_bounded_allocations() {
    let options = TuiAppOptions::default();
    let (res, stats) = measure_allocs(|| {
        let app = TuiAppSource::from_view(|| Text("Hello"));
        snapshot(app, &options, no_systems(), 20, 1)
    });
    let frame = res.expect("snapshot renders");
    assert_eq!(frame.text.trim_end(), "Hello");
    assert!(
        stats.allocs > 0 && stats.allocs < 50_000,
        "unexpected snapshot allocation count: {stats:?}"
    );
}
