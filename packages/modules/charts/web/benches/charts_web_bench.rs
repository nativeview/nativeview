use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_backend_web::{ResolvedNodeStyle, WebBackend, WebTableSystem};
use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartPalette, ChartRow, ChartSeries, ChartSpec,
};
use nativeview_charts_web::ChartWebSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn bench_charts_web(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    ChartRow::write(
        &mut tx,
        n,
        &ChartRow {
            spec: ChartSpec::line()
                .show_legend(true)
                .y_format(AxisFormat::Percent)
                .x_labels((0..16).map(|i| format!("W{i}")))
                .series(ChartSeries::from_ys(
                    "Pass",
                    ChartColorSlot::Series0,
                    (0..16).map(|i| 40.0 + i as f32 * 3.5),
                )),
            palette: ChartPalette::DEFAULT_DARK,
            title: "Coverage".to_owned(),
            aria_label: "Coverage trend".to_owned(),
            selected: None,
        },
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    web.register_table_system(ChartWebSystem);

    c.bench_function("charts_web_ssr_line", |b| {
        b.iter(|| black_box(web.render_ssr(black_box(&store)).html.len()));
    });
    c.bench_function("charts_web_resolve_style", |b| {
        let mut out = ResolvedNodeStyle::default();
        b.iter(|| {
            out.classes.clear();
            out.class_rules.clear();
            ChartWebSystem.resolve_style(black_box(&store), n, None, &mut out);
            black_box(out.class_rules.len())
        });
    });
}

criterion_group!(benches, bench_charts_web);
criterion_main!(benches);
