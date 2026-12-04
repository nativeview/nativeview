//! Criterion benchmarks for `nativeview-widgets`:
//! - 24-entry `NvWidgetBatch` reuse latency
//! - `WidgetScenePublisher::publish` latency
//! - `WidgetActionRouter::lookup_spec` sorted-slice binary search latency

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_codec::NvCodec;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{register_core_tables, Layout, TextContent, Typography, Visual};
    use nativeview_widgets::{
        register_widget_tables, widget_action, NvWidgetBatch, WidgetActionBinding,
        WidgetActionRouter, WidgetBatchSession, WidgetDomain, WidgetEntryInput, WidgetError,
        WidgetFamily, WidgetProducer, WidgetScenePublisher, WidgetStyleRow, WidgetTimelineMeta,
    };

    #[derive(Debug, Clone, Default, NvCodec)]
    struct BenchDomain {
        count: u64,
    }

    #[derive(Debug, Clone, NvCodec)]
    enum BenchOp {
        Add(u64),
    }

    impl WidgetDomain for BenchDomain {
        type Op = BenchOp;
        fn apply(&mut self, op: &Self::Op) {
            let BenchOp::Add(n) = *op;
            self.count = self.count.saturating_add(n);
        }
    }

    #[widget_action(name = "bench.v1.a0", reload = "bench")]
    fn act_0(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a1", reload = "bench")]
    fn act_1(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a2", reload = "bench")]
    fn act_2(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a3", reload = "bench")]
    fn act_3(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a4", reload = "bench")]
    fn act_4(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a5", reload = "bench")]
    fn act_5(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a6", reload = "bench")]
    fn act_6(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }
    #[widget_action(name = "bench.v1.a7", reload = "bench")]
    fn act_7(n: u64) -> BenchOp {
        BenchOp::Add(n)
    }

    struct ReusableBenchSession {
        store: NodeStore,
        changes: ChangeSet,
        title_node: NodeId,
        body_node: NodeId,
        rendered: bool,
    }

    impl ReusableBenchSession {
        fn new() -> Self {
            register_core_tables();
            register_widget_tables();
            let mut store = NodeStore::new();
            let mut tx = store.tx();
            let card = tx.create();
            let title_node = tx.create();
            let body_node = tx.create();
            tx.set_children(NodeId::ROOT, &[card]);
            tx.set_children(card, &[title_node, body_node]);
            tx.edit::<Visual>(card).background(Rgba::WHITE);
            WidgetStyleRow::write(
                &mut tx,
                card,
                &WidgetStyleRow::new().container_relative_shape(true),
            );
            tx.edit::<Layout>(title_node).flex_grow(1.0);
            tx.edit::<Typography>(title_node).font_size(14.0);
            tx.edit::<TextContent>(title_node).text("Hourly");
            tx.edit::<TextContent>(body_node).text("00:00");
            act_0(1).write_to(&mut tx, body_node);
            let mut changes = ChangeSet::default();
            tx.commit_into(&mut changes);
            Self {
                store,
                changes,
                title_node,
                body_node,
                rendered: false,
            }
        }
    }

    impl WidgetBatchSession for ReusableBenchSession {
        fn render_entry(&mut self, input: &WidgetEntryInput<'_>) -> Result<&NodeStore, WidgetError> {
            let mut tx = self.store.tx();
            let label = match input.effective_epoch_s % 4 {
                0 => "00:00",
                1 => "01:00",
                2 => "02:00",
                _ => "03:00",
            };
            tx.edit::<TextContent>(self.title_node).text("Hourly");
            tx.edit::<TextContent>(self.body_node).text(label);
            tx.commit_into(&mut self.changes);
            self.rendered = true;
            Ok(&self.store)
        }

        fn current_store(&self) -> Option<&NodeStore> {
            self.rendered.then_some(&self.store)
        }
    }

    struct BenchProducer;

    impl WidgetProducer for BenchProducer {
        fn get_timeline(
            &self,
            _kind: &str,
            _family: WidgetFamily,
            _config: &[u8],
        ) -> Result<WidgetTimelineMeta, WidgetError> {
            Ok(WidgetTimelineMeta::default())
        }

        fn begin_batch(
            &self,
            _kind: &str,
            _family: WidgetFamily,
            _config: &[u8],
        ) -> Result<Box<dyn WidgetBatchSession>, WidgetError> {
            Ok(Box::new(ReusableBenchSession::new()))
        }
    }

    fn bench_widgets(c: &mut Criterion) {
        let producer = BenchProducer;
        let mut batch = NvWidgetBatch::begin_with(&producer, "bench", WidgetFamily::SystemSmall, &[])
            .expect("begin_batch");
        // Warm up slab capacities once.
        let _ = batch.render_entry_view(0, &[]).expect("warmup");

        c.bench_function("widgets_batch_24_entries_reuse", |b| {
            b.iter(|| {
                for hour in 0..24i64 {
                    let view = batch
                        .render_entry_view(black_box(hour * 3600), black_box(&[]))
                        .expect("render");
                    black_box(view.frame_id);
                }
            });
        });

        let session = ReusableBenchSession::new();
        let mut publisher = WidgetScenePublisher::new();
        let _ = publisher.publish(&session.store).expect("warmup");

        c.bench_function("widgets_scene_publisher_publish", |b| {
            b.iter(|| {
                let view = publisher.publish(black_box(&session.store)).expect("publish");
                black_box(view.frame_id);
            });
        });

        let router = WidgetActionRouter::builder()
            .action::<BenchDomain>(act_0::descriptor())
            .action::<BenchDomain>(act_1::descriptor())
            .action::<BenchDomain>(act_2::descriptor())
            .action::<BenchDomain>(act_3::descriptor())
            .action::<BenchDomain>(act_4::descriptor())
            .action::<BenchDomain>(act_5::descriptor())
            .action::<BenchDomain>(act_6::descriptor())
            .action::<BenchDomain>(act_7::descriptor())
            .build()
            .expect("router");

        let target_ids = [
            act_0::ACTION_ID,
            act_3::ACTION_ID,
            act_7::ACTION_ID,
            0xDEAD_BEEF_CAFE_BABEu64,
        ];

        c.bench_function("widgets_action_router_lookup_8", |b| {
            b.iter(|| {
                let mut hits = 0usize;
                for &id in &target_ids {
                    if router.lookup_spec(black_box(id)).is_some() {
                        hits += 1;
                    }
                }
                black_box(hits)
            });
        });
    }

    criterion_group!(benches, bench_widgets);

    pub fn run() {
        benches();
        Criterion::default().configure_from_args().final_summary();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run();
}
