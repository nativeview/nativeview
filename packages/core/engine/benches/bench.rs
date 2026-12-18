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

    fn build_semantic_bench_tree(node_count: usize) -> (nativeview_store::NodeStore, String) {
        use nativeview_abi::NodeId;
        use nativeview_store::{ChangeSet, NodeStore};
        use nativeview_tables::tables::{
            Accessibility, AriaRelations, AriaRole, DebugId, Display, Layout, TextContent,
            register_core_tables,
        };
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let target_label = format!("Action Label {}", (node_count / 10 - 1) * 10);
        {
            let mut tx = store.tx();
            let mut children = Vec::with_capacity(node_count);
            for i in 0..node_count {
                let n = tx.create();
                if i % 10 == 0 {
                    tx.edit::<DebugId>(n).id(&format!("lbl-{i}"));
                    tx.edit::<Layout>(n).display(Display::None);
                    tx.edit::<TextContent>(n).text(&format!("Action Label {i}"));
                } else if i % 10 == 1 {
                    tx.edit::<Accessibility>(n)
                        .role(Some(AriaRole::Button))
                        .relations(Some(&AriaRelations {
                            labelled_by: format!("lbl-{}", i - 1),
                            ..Default::default()
                        }));
                } else {
                    tx.edit::<TextContent>(n).text("Body copy");
                }
                children.push(n);
            }
            tx.set_children(NodeId::ROOT, &children);
            tx.commit_into(&mut changes);
        }
        (store, target_label)
    }

    fn build_nested_paragraph_tree(paragraphs: usize, depth: usize) -> nativeview_store::NodeStore {
        use nativeview_abi::NodeId;
        use nativeview_store::{ChangeSet, NodeStore};
        use nativeview_tables::tables::{Display, Layout, TextContent, register_core_tables};
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let mut roots = Vec::with_capacity(paragraphs);
            for _ in 0..paragraphs {
                let para = tx.create();
                tx.edit::<TextContent>(para).text("Paragraph ");
                let mut parent = para;
                for _ in 0..depth {
                    let span = tx.create();
                    tx.edit::<Layout>(span).display(Display::Inline);
                    tx.edit::<TextContent>(span).text("styled ");
                    tx.set_children(parent, &[span]);
                    parent = span;
                }
                roots.push(para);
            }
            tx.set_children(NodeId::ROOT, &roots);
            tx.commit_into(&mut changes);
        }
        store
    }

    fn bench_semantics_queries(c: &mut Criterion) {
        use core::ops::ControlFlow;
        use nativeview_engine::semantics::SemanticScratch;
        use nativeview_engine::semantics_query::{RoleQuery, SemanticTree, TextMatch};
        use nativeview_tables::tables::AriaRole;

        let (store_1k, label_1k) = build_semantic_bench_tree(1_000);
        let mut scratch_1k = SemanticScratch::with_capacity(1_000);
        let query_1k = RoleQuery::new(AriaRole::Button).name(TextMatch::Exact(&label_1k));
        c.bench_function("semantics_visit_by_role_1k_labelledby", |b| {
            b.iter(|| {
                let mut found = None;
                SemanticTree::new(black_box(&store_1k)).visit_by_role(
                    black_box(query_1k),
                    &mut scratch_1k,
                    |id| {
                        found = Some(id);
                        ControlFlow::Break(())
                    },
                );
                black_box(found)
            });
        });

        c.bench_function("semantics_find_by_role_1k_labelledby", |b| {
            b.iter(|| {
                black_box(
                    SemanticTree::new(black_box(&store_1k))
                        .find_by_role(AriaRole::Button, black_box(label_1k.as_str())),
                )
            });
        });

        let (store_10k, label_10k) = build_semantic_bench_tree(10_000);
        let mut scratch_10k = SemanticScratch::with_capacity(10_000);
        let query_10k = RoleQuery::new(AriaRole::Button).name(TextMatch::Exact(&label_10k));
        c.bench_function("semantics_visit_by_role_10k_labelledby", |b| {
            b.iter(|| {
                let mut found = None;
                SemanticTree::new(black_box(&store_10k)).visit_by_role(
                    black_box(query_10k),
                    &mut scratch_10k,
                    |id| {
                        found = Some(id);
                        ControlFlow::Break(())
                    },
                );
                black_box(found)
            });
        });

        let store_para = build_nested_paragraph_tree(200, 20);
        let mut scratch_para = SemanticScratch::with_capacity(5_000);
        c.bench_function("semantics_visit_by_role_200_nested_paragraphs", |b| {
            b.iter(|| {
                let mut count = 0usize;
                SemanticTree::new(black_box(&store_para)).visit_by_role(
                    RoleQuery::new(AriaRole::Text),
                    &mut scratch_para,
                    |_| {
                        count += 1;
                        ControlFlow::Continue(())
                    },
                );
                black_box(count)
            });
        });
    }

    fn bench_row_patch_view_snapshots(c: &mut Criterion) {
        use nativeview_abi::ColorRgba;
        use nativeview_engine::{
            apply_patch_view_to_layout, apply_patch_view_to_layout_ext, apply_patch_view_to_visual,
            transform_from_patch_view, LayoutSnapshot, VisualSnapshot,
        };
        use nativeview_store::{FlatResource, RowPatch, RowPatchView};
        use nativeview_tables::{LayoutExt, StylePatchExt};

        nativeview_tables::tables::register_core_tables();
        let patch = RowPatch::new()
            .bg(ColorRgba::rgb(15, 23, 42))
            .opacity(0.85)
            .radius(8.0)
            .flex_row()
            .width_px(240.0)
            .padding(16.0)
            .rotate(12.0);
        let mut words = Vec::new();
        assert!(patch.write_words(&mut words));
        let view = RowPatchView::from_words(&words).expect("valid patch view");

        c.bench_function("engine_row_patch_view_snapshots", |b| {
            b.iter(|| {
                let mut vis = VisualSnapshot::default();
                let mut lay = LayoutSnapshot::default();
                let mut ext = LayoutExt::default();
                apply_patch_view_to_visual(black_box(view), &mut vis);
                apply_patch_view_to_layout(black_box(view), &mut lay);
                apply_patch_view_to_layout_ext(black_box(view), &mut ext);
                let tf = transform_from_patch_view(black_box(view));
                black_box((vis.background.to_u32(), lay.gap, ext.aspect_ratio, tf.is_some()))
            });
        });
    }

    fn bench_corner_morph(c: &mut Criterion) {
        use nativeview_engine::shape::{emit_box_shape, BoxShapeExt, PathVerb};
        use nativeview_tables::shape::{BoxShape, CornerSpec, DimCoord};

        let from = BoxShape::Inset {
            top: DimCoord::px(2.0),
            right: DimCoord::ZERO,
            bottom: DimCoord::px(2.0),
            left: DimCoord::ZERO,
            corners: [
                CornerSpec::round(12.0),
                CornerSpec::scoop(12.0),
                CornerSpec::notch(8.0),
                CornerSpec::bevel(10.0),
            ],
        };
        let to = BoxShape::Rect { corners: [CornerSpec::squircle(28.0); 4] };
        c.bench_function("engine_corner_morph_lerp_emit", |b| {
            let mut i = 0u32;
            b.iter(|| {
                i = (i + 1) % 61;
                let shape = black_box(&from).lerp(black_box(&to), i as f32 / 60.0).expect("rect-like");
                let mut acc = 0.0f32;
                emit_box_shape(&shape, 0.0, 0.0, 240.0, 96.0, 0.0, |v| {
                    if let PathVerb::CubicTo { x, y, .. } = v {
                        acc += x + y;
                    }
                });
                black_box(acc)
            });
        });
    }

    criterion_group!(
        benches,
        bench_persistence,
        bench_input_chain,
        bench_loader_staging,
        bench_semantics_queries,
        bench_row_patch_view_snapshots,
        bench_corner_morph
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
