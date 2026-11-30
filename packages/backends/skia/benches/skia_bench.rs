//! Criterion benchmarks for `nve-backend-skia`: `SkiaBackend::commit` retained scene updates,
//! `data:image/png;base64,...` decoding,
//! `SlabLru` O(1) hit/miss/churn microbenchmarks, and cached Skia CPU warm frames.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nve_abi::{ColorRgba, SurfaceId};
    use nve_backend_skia::PixelBuffer;
    use nve_backend_skia::slab_lru::{IdentityU64BuildHasher, SlabLru};
    use nve_backend_skia::{decode_image_uri, SkiaBackend};
    use nve_engine::{StoreBackend, Viewport};
    use nve_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
    use nve_tables::tables::{DragAcceptMask, DragDrop, Layout, TextContent, Visual};

    const SAMPLE_PNG_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAJElEQVR42mOQ07T+jw8zgAgerzysGEWBxd4fKHggFOB1JD4MAKjRfBnTmv6zAAAAAElFTkSuQmCC";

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
        c.bench_function("skia_decode_png_data_uri", |b| {
            b.iter(|| {
                let img = decode_image_uri(black_box(SAMPLE_PNG_DATA_URI))
                    .expect("valid bench PNG data URI");
                black_box(img.rgba().len())
            });
        });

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
            use nve_backend_skia::{CpuSkiaSurface, DisplayList, ImageCache, PaintOp};
            use nve_engine::LayoutRect;
            use nve_tables::tables::ImageFit;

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

            // Prove warm DrawImage cost is independent of URI length (16 B vs 16 KiB data URI),
            // even when each handle is resolved BEFORE later sibling images are inserted!
            let short_uri = "nve-b://short16!".to_owned();
            let long_uri = format!("nve-b://{}", "x".repeat(16 * 1024));
            let sibling_uri = "nve-b://sibling-inserted-after".to_owned();
            let cache = ImageCache::shared();
            cache
                .insert_raw_rgba(&short_uri, 16, 16, vec![180u8; 16 * 16 * 4])
                .expect("insert short uri img");
            let short_handle = cache.resolve_cached_handle(&short_uri);
            cache
                .insert_raw_rgba(&long_uri, 16, 16, vec![180u8; 16 * 16 * 4])
                .expect("insert long uri img");
            let long_handle = cache.resolve_cached_handle(&long_uri);
            cache
                .insert_raw_rgba(&sibling_uri, 16, 16, vec![120u8; 16 * 16 * 4])
                .expect("insert sibling img after handle resolution");
            let short_dl = DisplayList {
                ops: vec![PaintOp::DrawImage {
                    rect: LayoutRect {
                        x: 4.0,
                        y: 4.0,
                        width: 32.0,
                        height: 32.0,
                    },
                    radius: 0.0,
                    resolved: short_handle,
                    src: short_uri,
                    fit: ImageFit::Fill,
                }],
            };
            let long_dl = DisplayList {
                ops: vec![PaintOp::DrawImage {
                    rect: LayoutRect {
                        x: 4.0,
                        y: 4.0,
                        width: 32.0,
                        height: 32.0,
                    },
                    radius: 0.0,
                    resolved: long_handle,
                    src: long_uri,
                    fit: ImageFit::Fill,
                }],
            };
            let mut img_cpu = CpuSkiaSurface::new(64, 64).expect("img bench surface");
            img_cpu
                .render_cached_with_plugins(&short_dl, 1.0, ColorRgba::BLACK, None)
                .expect("warm short img");
            img_cpu
                .render_cached_with_plugins(&long_dl, 1.0, ColorRgba::BLACK, None)
                .expect("warm long img");
            img_cpu.reset_cache_stats();
            img_cpu
                .render_cached_with_plugins(&short_dl, 1.0, ColorRgba::BLACK, None)
                .expect("verify short fast hit");
            img_cpu
                .render_cached_with_plugins(&long_dl, 1.0, ColorRgba::BLACK, None)
                .expect("verify long fast hit");
            assert_eq!(
                img_cpu.cache_stats().image_fast_hits,
                2,
                "both pre-resolved handles must hit lock-free fast path after sibling insert"
            );
            c.bench_function("skia_draw_image_warm_16b_uri", |b| {
                b.iter(|| {
                    img_cpu
                        .render_cached_with_plugins(
                            black_box(&short_dl),
                            1.0,
                            ColorRgba::BLACK,
                            None,
                        )
                        .expect("short uri draw");
                    black_box(img_cpu.cache_stats().image_fast_hits)
                });
            });
            c.bench_function("skia_draw_image_warm_16kb_uri", |b| {
                b.iter(|| {
                    img_cpu
                        .render_cached_with_plugins(
                            black_box(&long_dl),
                            1.0,
                            ColorRgba::BLACK,
                            None,
                        )
                        .expect("long uri draw");
                    black_box(img_cpu.cache_stats().image_fast_hits)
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
        use nve_backend_skia::{InteractionState, StateStyleRule};
        use nve_store::RowPatch;
        use nve_tables::tables::{Interaction, Position, StateRules};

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
                let rules = StateRules::new(vec![StateStyleRule::new(InteractionState::HOVER, patch)]);
                let nodes: Vec<NodeId> = (0..500)
                    .map(|i| {
                        let mut nm = tx.spawn();
                        nm.edit::<Layout>().width(Length::points(120.0)).height(Length::points(24.0));
                        nm.edit::<Visual>().background(Rgba::rgb(30, 41, 59));
                        if i == 0 {
                            nm.edit::<Interaction>().state_rules(Some(rules.clone()));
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
            c.bench_function(name, |b| {
                b.iter(|| {
                    let enter = backend.pointer_move(&store, black_box(10.0), black_box(10.0));
                    let leave = backend.pointer_move(&store, black_box(390.0), black_box(11_990.0));
                    black_box((enter, leave))
                });
            });
        }
    }

    fn bench_golden_diff_720p(c: &mut Criterion) {
        use nve_backend_skia::golden::{diff_pixel_buffers, GoldenDiffConfig, MaskRegion};

        let (w, h) = (1280u32, 720u32);
        let mut expected = PixelBuffer::new_transparent_rgba(w, h);
        expected.fill_rect_rgba(0, 0, 640, 720, ColorRgba::rgba(15, 23, 42, 255));
        expected.fill_rect_rgba(640, 0, 1280, 720, ColorRgba::rgba(241, 245, 249, 255));
        let strict_actual = expected.clone();

        let strict_cfg = GoldenDiffConfig::strict();
        c.bench_function("golden_diff_720p_strict", |b| {
            b.iter(|| {
                let rep = diff_pixel_buffers(
                    black_box(&expected),
                    black_box(&strict_actual),
                    black_box(&strict_cfg),
                    None,
                )
                .expect("strict 720p diff");
                black_box(rep.mismatched_pixels)
            });
        });

        let mut aa_actual = expected.clone();
        for y in 0..h {
            aa_actual.set_rgba(640, y, 128, 134, 146, 255);
        }
        aa_actual.fill_rect_rgba(16, 16, 176, 48, ColorRgba::rgba(255, 120, 40, 200));
        aa_actual.fill_rect_rgba(1100, 660, 1260, 704, ColorRgba::rgba(56, 189, 248, 180));

        let yiq_cfg = GoldenDiffConfig::cross_os_perceptual()
            .with_mask(MaskRegion::new(16, 16, 160, 32))
            .with_mask(MaskRegion::new(1100, 660, 160, 44));
        c.bench_function("golden_diff_720p_yiq_aa_2_masks", |b| {
            b.iter(|| {
                let rep = diff_pixel_buffers(
                    black_box(&expected),
                    black_box(&aa_actual),
                    black_box(&yiq_cfg),
                    None,
                )
                .expect("yiq aa 720p diff");
                black_box((rep.mismatched_pixels, rep.aa_ignored_pixels))
            });
        });
    }

    criterion_group!(
        benches,
        bench_skia_backend,
        bench_hit_test_drop_zone_1000_nodes,
        bench_hover_state_patch_500_nodes,
        bench_golden_diff_720p
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
