//! Criterion microbenchmarks for pure-computation hot paths in `nativeview-blocks`
//! (`NumberTickerSpring::step`, `MediaBreakpoint::matches`, and `filter_and_sort_rows`).

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_blocks::blocks::{
    filter_and_sort_rows, partition_features, resolve_active_cycle, BillingCycle, DataTableRow,
    DataTableSortColumn, PricingFeature, SortDirection,
};
use nativeview_blocks::effects::{pill_indicator_bounds, NumberTickerSpring};
use nativeview_blocks::hooks::MediaBreakpoint;
use nativeview_motion::SpringSpec;

fn bench_blocks(c: &mut Criterion) {
    c.bench_function("number_ticker_spring_step_120hz", |b| {
        let mut spring = NumberTickerSpring::new(0.0, SpringSpec::snappy());
        spring.retarget(1_000.0);
        b.iter(|| {
            let settled = spring.step(black_box(1.0 / 120.0), false);
            if settled {
                spring.retarget(if spring.value() > 500.0 { 0.0 } else { 1_000.0 });
            }
            black_box(spring.value())
        });
    });

    c.bench_function("media_breakpoint_matches", |b| {
        b.iter(|| {
            black_box(MediaBreakpoint::Lg.matches(black_box(1024.0)))
                && black_box(MediaBreakpoint::Xl2.matches(black_box(1024.0)))
        });
    });

    let rows: Vec<DataTableRow> = (0..64)
        .map(|i| DataTableRow {
            id: format!("row-{i}"),
            name: format!("Service {i:02}"),
            status: if i % 2 == 0 { "Active" } else { "Paused" }.to_owned(),
            metric: format!("{} ms", (i * 7) % 100),
        })
        .collect();
    c.bench_function("data_table_filter_and_sort_64", |b| {
        b.iter(|| {
            black_box(filter_and_sort_rows(
                rows.clone(),
                black_box("active"),
                DataTableSortColumn::Name,
                SortDirection::Descending,
            ))
        });
    });

    let cycles = vec![
        BillingCycle::new("monthly", "Monthly", 24.0, "per month", "$24 billed monthly"),
        BillingCycle::new("yearly", "Yearly", 19.0, "per month", "$228 billed yearly"),
    ];
    let features: Vec<PricingFeature> = (0..10).map(|i| format!("Feature {i}").into()).collect();
    c.bench_function("pricing_cycle_lookup_partition_and_pill", |b| {
        b.iter(|| {
            let active = resolve_active_cycle(&cycles, black_box("yearly"));
            let (vis, more) = partition_features(&features, black_box(4));
            let bounds = pill_indicator_bounds(black_box(1), cycles.len(), black_box(false));
            black_box((active.map(|c| c.amount), vis.len(), more.len(), bounds))
        });
    });
}

criterion_group!(benches, bench_blocks);
criterion_main!(benches);
