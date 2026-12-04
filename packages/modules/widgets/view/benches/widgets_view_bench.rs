//! Criterion micro-benchmarks for `nativeview-widgets-view`:
//! - 24-entry `ViewWidgetBatchSession` signal update + reconcile + `WidgetScenePublisher::publish`
//! - `WidgetLocalWorker` warm-cache render returning `OwnedWidgetFrame`

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use nativeview_view::{Node, Text, View};
    use nativeview_widgets::{
        WidgetEntryInput, WidgetFamily, WidgetProducer, WidgetScenePublisher, WidgetTimelineMeta,
    };
    use nativeview_widgets_view::{
        use_widget_entry, widget_style, ViewWidgetProducer, WidgetLocalWorker,
    };

    fn bench_clock_widget() -> impl View {
        let entry = use_widget_entry();
        Node::new()
            .with(widget_style().container_relative_shape().accentable())
            .child(Text(move || {
                entry.with(|snap| match snap.effective_epoch_s % 4 {
                    0 => "00:00",
                    1 => "01:00",
                    2 => "02:00",
                    _ => "03:00",
                })
            }))
    }

    fn bench_view_24_entry_batch(c: &mut Criterion) {
        let producer = ViewWidgetProducer::single("clock", bench_clock_widget, |_, _| {
            Ok(WidgetTimelineMeta::default())
        });
        let mut session = producer
            .begin_batch("clock", WidgetFamily::SystemSmall, &[])
            .expect("begin batch");
        let mut publisher = WidgetScenePublisher::new();
        let mut input = WidgetEntryInput {
            kind: "clock",
            family: WidgetFamily::SystemSmall,
            config: &[],
            effective_epoch_s: 0,
            state_bytes: &[],
        };

        let store = session.render_entry(&input).expect("warm");
        let _ = publisher.publish(store).expect("warm publish");

        c.bench_function("widgets_view_24_entry_batch_reuse", |b| {
            b.iter(|| {
                let mut total_nodes = 0u64;
                for hour in 0..24i64 {
                    input.effective_epoch_s = black_box(hour);
                    let store = session.render_entry(&input).expect("render");
                    let view = publisher.publish(store).expect("publish");
                    total_nodes += u64::from(view.node_capacity);
                }
                black_box(total_nodes)
            });
        });
    }

    fn bench_worker_warm_render(c: &mut Criterion) {
        let producer: Arc<dyn WidgetProducer> = Arc::new(ViewWidgetProducer::single(
            "clock",
            bench_clock_widget,
            |_, _| Ok(WidgetTimelineMeta::default()),
        ));
        let worker = WidgetLocalWorker::spawn(producer).expect("spawn worker");
        let input = WidgetEntryInput {
            kind: "clock",
            family: WidgetFamily::SystemSmall,
            config: &[],
            effective_epoch_s: 0,
            state_bytes: &[],
        };
        let _ = worker.render(input).expect("warm");

        c.bench_function("widgets_view_worker_warm_render", |b| {
            let mut tick = 1i64;
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut req = input;
                req.effective_epoch_s = black_box(tick);
                let frame = worker.render(req).expect("worker render");
                black_box(frame.frame_id())
            });
        });
    }

    criterion_group!(benches, bench_view_24_entry_batch, bench_worker_warm_render);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
