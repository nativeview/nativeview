//! Criterion benchmarks for `nativeview-backend-skia`: `SkiaBackend::commit` retained scene updates,
//! `data:image/png;base64,...` decoding,
//! `SlabLru` O(1) hit/miss/churn microbenchmarks, and cached Skia CPU warm frames.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_abi::{ColorRgba, SurfaceId};
    use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};
    use nativeview_backend_skia::SkiaBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{DragAcceptMask, DragDrop, Layout, TextContent, Visual};

    fn bench_skia_backend(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let ids: Vec<NodeId> = {
            let mut tx = store.tx();
            let nodes: Vec<NodeId> = (0..64)
                .map(|i| {
                    let mut nm = tx.spawn();
                    nm.edit::<Layout>()
                        .width(Length::points(180.0))
                        .height(Length::points(28.0));
                    nm.edit::<Visual>()
                        .background(Rgba::rgb(37, 99, 235))
                        .border_radius(6.0);
                    if i % 4 == 0 {
                        nm.edit::<TextContent>().text("Skia Card");
                    }
                    nm.id()
                })
                .collect();
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
            nodes
        };

        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 320.0,
                height: 240.0,
                scale_factor: 1.0,
            },
        );
        backend
            .commit(&store, &changes)
            .expect("initial skia bench commit");
        // Snapshot the opaque 64-card frame BEFORE the opacity-mutating commit bench so the warm
        // Skia CPU frame benchmark measures realistic opaque cards (not 64 full-screen saveLayers).
        let opaque_list = backend.materialize_display_list().clone();

        let mut tick = 0u32;
        c.bench_function("skia_commit_and_display_list_64_nodes", |b| {
            b.iter(|| {
                tick = tick.wrapping_add(1);
                let mut tx = store.tx();
                tx.edit::<Visual>(ids[(tick as usize) % ids.len()])
                    .opacity(((tick & 255) as f32) / 255.0);
                tx.commit_into(&mut changes);
                backend
                    .commit(&store, &changes)
                    .expect("incremental skia commit");
                black_box(backend.scene().stats().composite_fast_paths)
            });
        });

        let opacity_layers_list = backend.materialize_display_list().clone();

        // SlabLru O(1) hit, miss+evict, and 10k churn microbenchmarks.
        let mut lru_hit: SlabLru<u64, u64, IdentityU64BuildHasher> =
            SlabLru::with_initial_capacity_and_hasher(1024, 1024 * 64, 1024, IdentityU64BuildHasher);
        for i in 0..1024u64 {
            lru_hit.insert(i, i.wrapping_mul(31), 64);
        }
        let mut k = 0u64;
        c.bench_function("slab_lru_hit", |b| {
            b.iter(|| {
                k = (k + 1) & 1023;
                black_box(lru_hit.get_mut(&black_box(k)).copied())
            });
        });

        let mut lru_evict: SlabLru<u64, u64, IdentityU64BuildHasher> =
            SlabLru::with_initial_capacity_and_hasher(256, 256 * 64, 256, IdentityU64BuildHasher);
        for i in 0..256u64 {
            lru_evict.insert(i, i, 64);
        }
        let mut next_key = 256u64;
        c.bench_function("slab_lru_miss_evict", |b| {
            b.iter(|| {
                next_key = next_key.wrapping_add(1);
                lru_evict.insert(black_box(next_key), next_key, 64);
                black_box(lru_evict.len())
            });
        });

        c.bench_function("slab_lru_10k_churn", |b| {
            b.iter(|| {
                let mut lru: SlabLru<u64, u64, IdentityU64BuildHasher> =
                    SlabLru::with_initial_capacity_and_hasher(
                        2048,
                        2048 * 64,
                        2048,
                        IdentityU64BuildHasher,
                    );
                for i in 0..10_000u64 {
                    lru.insert(black_box(i), i, 64);
                }
                black_box(lru.evictions())
            });
        });

        {
            use nativeview_backend_skia::CpuSkiaSurface;

            let mut cpu = CpuSkiaSurface::new(320, 240).expect("bench cpu skia surface");
            cpu.render_cached_with_plugins(&opaque_list, 1.0, ColorRgba::BLACK, None)
                .expect("warm bench cpu frame");
            c.bench_function("skia_cpu_cached_warm_frame_320x240", |b| {
                b.iter(|| {
                    cpu.render_cached_with_plugins(
                        black_box(&opaque_list),
                        1.0,
                        ColorRgba::BLACK,
                        None,
                    )
                    .expect("bench warm render");
                    black_box(cpu.cache_stats().text_blob_hits)
                });
            });

            // Also benchmark the 64-layer SaveOpacity stress list to track offscreen layer cost.
            cpu.render_cached_with_plugins(&opacity_layers_list, 1.0, ColorRgba::BLACK, None)
                .expect("warm opacity layers frame");
            c.bench_function("skia_cpu_64_opacity_layers_320x240", |b| {
                b.iter(|| {
                    cpu.render_cached_with_plugins(
                        black_box(&opacity_layers_list),
                        1.0,
                        ColorRgba::BLACK,
                        None,
                    )
                    .expect("bench opacity layers render");
                    black_box(cpu.cache_stats().text_blob_hits)
                });
            });
        }
    }

    #[inline(never)]
    fn hit_test_drop_zone_bench(backend: &SkiaBackend, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        backend.hit_test_drop_zone(store, x, y)
    }

    fn bench_hit_test_drop_zone_1000_nodes(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let nodes: Vec<NodeId> = (0..1_000)
                .map(|i| {
                    let mut nm = tx.spawn();
                    nm.edit::<Layout>()
                        .width(Length::points(120.0))
                        .height(Length::points(24.0));
                    nm.edit::<Visual>().background(Rgba::rgb(30, 41, 59));
                    if i % 25 == 0 {
                        nm.edit::<DragDrop>().accept(DragAcceptMask::INTERNAL | DragAcceptMask::FILES);
                    }
                    nm.id()
                })
                .collect();
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }
        let mut backend = SkiaBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width: 400.0,
                height: 24_000.0,
                scale_factor: 1.0,
            },
        );
        backend.commit(&store, &changes).expect("commit 1000 nodes");

        let mut step = 0u32;
        c.bench_function("skia_hit_test_drop_zone_1000_nodes", |b| {
            b.iter(|| {
                step = (step + 1) % 40;
                let y = black_box((step * 25) as f32 * 24.0 + 12.0);
                black_box(hit_test_drop_zone_bench(&backend, &store, black_box(60.0), y))
            });
        });
    }

    /// A `:hover` pseudo-state flip on one of 500 cards: a paint-only patch repaints the card,
    /// a `position` box patch re-runs layout and (today) resyncs the whole retained scene
    /// (`InteractionChange::relayout` -> `sync_full_scene`). The gap is the cost a subtree-scoped
    /// resync would remove (docs/BACKLOG.md).
    fn bench_hover_state_patch_500_nodes(c: &mut Criterion) {
        use nativeview_backend_skia::InteractionState;
        use nativeview_store::RowPatch;
        use nativeview_tables::rules::{StyleRule, StyleRules};
        use nativeview_tables::tables::{Position, Responsive};

        let mut paint = RowPatch::new();
        paint.set(Visual::BACKGROUND, Rgba::rgb(220, 38, 38));
        let mut layout = RowPatch::new();
        layout.set(Layout::POSITION, Position::Absolute);
        for (name, patch) in [
            ("skia_hover_paint_patch_500_nodes", paint),
            ("skia_hover_layout_patch_full_resync_500_nodes", layout),
        ] {
            let mut store = NodeStore::new();
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                let rules = StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, patch)]);
                let nodes: Vec<NodeId> = (0..500)
                    .map(|i| {
                        let mut nm = tx.spawn();
                        nm.edit::<Layout>().width(Length::points(120.0)).height(Length::points(24.0));
                        nm.edit::<Visual>().background(Rgba::rgb(30, 41, 59));
                        if i == 0 {
                            nm.edit::<Responsive>().style_rules(Some(&rules));
                        }
                        nm.id()
                    })
                    .collect();
                tx.set_children(NodeId::ROOT, &nodes);
                tx.commit_into(&mut changes);
            }
            let mut backend = SkiaBackend::new();
            backend.set_viewport(
                SurfaceId::ROOT,
                Viewport { width: 400.0, height: 12_000.0, scale_factor: 1.0 },
            );
            backend.commit(&store, &changes).expect("commit 500 nodes");
            let mut out = nativeview_abi::EventBatchBuf::new();
            c.bench_function(name, |b| {
                b.iter(|| {
                    use nativeview_abi::InteractionEvent::PointerMove;
                    out.clear();
                    let enter = backend.resolve_mouse(&store, PointerMove, black_box(10.0), black_box(10.0), &mut out).changed;
                    let leave = backend.resolve_mouse(&store, PointerMove, black_box(390.0), black_box(11_990.0), &mut out).changed;
                    black_box((enter, leave))
                });
            });
        }
    }

    fn bench_inset_shadow_path_cache_and_max_lines_shaping(c: &mut Criterion) {
        use nativeview_abi::ColorRgba;
        use nativeview_backend_skia::text::CosmicTextEngine;
        use nativeview_backend_skia::{CpuSkiaSurface, DisplayList, PaintOp};
        use nativeview_engine::LayoutRect;
        use nativeview_layout::{TextMeasurer, TextStyle};

        let mut ops = Vec::with_capacity(64);
        for i in 0..64u32 {
            let x = ((i % 8) as f32) * 90.0 + 8.0;
            let y = ((i / 8) as f32) * 70.0 + 8.0;
            ops.push(PaintOp::DrawShadow {
                rect: LayoutRect { x, y, width: 76.0, height: 54.0 },
                radius: 10.0,
                offset_x: 0.0,
                offset_y: 2.0,
                blur_radius: 8.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(15, 23, 42, 160),
                border_width: 0.0,
                inset: true,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            });
        }
        let dl = DisplayList { ops };
        let mut cpu = CpuSkiaSurface::new(740, 580).expect("inset shadow bench surface");
        cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::WHITE, None)
            .expect("warm inset shadow");
        c.bench_function("skia_inset_shadow_blur_warm_64_cards", |b| {
            b.iter(|| {
                cpu.render_cached_with_plugins(black_box(&dl), 1.0, ColorRgba::WHITE, None)
                    .expect("bench inset shadow");
                black_box(cpu.cache_stats().inset_shadow_path_hits)
            });
        });

        let engine = CosmicTextEngine::shared();
        let mut long_text = String::from("First visible preview line\nSecond visible preview line");
        for i in 0..400 {
            long_text.push_str("\nHidden overflow paragraph line number ");
            long_text.push_str(&i.to_string());
        }
        let style_clamped = TextStyle { font_size: 16.0, max_lines: 2, ..TextStyle::default() };
        c.bench_function("skia_text_max_lines_2_over_400_paragraphs_cold", |b| {
            b.iter(|| {
                engine.clear_caches();
                black_box(engine.measure_metrics(black_box(&long_text), &style_clamped, Some(300.0)))
            });
        });
    }

    fn bench_filter_stage_hash_cache(c: &mut Criterion) {
        use nativeview_abi::ColorRgba;
        use nativeview_backend_skia::{CpuSkiaSurface, DisplayList, PaintOp};
        use nativeview_engine::LayoutRect;
        use nativeview_store::Rgba;
        use nativeview_tables::filter::{Filter, FilterList};
        use nativeview_tables::tables::CornerCurve;

        let content = FilterList::from_slice(&[
            Filter::Blur(3.0),
            Filter::Grayscale(0.5),
            Filter::DropShadow {
                x: 2.0,
                y: 4.0,
                blur: 2.0,
                spread: 1.5,
                color: Rgba::new(0, 0, 0, 140),
            },
        ])
        .lower();
        let backdrop = FilterList::from_slice(&[Filter::Blur(6.0), Filter::Saturate(1.4)]).lower();

        let mut ops = Vec::with_capacity(4 * 16 + 1);
        ops.push(PaintOp::FillRoundedRect {
            rect: LayoutRect { x: 0.0, y: 0.0, width: 320.0, height: 320.0 },
            radius: 0.0,
            color: ColorRgba::WHITE,
        });
        for i in 0..16u32 {
            let x = ((i % 4) as f32) * 76.0 + 12.0;
            let y = ((i / 4) as f32) * 76.0 + 12.0;
            let rect = LayoutRect { x, y, width: 64.0, height: 64.0 };
            ops.push(PaintOp::PaintBackdropFilter {
                rect,
                radius: 8.0,
                curve: CornerCurve::Circular,
                shape: None,
                stages: backdrop,
            });
            ops.push(PaintOp::PushFilter(content));
            ops.push(PaintOp::FillRoundedRect {
                rect,
                radius: 8.0,
                color: ColorRgba::rgba(56, 189, 248, 200),
            });
            ops.push(PaintOp::PopFilter);
        }
        let dl = DisplayList { ops };
        let mut cpu = CpuSkiaSurface::new(320, 320).expect("filter bench surface");
        cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::WHITE, None)
            .expect("warm filter bench");
        cpu.reset_cache_stats();

        c.bench_function("skia_filter_stage_hash_cache_warm_16_cards", |b| {
            b.iter(|| {
                cpu.render_cached_with_plugins(black_box(&dl), 1.0, ColorRgba::WHITE, None)
                    .expect("warm filtered frame");
                black_box(cpu.cache_stats().image_filter_hits)
            });
        });

        c.bench_function("skia_filter_stage_hash_cache_cold_16_cards", |b| {
            b.iter(|| {
                cpu.renderer().clear_caches();
                cpu.render_cached_with_plugins(black_box(&dl), 1.0, ColorRgba::WHITE, None)
                    .expect("cold filtered frame");
                black_box(cpu.cache_stats().image_filter_misses)
            });
        });
    }

    criterion_group!(
        benches,
        bench_skia_backend,
        bench_hit_test_drop_zone_1000_nodes,
        bench_hover_state_patch_500_nodes,
        bench_inset_shadow_path_cache_and_max_lines_shaping,
        bench_filter_stage_hash_cache
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
