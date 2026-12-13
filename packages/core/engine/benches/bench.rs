//! Criterion benchmarks for `nativeview-engine`: Frame-0 `NV02` keyframe encoding & footer/XXH64
//! validation plus atomic `StateFile` envelope round-trip.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_tables::tables::{
        core_tables_schema_hash, EventSet, Interaction, InteractionEvent, Layout, TextContent,
        Typography, Visual,
    };
    use nativeview_engine::{Frame0File, Frame0Meta, StateFile};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};

    fn build_1k_store() -> NodeStore {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(1_000);
        for i in 0..1_000u32 {
            let mut nm = tx.spawn();
            nm.edit::<Layout>()
                .width(Length::points(240.0))
                .height(Length::points(36.0));
            nm.edit::<Visual>()
                .background(Rgba::rgb((i & 255) as u8, 41, 59))
                .border_radius(6.0)
                .opacity(1.0);
            if i % 2 == 0 {
                nm.edit::<Typography>()
                    .font_size(14.0)
                    .color(Rgba::rgb(241, 245, 249));
                nm.edit::<TextContent>().text("Bench Row Label");
            }
            if i % 8 == 0 {
                nm.edit::<Interaction>().listeners(EventSet::one(InteractionEvent::Press));
            }
            children.push(nm.id());
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut ChangeSet::default());
        store
    }

    fn bench_persistence(c: &mut Criterion) {
        let store = build_1k_store();
        let meta = Frame0Meta {
            table_schema_hash: core_tables_schema_hash(),
            app_build_id: nativeview_engine::AppBuildId(0x0001_0002_0003_0004),
            env_hash: 0x0005_0006_0007_0008,
        };
        let encoded_frame0 = Frame0File::encode(&store, meta).expect("encode bench frame0");

        c.bench_function("frame0_encode_1k_nodes", |b| {
            b.iter(|| {
                let bytes = Frame0File::encode(black_box(&store), black_box(meta))
                    .expect("encode bench frame0");
                black_box(bytes.len())
            });
        });

        c.bench_function("frame0_validate_1k_nodes", |b| {
            b.iter(|| {
                let (footer, payload) =
                    Frame0File::validate_bytes(black_box(&encoded_frame0), black_box(meta))
                        .expect("valid bench frame0");
                black_box((footer.node_count, payload.len()))
            });
        });

        let payload = vec![0xA5u8; 4096];
        c.bench_function("state_file_envelope_roundtrip_4k", |b| {
            b.iter(|| {
                let env = StateFile::encode_envelope(1, black_box(&payload))
                    .expect("valid state envelope");
                let decoded = StateFile::decode_envelope(black_box(&env), 1)
                    .expect("valid decoded state");
                black_box(decoded.len())
            });
        });
    }

    /// `InputChain` dispatch on one key down: empty (one branch), two pass-through interceptors
    /// through `&mut` and through the re-entrant shared cell (the Web registry's path).
    fn bench_input_chain(c: &mut Criterion) {
        use std::cell::RefCell;

        use nativeview_abi::{EventBatchBuf, EventFlags, SurfaceId, TimestampUs, ValidatedEvent};
        use nativeview_engine::ext::input::{Disposition, InputInterceptor, InterceptorChain, KEY_DOWN};

        struct PassThrough;
        impl InputInterceptor<()> for PassThrough {
            fn intercept(&mut self, ev: &ValidatedEvent<'_>, _: &mut ()) -> Disposition {
                black_box(ev.key_code());
                Disposition::PassThrough
            }
        }

        let mut buf = EventBatchBuf::new();
        buf.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(1), key: "ArrowDown", code: "ArrowDown", flags: EventFlags::EMPTY, key_code: 40 });
        let ev = buf.as_validated().get(0).expect("key down");
        let mut empty = InterceptorChain::<()>::new();
        c.bench_function("input_chain_empty", |b| b.iter(|| black_box(empty.intercept(black_box(&ev), &mut ()))));
        let mut two = InterceptorChain::<()>::new();
        two.push(KEY_DOWN, Box::new(PassThrough));
        two.push(KEY_DOWN, Box::new(PassThrough));
        c.bench_function("input_chain_2_pass_through", |b| b.iter(|| black_box(two.intercept(black_box(&ev), &mut ()))));
        let shared = RefCell::new(two);
        c.bench_function("input_chain_2_pass_through_shared", |b| {
            b.iter(|| black_box(InterceptorChain::intercept_shared(&shared, black_box(&ev), &mut ())))
        });
    }

    #[cfg(feature = "dynamic-loader")]
    fn bench_loader_staging(c: &mut Criterion) {
        use std::io::Write;

        use nativeview_engine::loader::bench_support::{
            bench_in_place_claim_cold, bench_stage_private_copy,
            bench_stage_private_copy_io_fallback,
        };

        const BENCH_DYLIB_BYTES: usize = 64 * 1024 * 1024;
        let root = std::env::temp_dir().join(format!("nv-loader-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fw_dir = root.join("Bench.app").join("Contents").join("Frameworks");
        std::fs::create_dir_all(&fw_dir).expect("create bench fw dir");

        let chunk = vec![0x5Au8; 1024 * 1024];
        let write_dense = |path: &std::path::Path| {
            let mut f = std::fs::File::create(path).expect("create dense bench dylib");
            for _ in 0..(BENCH_DYLIB_BYTES / chunk.len()) {
                f.write_all(&chunk).expect("write dense chunk");
            }
            f.sync_all().expect("sync dense bench dylib");
        };

        let bundle_dylib = fw_dir.join("libnv_app.dylib");
        let dev_dylib = root.join("libnv_app_dev.dylib");
        write_dense(&bundle_dylib);
        write_dense(&dev_dylib);
        let bundle_canon = std::fs::canonicalize(&bundle_dylib).expect("canon bundle");
        let dev_canon = std::fs::canonicalize(&dev_dylib).expect("canon dev");

        let mut group = c.benchmark_group("loader_64mb");
        group.sample_size(20);

        group.bench_function("in_place_claim_cold_bundle", |b| {
            b.iter(|| {
                bench_in_place_claim_cold(
                    black_box(&bundle_dylib),
                    Some(bundle_canon.clone()),
                )
                .expect("bundle cold claim");
            });
        });

        group.bench_function("in_place_claim_cold_sampled", |b| {
            b.iter(|| {
                bench_in_place_claim_cold(black_box(&dev_dylib), Some(dev_canon.clone()))
                    .expect("sampled cold claim");
            });
        });

        group.bench_function("stage_private_copy_default", |b| {
            b.iter(|| {
                let staged = bench_stage_private_copy(&root, black_box(&dev_dylib), "bench-cow", "g1")
                    .expect("stage copy");
                let _ = std::fs::remove_file(staged);
            });
        });

        group.bench_function("stage_private_copy_io_fallback", |b| {
            b.iter(|| {
                let staged = bench_stage_private_copy_io_fallback(
                    &root,
                    black_box(&dev_dylib),
                    "bench-io",
                    "g1",
                )
                .expect("stage fallback");
                let _ = std::fs::remove_file(staged);
            });
        });

        group.finish();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(feature = "dynamic-loader"))]
    fn bench_loader_staging(_c: &mut Criterion) {}

    criterion_group!(benches, bench_persistence, bench_input_chain, bench_loader_staging);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
