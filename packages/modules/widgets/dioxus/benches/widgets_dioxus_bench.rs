//! Criterion micro-benchmarks for `nve-widgets-dioxus`:
//! - 24-entry `DioxusWidgetBatchSession` signal update + reconcile + `WidgetScenePublisher::publish`
//! - `WidgetLocalWorker` warm-cache render returning `OwnedWidgetFrame`

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::sync::Arc;

    use criterion::{criterion_group, Criterion};
    use dioxus_core_macro::{component, rsx};
    use dioxus_signals::ReadableExt;
    use nve_dioxus::prelude::*;
    use nve_widgets::{
        WidgetEntryInput, WidgetFamily, WidgetProducer, WidgetScenePublisher, WidgetTimelineMeta,
    };
    use nve_widgets_dioxus::{
        use_widget_entry, widget_style, DioxusWidgetProducer, WidgetLocalWorker,
    };

    #[component]
    fn BenchClockWidget() -> Element {
        let entry = use_widget_entry();
        let snap = entry.read();
        let label = match snap.effective_epoch_s % 4 {
            0 => "00:00",
            1 => "01:00",
            2 => "02:00",
            _ => "03:00",
        };
        rsx! {
            view {
                nve_table: widget_style().container_relative_shape().accentable(),
                text { "{label}" }
            }
        }
    }

    fn bench_dioxus_24_entry_batch(c: &mut Criterion) {
        let producer = DioxusWidgetProducer::single("clock", BenchClockWidget, |_, _| {
            Ok(WidgetTimelineMeta::default())
        });
        let mut session = producer
            .begin_batch("clock", WidgetFamily::SystemSmall, &[])
            .expect("begin batch");
        let mut publisher = WidgetScenePublisher::new();
        let mut input = WidgetEntryInput {
            kind: "clock".to_owned(),
            family: WidgetFamily::SystemSmall,
            config: Vec::new(),
            effective_epoch_s: 0,
            state_bytes: Vec::new(),
        };

        // Warm entry 0.
        let store = session.render_entry(&input).expect("warm");
        let _ = publisher.publish(store).expect("warm publish");

        c.bench_function("widgets_dioxus_24_entry_batch_reuse", |b| {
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
        let producer: Arc<dyn WidgetProducer> = Arc::new(DioxusWidgetProducer::single(
            "clock",
            BenchClockWidget,
            |_, _| Ok(WidgetTimelineMeta::default()),
        ));
        let worker = WidgetLocalWorker::spawn(producer).expect("spawn worker");
        let input = WidgetEntryInput {
            kind: "clock".to_owned(),
            family: WidgetFamily::SystemSmall,
            config: Vec::new(),
            effective_epoch_s: 0,
            state_bytes: Vec::new(),
        };
        let _ = worker.render(input.clone()).expect("warm");

        c.bench_function("widgets_dioxus_worker_warm_render", |b| {
            let mut tick = 1i64;
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut req = input.clone();
                req.effective_epoch_s = black_box(tick);
                let frame = worker.render(req).expect("worker render");
                black_box(frame.frame_id())
            });
        });
    }

    criterion_group!(benches, bench_dioxus_24_entry_batch, bench_worker_warm_render);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
