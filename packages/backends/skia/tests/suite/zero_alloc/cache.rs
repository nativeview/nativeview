//! Zero-allocation steady-state guards (`[INV:bench-and-alloc-guards]`) for `SlabLru`,
//! warm `SkiaCanvasRenderer` `TextBlob` lookups, and warm `CpuSkiaSurface` frames (covering
//! outer + inset shadows, gradients, images, text, and plugins).

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_store::lru::{IdentityU64BuildHasher, SlabLru};

use nativeview_test_support::count_allocs;

static SERIAL_TEST: Mutex<()> = Mutex::new(());

#[test]
fn counting_alloc_probe_detects_real_heap_allocation() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (_, allocs) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![42u8; 128]);
        black_box(v);
    });
    assert!(
        allocs >= 1,
        "CountingAlloc positive probe must observe real heap allocations, got {allocs}"
    );
}

#[test]
fn slab_lru_warm_get_mut_allocates_zero_times() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut lru: SlabLru<u64, u64, IdentityU64BuildHasher> =
        SlabLru::with_initial_capacity_and_hasher(128, 128 * 64, 128, IdentityU64BuildHasher);
    for i in 0..64u64 {
        lru.insert(i, i * 10, 64);
    }

    let (sum, allocs) = count_allocs(|| {
        let mut acc = 0u64;
        for round in 0..100u64 {
            for k in 0..64u64 {
                if let Some(v) = lru.get_mut(&((k + round) % 64)) {
                    acc = acc.wrapping_add(*v);
                }
            }
        }
        acc
    });
    assert!(sum > 0);
    assert_eq!(allocs, 0, "SlabLru warm get_mut must allocate 0 times");
}

#[test]
fn warm_skia_text_blob_lookup_and_cpu_frame_allocate_zero_rust_heap() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::text::TextAlign;
    use nativeview_backend_skia::{
        CpuSkiaSurface, DisplayList, PaintOp, PluginCanvas, SkiaCanvasRenderer, SkiaTableRegistry,
        SkiaTableSystem,
    };
    use skia_safe::{Color, Color4f, Paint, Rect};
    use nativeview_engine::LayoutRect;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, TableSlot};
    use nativeview_tables::paint::{BackgroundFill, GradientStop, LinearGradient};

    #[derive(NvTable)]
    #[nv_table(name = "nv.test.cache_zero_alloc.plugin", storage = "sparse")]
    #[allow(dead_code)]
    struct ZeroAllocPlugin {
        #[effect(paint)]
        color: u32,
    }
    struct ZeroAllocPluginSystem;
    impl nativeview_backend_skia::CompositorTableSystem for ZeroAllocPluginSystem {
        fn slot(&self) -> TableSlot {
            ZeroAllocPlugin::slot()
        }
    }
    impl SkiaTableSystem for ZeroAllocPluginSystem {
        fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
            let Some(row) = store.try_row::<ZeroAllocPlugin>(node) else {
                return false;
            };
            let c = ColorRgba::from_u32(row.color());
            let paint = Paint::new(Color4f::from(Color::from_argb(c.a, c.r, c.g, c.b)), None);
            let (w, h) = (target.width().min(16.0), target.height().min(16.0));
            target.canvas().draw_rect(Rect::from_xywh(0.0, 0.0, w, h), &paint);
            true
        }
    }

    // 1. Warm `SkiaCanvasRenderer::build_cached_text_blob` lookup allocates 0 Rust heap bytes.
    let renderer = SkiaCanvasRenderer::new();
    let warm_blob = renderer.build_cached_text_blob(
        "Zero-alloc cached HarfBuzz TextBlob",
        16.0,
        400,
        TextAlign::Left,
        Some(240.0),
        240.0,
    );
    assert!(warm_blob.is_some());

    let (hits, blob_allocs) = count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..100 {
            if renderer
                .build_cached_text_blob(
                    "Zero-alloc cached HarfBuzz TextBlob",
                    16.0,
                    400,
                    TextAlign::Left,
                    Some(240.0),
                    240.0,
                )
                .is_some()
            {
                count += 1;
            }
        }
        count
    });
    assert_eq!(hits, 100);
    assert_eq!(
        blob_allocs, 0,
        "warm build_cached_text_blob hit must perform 0 Rust heap allocations"
    );

    // 2. Warm `CpuSkiaSurface::render_cached_with_plugins` frame (including outer shadow,
    //    inset shadow, gradient, text, and plugin) allocates 0 Rust heap bytes.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ZeroAllocPlugin>(n)
            .color(ColorRgba::rgb(56, 189, 248).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let mut registry = SkiaTableRegistry::new();
    registry.register(ZeroAllocPluginSystem);

    let dl = DisplayList {
        ops: vec![
            PaintOp::DrawShadow {
                rect: LayoutRect { x: 8.0, y: 8.0, width: 120.0, height: 60.0 },
                radius: 8.0,
                offset_x: 2.0,
                offset_y: 4.0,
                blur_radius: 8.0,
                spread_radius: 0.0,
                color: ColorRgba::rgba(0, 0, 0, 160),
                border_width: 0.0,
                inset: false,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            PaintOp::FillRoundedRectGradient {
                rect: LayoutRect { x: 8.0, y: 8.0, width: 120.0, height: 60.0 },
                radius: 8.0,
                gradient: BackgroundFill::Linear(LinearGradient::new(
                    90.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(37, 99, 235)),
                        GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                    ],
                )),
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            PaintOp::DrawShadow {
                rect: LayoutRect { x: 8.0, y: 8.0, width: 120.0, height: 60.0 },
                radius: 8.0,
                offset_x: 0.0,
                offset_y: 4.0,
                blur_radius: 6.0,
                spread_radius: 2.0,
                color: ColorRgba::rgba(15, 23, 42, 180),
                border_width: 2.0,
                inset: true,
                corner_curve: nativeview_tables::tables::CornerCurve::Circular,
            },
            PaintOp::DrawText {
                rect: LayoutRect { x: 8.0, y: 80.0, width: 180.0, height: 28.0 },
                text: "Steady-state Skia frame".to_owned(),
                font_size: 14.0,
                font_weight: 500,
                text_align: TextAlign::Left,
                color: ColorRgba::WHITE,
            },
            PaintOp::Plugin {
                node_id: plugin_node,
                rect: LayoutRect { x: 180.0, y: 8.0, width: 24.0, height: 24.0 },
                radius: 0.0,
                inherited_text_color: Rgba::WHITE,
                plugin_epoch: 1,
                is_rtl: false,
                is_dark_color_scheme: false,
            },
        ],
    };

    let mut surface = CpuSkiaSurface::new(220, 120).expect("cpu skia surface");
    // Prime every cache (typeface, text blob, Skia image, plugin texture, mask filter, gradient scratch).
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry)))
        .expect("cold frame");
    surface.reset_cache_stats();

    let (_, frame_allocs) = count_allocs(|| {
        for _ in 0..20 {
            surface
                .render_cached_with_plugins(
                    &dl,
                    1.0,
                    ColorRgba::BLACK,
                    Some((&store, &registry)),
                )
                .expect("warm frame");
        }
    });
    let stats = surface.cache_stats();
    assert_eq!(stats.text_blob_misses, 0);
    assert_eq!(stats.plugin_recordings, 0);
    assert_eq!(stats.plugin_hits, 20);
    assert_eq!(stats.mask_filter_misses, 0);
    assert_eq!(stats.mask_filter_hits, 20, "inset blur mask filter must hit cache");
    assert_eq!(stats.shadow_tile_misses, 0);
    assert_eq!(stats.shadow_tile_hits, 20, "outer blurred shadow must hit 9-slice tile cache");
    assert_eq!(stats.inset_shadow_path_misses, 0);
    assert_eq!(
        stats.inset_shadow_path_hits, 20,
        "blurred inset shadow must hit cached non-volatile Path"
    );
    assert_eq!(
        frame_allocs, 0,
        "warm CpuSkiaSurface frame (outer+inset shadows, gradient, text, plugin) must perform 0 Rust heap allocations"
    );
}

#[test]
fn warm_external_texture_draw_plugin_op_is_zero_alloc() {
    use nativeview_abi::ColorRgba;
    use nativeview_backend_skia::{
        CpuSkiaSurface, DisplayList, ExternalMirrorMode, ExternalTextureBinding,
        ExternalTextureQuery, PaintOp, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
        TextureFilter, TextureRects,
    };
    use nativeview_engine::LayoutRect;
    use nativeview_resources::external_frame::{
        CpuFrameDesc, ExternalFrameHub, ExternalFrameLease, ExternalFrameSource, FrameSourceId,
        ExternalTextureId, FrameColorRange, FrameColorSpace, FramePixelFormat, FrameTransfer,
        NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
    };
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, TableSlot};

    #[allow(dead_code)]
    #[derive(NvTable)]
    #[nv_table(name = "nv.test.zero_alloc_ext", storage = "sparse", flags = "publish")]
    struct ZeroAllocExtTable {
        #[effect(realize, paint)]
        #[default(0u32)]
        stream_id: u32,
    }

    struct ZeroAllocExtSystem;

    impl nativeview_backend_skia::CompositorTableSystem for ZeroAllocExtSystem {
        fn slot(&self) -> TableSlot {
            ZeroAllocExtTable::slot()
        }
    }

    impl SkiaTableSystem for ZeroAllocExtSystem {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
            false
        }

        fn is_external_texture_system(&self) -> bool {
            true
        }

        fn external_texture(
            &self,
            store: &NodeStore,
            node: NodeId,
            rect: LayoutRect,
            query: &mut ExternalTextureQuery<'_>,
        ) -> Option<ExternalTextureBinding> {
            let row = store.try_row::<ZeroAllocExtTable>(node)?;
            let id = u64::from(row.stream_id());
            if id == 0 {
                return None;
            }
            let texture_id = ExternalTextureId::new(id);
            let (w, h) = query.acquire_oriented_size(texture_id, None)?;
            Some(ExternalTextureBinding {
                texture_id,
                rects: TextureRects {
                    src: [0.0, 0.0, w as f32, h as f32],
                    dst: [rect.x, rect.y, rect.width, rect.height],
                },
                filter: TextureFilter::Auto,
                mirror: ExternalMirrorMode::Auto,
                quarter_turns: None,
            })
        }
    }

    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (ctrl_len, ctrl_allocs) = count_allocs(|| black_box(vec![3u8; 32]).len());
    assert_eq!(ctrl_len, 32);
    assert!(ctrl_allocs > 0, "positive control must record heap allocation");

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ext_node = tx.create();
    tx.set_children(NodeId::ROOT, &[ext_node]);
    tx.edit::<ZeroAllocExtTable>(ext_node).stream_id(17);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);

    let hub = std::sync::Arc::new(ExternalFrameHub::new());
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane {
        offset: 0,
        stride_bytes: 32,
        pixel_stride: 4,
        _pad: 0,
    };
    let lease = ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: 8,
            height: 8,
            pixel_format: FramePixelFormat::Bgra8,
            color_space: FrameColorSpace::Srgb,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Full,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: 1,
            frame_seq: 1,
            planes,
        },
        vec![200u8; 256].into_boxed_slice(),
    )
    .expect("valid CPU BGRA8 lease");
    hub.publish(ExternalTextureId::new(17), lease);

    let mut registry = SkiaTableRegistry::new();
    registry.register(ZeroAllocExtSystem);
    let _src = registry.register_external_frame_source(hub as std::sync::Arc<dyn ExternalFrameSource>);

    let dl = DisplayList {
        ops: vec![PaintOp::Plugin {
            node_id: ext_node,
            rect: LayoutRect {
                x: 0.0,
                y: 0.0,
                width: 64.0,
                height: 64.0,
            },
            radius: 8.0,
            inherited_text_color: Rgba::WHITE,
            plugin_epoch: 1,
            is_rtl: false,
            is_dark_color_scheme: false,
        }],
    };

    let mut surface = CpuSkiaSurface::new(64, 64).expect("cpu skia surface");
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry)))
        .expect("cold external texture frame");
    surface.reset_cache_stats();

    let (_, warm_allocs) = count_allocs(|| {
        for _ in 0..20 {
            surface
                .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry)))
                .expect("warm external texture frame");
        }
    });
    assert_eq!(surface.cache_stats().plugin_recordings, 0);
    assert_eq!(
        warm_allocs, 0,
        "warm repeat-render through draw_plugin_op for an external texture must perform 0 Rust heap allocations"
    );
}

#[test]
fn cosmic_text_engine_l1_measure_cache_zero_alloc_timing_and_trim_invalidation() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
    use nativeview_backend_skia::text::CosmicTextEngine;
    use nativeview_layout::{TextMeasurer, TextStyle};
    use nativeview_resources::MemoryPressureLevel;

    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let v: Vec<u8> = black_box(vec![7u8; 64]);
        black_box(v);
    });
    assert!(probe >= 1, "CountingAlloc positive control must detect heap allocation");

    let engine = CosmicTextEngine::new();
    let style = TextStyle {
        font_family: "",
        font_size: 16.0,
        font_weight: 500,
        ..TextStyle::default()
    };
    let sample = "Lock-free thread-local L1 text measurement benchmark";

    // Cold measure populates L2 + thread-local L1.
    let expected = engine.measure(sample, &style, Some(320.0));
    assert!(expected.0 > 0.0 && expected.1 > 0.0);
    if engine.has_system_fonts() {
        assert_eq!(engine.measure_cache_len(), 1);
    }

    // 10,000 repeated measurements must hit thread-local L1 with 0 heap allocations.
    let start = std::time::Instant::now();
    let (acc, allocs) = count_allocs(|| {
        let mut sum = 0.0f32;
        for _ in 0..10_000 {
            let (w, h) = engine.measure(black_box(sample), black_box(&style), black_box(Some(320.0)));
            debug_assert_eq!((w, h), expected);
            sum += w + h;
        }
        sum
    });
    let elapsed = start.elapsed();
    let ns_per_call = elapsed.as_nanos() as f64 / 10_000.0;
    assert!(acc > 0.0);
    assert_eq!(allocs, 0, "10,000 L1 measure hits must perform 0 heap allocations, got {allocs}");
    eprintln!(
        "[bench] CosmicTextEngine::measure L1 hit: 10,000 calls in {:?} ({ns_per_call:.1} ns/call, 0 allocs)",
        elapsed
    );

    if !engine.has_system_fonts() {
        return;
    }

    // Memory-pressure trim MUST immediately invalidate L1 via `trim_epoch`.
    let t0 = engine.trim_epoch();
    let outcome = engine.trim_memory(MemoryPressureLevel::Critical);
    assert!(outcome.entries_evicted >= 1);
    assert_eq!(engine.measure_cache_len(), 0);
    assert!(engine.trim_epoch() > t0, "trim_memory must bump trim_epoch");

    // Re-measuring must miss L1 (not return stale entry) and repopulate L2.
    let after_trim = engine.measure(sample, &style, Some(320.0));
    assert_eq!(after_trim, expected);
    assert_eq!(
        engine.measure_cache_len(),
        1,
        "L1 must miss after trim_memory so L2 is repopulated"
    );

    // `clear_caches` must also invalidate L1 immediately.
    let t1 = engine.trim_epoch();
    engine.clear_caches();
    assert_eq!(engine.measure_cache_len(), 0);
    assert!(engine.trim_epoch() > t1, "clear_caches must bump trim_epoch");

    // Uncached measurement must never populate L1 or L2.
    let uncached = engine.measure_metrics_uncached(sample, &style, Some(320.0));
    assert_eq!((uncached.width, uncached.height), expected);
    assert_eq!(engine.measure_cache_len(), 0);

    // Next cached measurement must still miss L1 and repopulate L2.
    let after_clear = engine.measure(sample, &style, Some(320.0));
    assert_eq!(after_clear, expected);
    assert_eq!(engine.measure_cache_len(), 1);

    // Separate engine instance has a distinct `engine_id` and must not collide in L1.
    let other = CosmicTextEngine::new();
    let other_m = other.measure(sample, &style, Some(320.0));
    assert_eq!(other_m, expected);
    assert_eq!(
        other.measure_cache_len(),
        1,
        "distinct CosmicTextEngine must not hit another engine's L1 slot"
    );
}

#[test]
fn warm_skia_filter_and_backdrop_filter_frames_allocate_zero_rust_heap() {
    let _serial = SERIAL_TEST.lock().unwrap_or_else(|e| e.into_inner());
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
            spread: 1.0,
            color: Rgba::new(0, 0, 0, 128),
        },
    ])
    .lower();
    let backdrop = FilterList::from_slice(&[Filter::Blur(6.0), Filter::Saturate(1.4)]).lower();

    let dl = DisplayList {
        ops: vec![
            PaintOp::FillRoundedRect {
                rect: LayoutRect { x: 0.0, y: 0.0, width: 120.0, height: 120.0 },
                radius: 0.0,
                color: ColorRgba::WHITE,
            },
            PaintOp::PaintBackdropFilter {
                rect: LayoutRect { x: 20.0, y: 20.0, width: 80.0, height: 80.0 },
                radius: 8.0,
                curve: CornerCurve::Circular,
                shape: None,
                stages: backdrop,
            },
            PaintOp::PushFilter(content),
            PaintOp::FillRoundedRect {
                rect: LayoutRect { x: 20.0, y: 20.0, width: 80.0, height: 80.0 },
                radius: 8.0,
                color: ColorRgba::rgba(56, 189, 248, 180),
            },
            PaintOp::PopFilter,
        ],
    };

    let mut surface = CpuSkiaSurface::new(120, 120).expect("cpu surface");

    // Warm frame populates `SkiaRendererCaches::image_filters` and `filter_scratch`.
    surface
        .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, None)
        .expect("cold frame");
    let after_warm = surface.cache_stats();
    assert_eq!(after_warm.image_filter_misses, 2);
    assert_eq!(after_warm.image_filter_entries, 2);
    surface.reset_cache_stats();

    // Steady-state filtered frames MUST hit the stage-hash cache and allocate 0 Rust heap bytes.
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            surface
                .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, None)
                .expect("warm frame");
        }
    });
    let after_steady = surface.cache_stats();
    assert_eq!(
        after_steady.image_filter_misses, 0,
        "steady frames must never rebuild cached ImageFilters"
    );
    assert_eq!(
        after_steady.image_filter_hits, 64,
        "32 steady frames x (content + backdrop) must hit the stage-hash cache 64 times"
    );
    assert_eq!(
        allocs, 0,
        "steady-state filtered Skia frames must allocate 0 Rust heap bytes, got {allocs}"
    );
}
