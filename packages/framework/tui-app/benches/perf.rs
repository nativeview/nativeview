//! Terminal app snapshot rendering benchmarks (`nativeview_tui_app::snapshot`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_tui_app::{snapshot, TuiAppOptions, TuiAppSource, TuiSystems};
use nativeview_view::view;

fn no_systems() -> TuiSystems {
    TuiSystems {
        register: |_| {},
        set_wake: |_| {},
    }
}

fn bench_snapshot(c: &mut Criterion) {
    let options = TuiAppOptions::default();
    c.bench_function("tui_app/snapshot_80x24_rows", |b| {
        b.iter(|| {
            let app = TuiAppSource::from_view(|| {
                view! {
                    Node {
                        Text("Header: Terminal App")
                        Text("Row 1: status ready")
                        Text("Row 2: queue idle")
                        Text("Row 3: footer")
                    }
                }
            });
            let res = snapshot(app, &options, no_systems(), 80, 24);
            assert!(res.is_ok());
            black_box(res)
        });
    });
}

criterion_group!(benches, bench_snapshot);
criterion_main!(benches);
