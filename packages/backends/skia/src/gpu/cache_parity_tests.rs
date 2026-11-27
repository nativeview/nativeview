//! Whole-frame pixel-diff parity, variable-font `wght` ink coverage, GPU texture cache
//! warm-frame verification, cache-invalidation correctness, and 10k-frame memory-cap churn tests.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nve_abi::ColorRgba;
use nve_components::paint::{BackgroundFill, GradientStop, LinearGradient, RadialGradient};
use nve_components::tables::ImageFit;
use nve_components::transform::Transform2D;
use nve_engine::LayoutRect;
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable, Rgba, TableEventBus, TableSlot};

use super::super::*;
use crate::image_cache::ImageCache;
use crate::table_system::{SkiaSystemPaintCtx, SkiaTableRegistry, SkiaTableSystem};
use crate::text::{CosmicTextEngine, TextAlign};
use crate::{DisplayList, PaintOp};

#[derive(NveTable)]
#[nve_table(name = "nve.test.cache_plugin_4b", storage = "sparse")]
#[allow(dead_code)]
struct ParityPlugin {
    #[effect(paint)]
    pub color_rgba: u32,
}

struct CountingPluginSystem {
    calls: Arc<AtomicU32>,
}

impl SkiaTableSystem for CountingPluginSystem {
    fn slot(&self) -> TableSlot {
        ParityPlugin::slot()
    }

    fn paint_node(&self, ctx: &mut SkiaSystemPaintCtx<'_>, store: &NodeStore, node: NodeId) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        let Some(row) = store.try_row::<ParityPlugin>(node) else {
            return;
        };
        let c = ColorRgba::from_u32(row.color_rgba());
        let x0 = (ctx.rect.x.round() as i32) + 4;
        let y0 = (ctx.rect.y.round() as i32) + 4;
        let x1 = ((ctx.rect.x + ctx.rect.width).round() as i32) - 4;
        let y1 = ((ctx.rect.y + ctx.rect.height).round() as i32) - 4;
        for y in y0..y1 {
            for x in x0..x1 {
                ctx.buffer.blend_pixel(x, y, c, ctx.opacity);
            }
        }
    }
}

struct ParityReport {
    mae: f64,
    max_diff: u8,
    exact_match: bool,
}

fn compare_buffers(a: &PixelBuffer, b: &PixelBuffer) -> ParityReport {
    assert_eq!(a.width(), b.width());
    assert_eq!(a.height(), b.height());
    let mut sum_diff = 0u64;
    let mut max_diff = 0u8;
    let mut exact = true;
    for (&pa, &pb) in a.pixels().iter().zip(b.pixels().iter()) {
        if pa != pb {
            exact = false;
        }
        let dr = ((pa >> 16) & 0xFF).abs_diff((pb >> 16) & 0xFF) as u8;
        let dg = ((pa >> 8) & 0xFF).abs_diff((pb >> 8) & 0xFF) as u8;
        let db = (pa & 0xFF).abs_diff(pb & 0xFF) as u8;
        sum_diff += u64::from(dr) + u64::from(dg) + u64::from(db);
        max_diff = max_diff.max(dr).max(dg).max(db);
    }
    let channels = (a.pixels().len() * 3).max(1) as f64;
    ParityReport {
        mae: sum_diff as f64 / channels,
        max_diff,
        exact_match: exact,
    }
}

fn register_checker_image(key: &str, c0: [u8; 4], c1: [u8; 4]) {
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let c = if ((x / 4) + (y / 4)) % 2 == 0 { c0 } else { c1 };
            let off = (y * 16 + x) * 4;
            rgba[off..off + 4].copy_from_slice(&c);
        }
    }
    ImageCache::shared()
        .insert_raw_rgba(key, 16, 16, rgba)
        .expect("insert checker image");
}

fn build_rich_corpus(
    img_key: &str,
    plugin_node: NodeId,
    plugin_epoch: u32,
) -> DisplayList {
    let tf = Transform2D {
        rotate_deg: 12.0,
        ..Transform2D::IDENTITY
    };
    DisplayList {
        ops: vec![
            // 1. Box shadow + rounded fill card
            PaintOp::DrawShadow {
                rect: LayoutRect { x: 16.0, y: 16.0, width: 96.0, height: 64.0 },
                radius: 12.0,
                offset_x: 4.0,
                offset_y: 6.0,
                blur_radius: 10.0,
                spread_radius: 1.0,
                color: ColorRgba::rgba(15, 23, 42, 180),
            },
            PaintOp::FillRoundedRect {
                rect: LayoutRect { x: 16.0, y: 16.0, width: 96.0, height: 64.0 },
                radius: 12.0,
                color: ColorRgba::rgb(37, 99, 235),
            },
            // 2. Linear & radial gradients
            PaintOp::FillRoundedRectGradient {
                rect: LayoutRect { x: 124.0, y: 16.0, width: 96.0, height: 64.0 },
                radius: 10.0,
                gradient: BackgroundFill::Linear(LinearGradient::new(
                    45.0,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(239, 68, 68)),
                        GradientStop::new(0.5, ColorRgba::rgb(245, 158, 11)),
                        GradientStop::new(1.0, ColorRgba::rgb(16, 185, 129)),
                    ],
                )),
            },
            PaintOp::FillRoundedRectGradient {
                rect: LayoutRect { x: 232.0, y: 16.0, width: 96.0, height: 64.0 },
                radius: 10.0,
                gradient: BackgroundFill::Radial(RadialGradient::new(
                    0.5,
                    0.5,
                    0.5,
                    vec![
                        GradientStop::new(0.0, ColorRgba::rgb(244, 114, 182)),
                        GradientStop::new(1.0, ColorRgba::rgb(99, 102, 241)),
                    ],
                )),
            },
            // 3. Nested opacity + rotated transform inside rounded clip
            PaintOp::PushClip {
                rect: LayoutRect { x: 16.0, y: 96.0, width: 110.0, height: 70.0 },
                radius: 14.0,
            },
            PaintOp::SaveOpacity(0.6),
            PaintOp::PushTransform {
                matrix: tf.to_surface_matrix_2d(32.0, 106.0, 76.0, 48.0),
            },
            PaintOp::FillRoundedRect {
                rect: LayoutRect { x: 32.0, y: 106.0, width: 76.0, height: 48.0 },
                radius: 8.0,
                color: ColorRgba::rgb(236, 72, 153),
            },
            PaintOp::PopTransform,
            PaintOp::Restore,
            PaintOp::PopClip,
            // 4. Three ImageFit modes (Cover, Contain, Fill)
            PaintOp::DrawImage {
                rect: LayoutRect { x: 138.0, y: 96.0, width: 48.0, height: 32.0 },
                radius: 6.0,
                src: img_key.to_owned(),
                fit: ImageFit::Cover,
            },
            PaintOp::DrawImage {
                rect: LayoutRect { x: 194.0, y: 96.0, width: 48.0, height: 32.0 },
                radius: 6.0,
                src: img_key.to_owned(),
                fit: ImageFit::Contain,
            },
            PaintOp::DrawImage {
                rect: LayoutRect { x: 250.0, y: 96.0, width: 48.0, height: 32.0 },
                radius: 6.0,
                src: img_key.to_owned(),
                fit: ImageFit::Fill,
            },
            // 5. Shaped text: regular (400), bold (700), wrapped centered
            PaintOp::DrawText {
                rect: LayoutRect { x: 16.0, y: 178.0, width: 150.0, height: 28.0 },
                text: "Regular 400 Text".to_owned(),
                font_size: 16.0,
                font_weight: 400,
                text_align: TextAlign::Left,
                color: ColorRgba::rgb(248, 250, 252),
            },
            PaintOp::DrawText {
                rect: LayoutRect { x: 16.0, y: 208.0, width: 150.0, height: 28.0 },
                text: "Regular 400 Text".to_owned(),
                font_size: 16.0,
                font_weight: 700,
                text_align: TextAlign::Left,
                color: ColorRgba::rgb(248, 250, 252),
            },
            PaintOp::DrawText {
                rect: LayoutRect { x: 176.0, y: 178.0, width: 150.0, height: 56.0 },
                text: "Wrapped centered HarfBuzz parity line".to_owned(),
                font_size: 14.0,
                font_weight: 500,
                text_align: TextAlign::Center,
                color: ColorRgba::rgb(56, 189, 248),
            },
            // 6. Plugin node
            PaintOp::Plugin {
                node_id: plugin_node,
                rect: LayoutRect { x: 306.0, y: 96.0, width: 32.0, height: 32.0 },
                inherited_text_color: Rgba::WHITE,
                plugin_epoch,
            },
        ],
    }
}

fn count_lit_ink(buf: &PixelBuffer, x0: u32, y0: u32, x1: u32, y1: u32) -> u64 {
    let mut total = 0u64;
    for y in y0..y1.min(buf.height()) {
        for x in x0..x1.min(buf.width()) {
            if let Some((r, g, b)) = buf.get_rgb(x, y) {
                total += u64::from(r) + u64::from(g) + u64::from(b);
            }
        }
    }
    total
}

#[test]
fn software_and_cpu_skia_rich_corpus_whole_frame_parity_and_bold_weight_ink() {
    let img_key = "nve-test://4b-parity-checker-1";
    register_checker_image(img_key, [255, 64, 64, 255], [32, 180, 255, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(34, 197, 94).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let calls = Arc::new(AtomicU32::new(0));
    let mut registry = SkiaTableRegistry::new();
    registry.register(CountingPluginSystem {
        calls: Arc::clone(&calls),
    });
    let mut events = TableEventBus::new();

    let dl = build_rich_corpus(img_key, plugin_node, 1);

    let mut soft = PixelBuffer::new(360, 250);
    crate::raster::rasterize_display_list_with_plugins(
        &dl,
        &mut soft,
        1.0,
        ColorRgba::BLACK,
        CosmicTextEngine::shared().as_ref(),
        &store,
        &registry,
        &mut events,
    );

    let mut cpu = CpuSkiaSurface::new(360, 250).expect("cpu skia surface");
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .expect("cpu skia render");
    let mut cpu_buf = PixelBuffer::new(360, 250);
    cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("readback");

    let report = compare_buffers(&soft, &cpu_buf);
    assert!(
        report.mae < 6.0,
        "software vs cpu-skia whole-frame MAE too high: {:.3} (max_diff={})",
        report.mae,
        report.max_diff
    );

    if CosmicTextEngine::shared().has_system_fonts() {
        let soft_reg = count_lit_ink(&soft, 16, 178, 166, 206);
        let soft_bold = count_lit_ink(&soft, 16, 208, 166, 236);
        let skia_reg = count_lit_ink(&cpu_buf, 16, 178, 166, 206);
        let skia_bold = count_lit_ink(&cpu_buf, 16, 208, 166, 236);
        assert!(skia_reg > 5_000, "expected visible regular text ink, got {skia_reg}");
        assert!(
            skia_bold > skia_reg,
            "variable/bold font weight 700 must have strictly more ink coverage than 400 on Skia (bold={skia_bold}, regular={skia_reg}; soft bold={soft_bold}, soft regular={soft_reg})"
        );
    }

    // Warm second frame hits every CPU Skia cache without re-rasterizing the plugin or rebuilding blobs.
    let calls_before_warm = calls.load(Ordering::Relaxed);
    cpu.reset_cache_stats();
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .expect("warm cpu render");
    let stats = cpu.cache_stats();
    assert_eq!(stats.text_blob_misses, 0);
    assert!(stats.text_blob_hits >= 3);
    assert_eq!(stats.image_misses, 0);
    assert!(stats.image_hits >= 3);
    assert_eq!(stats.plugin_misses, 0);
    assert_eq!(stats.plugin_rasterizations, 0);
    assert_eq!(stats.plugin_hits, 1);
    assert_eq!(calls.load(Ordering::Relaxed), calls_before_warm);
}

#[test]
fn cache_correctness_invalidates_on_image_swap_plugin_epoch_and_font_weight() {
    let img_key = "nve-test://4b-swap-image";
    register_checker_image(img_key, [240, 20, 20, 255], [240, 20, 20, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(255, 0, 0).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let calls = Arc::new(AtomicU32::new(0));
    let mut registry = SkiaTableRegistry::new();
    registry.register(CountingPluginSystem {
        calls: Arc::clone(&calls),
    });
    let mut events = TableEventBus::new();

    let mut warm_surface = CpuSkiaSurface::new(360, 250).unwrap();
    let dl1 = build_rich_corpus(img_key, plugin_node, 1);
    warm_surface
        .render_cached_with_plugins(&dl1, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();

    // Mutate image under SAME key + same dimensions (new Arc<DecodedImage>), mutate plugin table
    // color + bump epoch, and swap regular text weight 400 -> 700.
    register_checker_image(img_key, [20, 220, 255, 255], [20, 220, 255, 255]);
    {
        let mut tx = store.tx();
        tx.edit::<ParityPlugin>(plugin_node)
            .color_rgba(ColorRgba::rgb(59, 130, 246).to_u32());
        tx.commit_into(&mut changes);
    }
    let mut dl2 = build_rich_corpus(img_key, plugin_node, 2);
    for op in &mut dl2.ops {
        if let PaintOp::DrawText { font_weight, .. } = op
            && *font_weight == 400
        {
            *font_weight = 700;
        }
    }

    warm_surface.reset_cache_stats();
    warm_surface
        .render_cached_with_plugins(&dl2, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();
    let warm_stats = warm_surface.cache_stats();
    assert!(warm_stats.image_misses >= 1, "swapped image Arc must invalidate SkiaImageCache");
    assert_eq!(warm_stats.plugin_rasterizations, 1, "bumped plugin_epoch must re-rasterize plugin");

    let mut warm_buf = PixelBuffer::new(360, 250);
    warm_surface.copy_to_pixel_buffer(&mut warm_buf).unwrap();

    // Fresh cold surface rendering dl2 must match warm surface bit-for-bit.
    let mut cold_surface = CpuSkiaSurface::new(360, 250).unwrap();
    cold_surface
        .render_cached_with_plugins(&dl2, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut cold_buf = PixelBuffer::new(360, 250);
    cold_surface.copy_to_pixel_buffer(&mut cold_buf).unwrap();

    let diff = compare_buffers(&warm_buf, &cold_buf);
    assert!(
        diff.exact_match,
        "warm renderer after invalidations diverged from cold renderer (mae={:.4}, max={})",
        diff.mae,
        diff.max_diff
    );
}

#[test]
fn ten_thousand_frame_cache_churn_respects_strict_entry_and_byte_caps() {
    let mut surface = CpuSkiaSurface::new(160, 48).unwrap();
    for i in 0..10_000u32 {
        let dl = DisplayList {
            ops: vec![PaintOp::DrawText {
                rect: LayoutRect { x: 4.0, y: 4.0, width: 152.0, height: 32.0 },
                text: format!("Churn line #{i}"),
                font_size: 13.0,
                font_weight: 400,
                text_align: TextAlign::Left,
                color: ColorRgba::WHITE,
            }],
        };
        surface
            .render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, None)
            .unwrap();
        if i % 1000 == 999 {
            let stats = surface.cache_stats();
            assert!(stats.text_blob_entries <= 2048);
            assert!(stats.typeface_entries <= 128);
            assert!(stats.live_bytes <= 160 * 1024 * 1024);
        }
    }
    let stats = surface.cache_stats();
    assert!(stats.evictions >= 7_900, "expected LRU evictions during 10k churn, got {}", stats.evictions);
    assert_eq!(stats.text_blob_entries, 2048);
}

#[cfg(all(feature = "skia-metal", target_os = "macos"))]
#[test]
fn metal_vs_cpu_skia_whole_frame_parity_gpu_texture_cache_and_context_abandon() {
    let img_key = "nve-test://4b-metal-parity-img";
    register_checker_image(img_key, [255, 100, 50, 255], [40, 200, 140, 255]);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(250, 204, 21).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let calls = Arc::new(AtomicU32::new(0));
    let mut registry = SkiaTableRegistry::new();
    registry.register(CountingPluginSystem {
        calls: Arc::clone(&calls),
    });
    let mut events = TableEventBus::new();

    let dl = build_rich_corpus(img_key, plugin_node, 1);

    // CPU reference
    let mut cpu = CpuSkiaSurface::new(360, 250).unwrap();
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut cpu_buf = PixelBuffer::new(360, 250);
    cpu.copy_to_pixel_buffer(&mut cpu_buf).unwrap();

    // Metal GPU swapchain
    let mut metal_sw = GpuSwapchain::new_offscreen(GpuSurfaceConfig {
        width: 360,
        height: 250,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("macOS Metal swapchain");

    // Cold frame 1: uploads image and plugin textures to GPU VRAM once.
    metal_sw
        .execute_frame_with_plugins(
            &dl,
            1.0,
            ColorRgba::BLACK,
            None,
            Some((&store, &registry, &mut events)),
        )
        .expect("metal cold frame");
    let cold_stats = metal_sw.cache_stats().expect("skia stats");
    assert_eq!(cold_stats.image_uploads, 1, "three DrawImage ops sharing src must upload texture ONCE");
    assert_eq!(cold_stats.image_hits, 2);
    assert_eq!(cold_stats.plugin_uploads, 1);
    assert_eq!(cold_stats.plugin_rasterizations, 1);

    let mut metal_buf1 = PixelBuffer::new(360, 250);
    metal_sw.copy_to_pixel_buffer(&mut metal_buf1).unwrap();
    let parity = compare_buffers(&cpu_buf, &metal_buf1);
    assert!(
        parity.mae < 3.0,
        "Metal vs CPU Skia whole-frame MAE too high: {:.3} (max={})",
        parity.mae,
        parity.max_diff
    );

    // Warm frame 2: ZERO GPU uploads, ZERO plugin re-rasterizations, ZERO text blob rebuilds!
    let calls_before_warm = calls.load(Ordering::Relaxed);
    metal_sw.reset_cache_stats();
    metal_sw
        .execute_frame_with_plugins(
            &dl,
            1.0,
            ColorRgba::BLACK,
            None,
            Some((&store, &registry, &mut events)),
        )
        .expect("metal warm frame");
    let warm_stats = metal_sw.cache_stats().expect("skia stats");
    assert_eq!(warm_stats.image_uploads, 0);
    assert_eq!(warm_stats.image_misses, 0);
    assert_eq!(warm_stats.image_hits, 3);
    assert_eq!(warm_stats.plugin_uploads, 0);
    assert_eq!(warm_stats.plugin_rasterizations, 0);
    assert_eq!(warm_stats.plugin_hits, 1);
    assert_eq!(warm_stats.text_blob_misses, 0);
    assert_eq!(warm_stats.text_blob_hits, 3);
    assert_eq!(calls.load(Ordering::Relaxed), calls_before_warm);

    let mut metal_buf2 = PixelBuffer::new(360, 250);
    metal_sw.copy_to_pixel_buffer(&mut metal_buf2).unwrap();
    assert!(compare_buffers(&metal_buf1, &metal_buf2).exact_match);

    // Explicit GPU eviction + fresh swapchain verifies clean teardown & re-upload parity.
    metal_sw.evict_gpu_caches();
    drop(metal_sw);

    let mut metal_sw2 = GpuSwapchain::new_offscreen(GpuSurfaceConfig {
        width: 360,
        height: 250,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("second Metal swapchain");
    metal_sw2
        .execute_frame_with_plugins(
            &dl,
            1.0,
            ColorRgba::BLACK,
            None,
            Some((&store, &registry, &mut events)),
        )
        .expect("second metal frame");
    let mut metal_buf3 = PixelBuffer::new(360, 250);
    metal_sw2.copy_to_pixel_buffer(&mut metal_buf3).unwrap();
    assert!(compare_buffers(&metal_buf1, &metal_buf3).exact_match);
}

#[cfg(feature = "skia-vulkan")]
#[test]
fn vulkan_vs_cpu_skia_whole_frame_parity_and_gpu_cache() {
    let mut vk_sw = match GpuSwapchain::new_offscreen(GpuSurfaceConfig {
        width: 360,
        height: 250,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Vulkan,
        allow_cpu_fallback: false,
        ..Default::default()
    }) {
        Ok(sw) => sw,
        Err(err) => {
            if std::env::var("NVE_REQUIRE_VULKAN_PARITY").as_deref() == Ok("1") {
                panic!("NVE_REQUIRE_VULKAN_PARITY=1 set but Vulkan init failed: {err}");
            }
            return;
        }
    };

    let img_key = "nve-test://4b-vulkan-parity-img";
    register_checker_image(img_key, [255, 100, 50, 255], [40, 200, 140, 255]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(250, 204, 21).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let calls = Arc::new(AtomicU32::new(0));
    let mut registry = SkiaTableRegistry::new();
    registry.register(CountingPluginSystem { calls });
    let mut events = TableEventBus::new();
    let dl = build_rich_corpus(img_key, plugin_node, 1);

    let mut cpu = CpuSkiaSurface::new(360, 250).unwrap();
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut cpu_buf = PixelBuffer::new(360, 250);
    cpu.copy_to_pixel_buffer(&mut cpu_buf).unwrap();

    vk_sw
        .execute_frame_with_plugins(&dl, 1.0, ColorRgba::BLACK, None, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut vk_buf = PixelBuffer::new(360, 250);
    vk_sw.copy_to_pixel_buffer(&mut vk_buf).unwrap();
    let parity = compare_buffers(&cpu_buf, &vk_buf);
    assert!(parity.mae < 3.0, "Vulkan vs CPU Skia MAE too high: {:.3}", parity.mae);

    vk_sw.reset_cache_stats();
    vk_sw
        .execute_frame_with_plugins(&dl, 1.0, ColorRgba::BLACK, None, Some((&store, &registry, &mut events)))
        .unwrap();
    let warm = vk_sw.cache_stats().unwrap();
    assert_eq!(warm.image_uploads, 0);
    assert_eq!(warm.plugin_uploads, 0);
    assert_eq!(warm.text_blob_misses, 0);
}

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
#[test]
fn d3d12_vs_cpu_skia_whole_frame_parity_and_gpu_cache() {
    let mut d3d_sw = GpuSwapchain::new_offscreen(GpuSurfaceConfig {
        width: 360,
        height: 250,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Direct3D12,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("Windows Direct3D 12 swapchain");

    let img_key = "nve-test://4b-d3d12-parity-img";
    register_checker_image(img_key, [255, 100, 50, 255], [40, 200, 140, 255]);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let plugin_node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(250, 204, 21).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    let calls = Arc::new(AtomicU32::new(0));
    let mut registry = SkiaTableRegistry::new();
    registry.register(CountingPluginSystem { calls });
    let mut events = TableEventBus::new();
    let dl = build_rich_corpus(img_key, plugin_node, 1);

    let mut cpu = CpuSkiaSurface::new(360, 250).unwrap();
    cpu.render_cached_with_plugins(&dl, 1.0, ColorRgba::BLACK, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut cpu_buf = PixelBuffer::new(360, 250);
    cpu.copy_to_pixel_buffer(&mut cpu_buf).unwrap();

    d3d_sw
        .execute_frame_with_plugins(&dl, 1.0, ColorRgba::BLACK, None, Some((&store, &registry, &mut events)))
        .unwrap();
    let mut d3d_buf = PixelBuffer::new(360, 250);
    d3d_sw.copy_to_pixel_buffer(&mut d3d_buf).unwrap();
    let parity = compare_buffers(&cpu_buf, &d3d_buf);
    assert!(parity.mae < 3.0, "D3D12 vs CPU Skia MAE too high: {:.3}", parity.mae);

    d3d_sw.reset_cache_stats();
    d3d_sw
        .execute_frame_with_plugins(&dl, 1.0, ColorRgba::BLACK, None, Some((&store, &registry, &mut events)))
        .unwrap();
    let warm = d3d_sw.cache_stats().unwrap();
    assert_eq!(warm.image_uploads, 0);
    assert_eq!(warm.plugin_uploads, 0);
    assert_eq!(warm.text_blob_misses, 0);
}
