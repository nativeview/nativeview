//! Criterion benchmarks for `nativeview-backend-web`: SSR HTML5 + deduplicated CSS emission over
//! `NodeStore` and `NV_WEB_STATE` base64 state envelope encode/decode.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    nativeview_test_support::install_counting_allocator!();

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_web::snapshot::{decode_state_envelope, encode_state_envelope};
    use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
    use nativeview_tables::tables::{Layout, TextContent, Visual};
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, SurfaceId, TableSlot};

    fn bench_web_ssr_and_snapshot(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let nodes: Vec<NodeId> = (0..128)
                .map(|i| {
                    let mut nm = tx.spawn();
                    nm.edit::<Layout>()
                        .width(Length::points(280.0))
                        .height(Length::points(40.0));
                    nm.edit::<Visual>()
                        .background(Rgba::rgb(15, 23, 42))
                        .border_radius(8.0);
                    if i % 2 == 0 {
                        nm.edit::<TextContent>().text("SSR Card Label");
                    }
                    nm.id()
                })
                .collect();
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }

        let mut backend = WebBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 1280.0,
                height: 720.0,
                scale_factor: 1.0,
            },
        );
        backend
            .commit(&store, &changes)
            .expect("initial web bench commit");

        let mut sheet = nativeview_backend_web::StyleSheetCache::new();
        let systems = backend.table_registry();
        let rows = store.children(NodeId::ROOT);
        sheet.resolve_node(&store, rows[0], systems);
        let mut resolve_rows = || {
            for &id in rows {
                black_box(sheet.resolve_node(black_box(&store), id, systems));
            }
        };
        let ((), stats) = nativeview_test_support::measure_allocs(&mut resolve_rows);
        assert_eq!(stats.allocs, 0, "style hits: {stats:?}");
        c.bench_function("web_style_hits_128_nodes", |b| b.iter(&mut resolve_rows));

        c.bench_function("web_render_ssr_128_nodes", |b| {
            b.iter(|| {
                let ssr = backend.render_ssr(black_box(&store));
                black_box((ssr.html.len(), ssr.style_css.len()))
            });
        });

        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug0", storage = "sparse")] #[allow(dead_code)] struct BenchPlug0 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug1", storage = "sparse")] #[allow(dead_code)] struct BenchPlug1 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug2", storage = "sparse")] #[allow(dead_code)] struct BenchPlug2 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug3", storage = "sparse")] #[allow(dead_code)] struct BenchPlug3 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug4", storage = "sparse")] #[allow(dead_code)] struct BenchPlug4 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug5", storage = "sparse")] #[allow(dead_code)] struct BenchPlug5 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug6", storage = "sparse")] #[allow(dead_code)] struct BenchPlug6 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug7", storage = "sparse")] #[allow(dead_code)] struct BenchPlug7 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug8", storage = "sparse")] #[allow(dead_code)] struct BenchPlug8 { #[effect(paint)] v: u32 }
        #[derive(NvTable)] #[nv_table(name = "nv.bench.web_plug9", storage = "sparse")] #[allow(dead_code)] struct BenchPlug9 { #[effect(paint)] v: u32 }

        struct BenchPlugSys(TableSlot);
        impl WebTableSystem for BenchPlugSys {
            fn slot(&self) -> TableSlot { self.0 }
            fn capabilities(&self) -> WebTableCaps { WebTableCaps::SSR_ATTRS }
            fn write_ssr_attrs(&self, _s: &NodeStore, _n: NodeId, _id_scope: Option<&str>, out: &mut String) {
                out.push_str(" data-b=\"1\"");
            }
            fn commit_node(
                &self,
                ctx: &mut nativeview_backend_web::WebSystemCommitCtx<'_>,
                _store: &NodeStore,
                node: NodeId,
                _dirty_words: u32,
            ) {
                ctx.set_attr(node, "data-b", "1");
            }
        }

        for slot in [
            BenchPlug0::slot(), BenchPlug1::slot(), BenchPlug2::slot(), BenchPlug3::slot(), BenchPlug4::slot(),
            BenchPlug5::slot(), BenchPlug6::slot(), BenchPlug7::slot(), BenchPlug8::slot(), BenchPlug9::slot(),
        ] {
            backend.register_table_system(BenchPlugSys(slot));
        }

        c.bench_function("web_render_ssr_128_nodes_10_plugins", |b| {
            b.iter(|| {
                let ssr = backend.render_ssr(black_box(&store));
                black_box((ssr.html.len(), ssr.style_css.len()))
            });
        });

        let target = store.children(NodeId::ROOT)[0];
        let mut opacity_toggle = false;
        let mut frame_changes = ChangeSet::default();
        c.bench_function("web_commit_composite_10_plugins", |b| {
            b.iter(|| {
                opacity_toggle = !opacity_toggle;
                let mut tx = store.tx();
                tx.edit::<Visual>(target).opacity(if opacity_toggle { 0.8 } else { 0.9 });
                tx.commit_into(&mut frame_changes);
                let st = backend.commit(black_box(&store), black_box(&frame_changes)).expect("commit");
                black_box(st.mutation_count)
            });
        });

        // Active-plugin benchmark: attach plugin tables onto 32 of the 128 nodes to exercise
        // live slot dispatch + sparse `DenseNodeSlotStore` lookups & steady-state writes.
        let active_nodes: Vec<NodeId> = store.children(NodeId::ROOT).iter().copied().take(32).collect();
        {
            let mut tx = store.tx();
            for (i, &n) in active_nodes.iter().enumerate() {
                if i % 2 == 0 {
                    tx.edit::<BenchPlug0>(n).v(1);
                } else {
                    tx.edit::<BenchPlug1>(n).v(1);
                }
            }
            tx.commit_into(&mut frame_changes);
        }
        backend.commit(&store, &frame_changes).expect("prime active plugins");

        c.bench_function("web_render_ssr_128_nodes_32_active_plugins", |b| {
            b.iter(|| {
                let ssr = backend.render_ssr(black_box(&store));
                black_box((ssr.html.len(), ssr.style_css.len()))
            });
        });

        let mut plug_tick = 2u32;
        c.bench_function("web_commit_active_plugin_10_plugins", |b| {
            b.iter(|| {
                plug_tick = plug_tick.wrapping_add(1);
                let mut tx = store.tx();
                tx.edit::<BenchPlug0>(active_nodes[0]).v(plug_tick);
                tx.commit_into(&mut frame_changes);
                let st = backend.commit(black_box(&store), black_box(&frame_changes)).expect("commit");
                black_box(st.mutation_count)
            });
        });

        let state_bytes = vec![0x42u8; 4096];
        let encoded = encode_state_envelope(2, &state_bytes);
        c.bench_function("web_snapshot_state_envelope_4kb_roundtrip", |b| {
            b.iter(|| {
                let enc = encode_state_envelope(2, black_box(&state_bytes));
                let dec = decode_state_envelope(black_box(&encoded), 2)
                    .expect("valid bench state envelope");
                black_box((enc.len(), dec.len()))
            });
        });
    }

    /// Key hooks: empty (one branch) vs two pass-through interceptors; the replay writes the
    /// one-key batch too (the live listener builds it only when a hook is registered).
    fn bench_web_key_interceptors(c: &mut Criterion) {
        use nativeview_abi::ValidatedEvent;
        use nativeview_backend_web::{WebKeyDown, WebKeyContext};
        use nativeview_engine::ext::input::{Disposition, InputInterceptor};

        struct PassThrough;
        impl InputInterceptor<WebKeyContext> for PassThrough {
            fn intercept(&mut self, ev: &ValidatedEvent<'_>, _: &mut WebKeyContext) -> Disposition {
                black_box(ev.key_code());
                Disposition::PassThrough
            }
        }

        let mut backend = WebBackend::new();
        let key = WebKeyDown::new("ArrowDown", "ArrowDown", 40);
        c.bench_function("web_key_interceptors_empty", |b| {
            b.iter(|| black_box(backend.run_key_down(black_box(&key), || Some(nativeview_abi::KeyOutcome::Consumed))));
        });
        for _ in 0..2 {
            backend.add_key_interceptor(PassThrough);
        }
        c.bench_function("web_key_interceptors_2_pass_through", |b| {
            b.iter(|| black_box(backend.run_key_down(black_box(&key), || Some(nativeview_abi::KeyOutcome::Consumed))));
        });
    }

    criterion_group!(benches, bench_web_ssr_and_snapshot, bench_web_key_interceptors);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
