//! Plugin picture cache [INV:plugins-native-skia]: record once per input change, replay across
//! backing scales, re-record on node resize, trim on memory pressure.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use nativeview_store::{NvTable, Rgba, TableSlot};
use nativeview_tables::tables::Visual;
use skia_safe::Color;

use super::super::{CpuSkiaSurface, GpuSurfaceBackend, MemoryPressureLevel, RendererCacheStats};
use super::cache_parity_tests::{CountingPluginSystem, ParityPlugin};
use crate::{PixelBuffer, PluginCanvas, SkiaBackend, SkiaTableSystem};

pub(super) struct Fixture {
    pub(super) store: NodeStore,
    pub(super) node: NodeId,
    pub(super) backend: SkiaBackend,
    surface: CpuSkiaSurface,
    pub(super) calls: Arc<AtomicU32>,
}

impl Fixture {
    pub(super) fn new() -> Self {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Layout>(n)
                .width(Length::points(40.0))
                .height(Length::points(40.0));
            tx.edit::<ParityPlugin>(n)
                .color_rgba(ColorRgba::rgb(220, 40, 40).to_u32());
            tx.commit_into(&mut changes);
            n
        };
        let calls = Arc::new(AtomicU32::new(0));
        let mut backend = SkiaBackend::new();
        backend.register_table_system(CountingPluginSystem {
            calls: Arc::clone(&calls),
        });
        let mut fx = Self {
            store,
            node,
            backend,
            surface: CpuSkiaSurface::new(160, 160).expect("cpu surface"),
            calls,
        };
        fx.set_scale(1.0);
        fx.backend.commit(&fx.store, &changes).expect("commit");
        fx
    }

    fn set_scale(&mut self, scale: f32) {
        let viewport = Viewport {
            width: 80.0,
            height: 80.0,
            scale_factor: scale,
        };
        self.backend.set_viewport(SurfaceId::ROOT, viewport);
        self.backend
            .commit(&self.store, &ChangeSet::default())
            .expect("viewport commit");
    }

    pub(super) fn render(&mut self, scale: f32) -> RendererCacheStats {
        self.surface.reset_cache_stats();
        let (scene, registry) = self.backend.scene_paint_parts();
        self.surface
            .render_scene_cached_with_plugins(
                scene,
                scale,
                ColorRgba::BLACK,
                Some((&self.store, registry)),
            )
            .expect("render");
        self.surface.cache_stats()
    }

    pub(super) fn pixel(&mut self, x: u32, y: u32) -> Option<(u8, u8, u8)> {
        let mut buf = PixelBuffer::new(160, 160);
        self.surface
            .copy_to_pixel_buffer(&mut buf)
            .expect("readback");
        buf.get_rgb(x, y)
    }
}

#[test]
fn backing_scale_and_zoom_replay_the_picture_without_re_recording() {
    let mut fx = Fixture::new();
    assert_eq!(fx.render(1.0).plugin_recordings, 1);
    for scale in [2.0f32, 1.25, 1.5, 2.0, 1.0] {
        fx.set_scale(scale);
        let st = fx.render(scale);
        assert_eq!((st.plugin_recordings, st.plugin_hits), (0, 1), "@{scale}x");
        // Vector replay: the 4px inset edge stays crisp on device pixels (no upscaled bitmap).
        let inside = (20.0 * scale) as u32;
        assert_eq!(fx.pixel(inside, inside), Some((220, 40, 40)), "@{scale}x");
        if scale.fract() == 0.0 {
            let edge = (4.0 * scale) as u32;
            assert_eq!(
                fx.pixel(edge, inside),
                Some((220, 40, 40)),
                "@{scale}x first ink column"
            );
            assert_eq!(
                fx.pixel(edge - 1, inside),
                Some((0, 0, 0)),
                "@{scale}x last inset column"
            );
        }
    }
    assert_eq!(
        fx.calls.load(Ordering::Relaxed),
        1,
        "the plugin painted exactly once"
    );
}

#[test]
fn node_resize_and_epoch_bump_re_record_once() {
    let mut fx = Fixture::new();
    fx.render(1.0);
    let mut changes = ChangeSet::default();
    {
        let mut tx = fx.store.tx();
        tx.edit::<Layout>(fx.node).width(Length::points(60.0));
        tx.commit_into(&mut changes);
    }
    fx.backend
        .commit(&fx.store, &changes)
        .expect("resize commit");
    assert_eq!(
        fx.render(1.0).plugin_recordings,
        1,
        "a new node size records again"
    );
    assert_eq!(fx.render(1.0).plugin_recordings, 0);
    assert_eq!(
        fx.pixel(50, 20),
        Some((220, 40, 40)),
        "picture covers the wider node"
    );

    {
        let mut tx = fx.store.tx();
        tx.edit::<ParityPlugin>(fx.node)
            .color_rgba(ColorRgba::rgb(40, 200, 90).to_u32());
        tx.commit_into(&mut changes);
    }
    fx.backend
        .commit(&fx.store, &changes)
        .expect("epoch commit");
    assert_eq!(
        fx.render(1.0).plugin_recordings,
        1,
        "a plugin row change records again"
    );
    assert_eq!(fx.pixel(20, 20), Some((40, 200, 90)));
    assert_eq!(fx.calls.load(Ordering::Relaxed), 3);
}

#[test]
fn memory_pressure_trims_pictures_and_the_next_frame_re_records() {
    let mut fx = Fixture::new();
    let cold = fx.render(1.0);
    assert_eq!(cold.plugin_entries, 1);
    assert!(cold.plugin_bytes > 0);

    // Pictures are plain CPU command lists: backgrounding releases them like GPU textures.
    fx.surface.trim_memory(MemoryPressureLevel::Background);
    let trimmed = fx.surface.cache_stats();
    assert_eq!((trimmed.plugin_entries, trimmed.plugin_bytes), (0, 0));

    let st = fx.render(1.0);
    assert_eq!((st.plugin_recordings, st.plugin_entries), (1, 1));
    assert_eq!(fx.pixel(20, 20), Some((220, 40, 40)));
}

#[test]
fn more_plugin_nodes_than_one_screen_stay_warm() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let nodes: Vec<NodeId> = (0..300)
            .map(|_| {
                let n = tx.create();
                tx.edit::<Layout>(n)
                    .width(Length::points(4.0))
                    .height(Length::points(1.0));
                tx.edit::<ParityPlugin>(n)
                    .color_rgba(ColorRgba::rgb(9, 9, 9).to_u32());
                n
            })
            .collect();
        tx.set_children(NodeId::ROOT, &nodes);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    let calls = Arc::new(AtomicU32::new(0));
    backend.register_table_system(CountingPluginSystem {
        calls: Arc::clone(&calls),
    });
    let viewport = Viewport {
        width: 8.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    backend.set_viewport(SurfaceId::ROOT, viewport);
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(8, 300).expect("cpu surface");
    for frame in 0..2 {
        surface.reset_cache_stats();
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(
                scene,
                1.0,
                ColorRgba::BLACK,
                Some((&store, registry)),
            )
            .expect("render");
        let st = surface.cache_stats();
        let expected = if frame == 0 { (300, 0) } else { (0, 300) };
        assert_eq!(
            (st.plugin_recordings, st.plugin_hits),
            expected,
            "frame {frame}"
        );
    }
    assert_eq!(calls.load(Ordering::Relaxed), 300);
}

#[test]
fn inherited_text_color_change_re_records() {
    #[derive(nativeview_store::NvTable)]
    #[nv_table(name = "nv.test.plugin_pictures.current_color", storage = "sparse")]
    #[allow(dead_code)]
    struct CurrentColorPlugin {
        #[effect(paint)]
        tag: u32,
    }
    struct CurrentColorSystem;
    impl crate::CompositorTableSystem for CurrentColorSystem {
        fn slot(&self) -> TableSlot {
            CurrentColorPlugin::slot()
        }
    }
    impl SkiaTableSystem for CurrentColorSystem {
        fn composites_src_over(&self) -> bool {
            true
        }
        fn paint(&self, _: &NodeStore, _: NodeId, target: &PluginCanvas<'_>) -> bool {
            let c = target.inherited_text_color();
            let rect = (0.0, 0.0, target.width(), target.height());
            crate::table_system::fill_test_rect(target, rect, ColorRgba::rgb(c.r(), c.g(), c.b()));
            true
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(16.0))
            .height(Length::points(16.0));
        tx.edit::<nativeview_tables::tables::Typography>(NodeId::ROOT)
            .color(Rgba::rgb(10, 200, 30));
        tx.edit::<CurrentColorPlugin>(n).tag(1);
        tx.commit_into(&mut changes);
        n
    };
    let mut backend = SkiaBackend::new();
    backend.register_table_system(CurrentColorSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 16.0,
            height: 16.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(16, 16).expect("cpu surface");
    let mut render = |backend: &SkiaBackend, store: &NodeStore| {
        surface.reset_cache_stats();
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, registry)))
            .expect("render");
        let mut buf = PixelBuffer::new(16, 16);
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        (surface.cache_stats().plugin_recordings, buf.get_rgb(8, 8))
    };
    assert_eq!(render(&backend, &store), (1, Some((10, 200, 30))));
    assert_eq!(render(&backend, &store), (0, Some((10, 200, 30))));
    {
        let mut tx = store.tx();
        tx.edit::<nativeview_tables::tables::Typography>(NodeId::ROOT)
            .color(Rgba::rgb(200, 20, 90));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("color commit");
    assert_eq!(render(&backend, &store), (1, Some((200, 20, 90))));
    let _ = node;
}

/// A third-party plugin that clears its canvas (`BlendMode::Src`) without opting into
/// `composites_src_over` is isolated by default: the backdrop under the node survives.
#[test]
fn default_isolation_keeps_a_plugin_clear_from_punching_through_the_backdrop() {
    struct ClearingSystem;
    impl crate::CompositorTableSystem for ClearingSystem {
        fn slot(&self) -> TableSlot {
            ParityPlugin::slot()
        }
    }
    impl SkiaTableSystem for ClearingSystem {
        fn paint(&self, _: &NodeStore, _: NodeId, target: &PluginCanvas<'_>) -> bool {
            target.canvas().clear(Color::TRANSPARENT);
            crate::table_system::fill_test_rect(
                target,
                (0.0, 0.0, 8.0, 8.0),
                ColorRgba::rgb(0, 0, 255),
            );
            true
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let parent = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[n]);
        tx.edit::<Layout>(parent)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<Visual>(parent).background(Rgba::rgb(200, 40, 20));
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.edit::<ParityPlugin>(n).color_rgba(0);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ClearingSystem);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 32.0,
            height: 32.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(32, 32).expect("cpu surface");
    let (scene, registry) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
        .expect("render");
    let mut buf = PixelBuffer::new(32, 32);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    assert_eq!(buf.get_rgb(4, 4), Some((0, 0, 255)), "plugin ink");
    assert_eq!(
        buf.get_rgb(20, 20),
        Some((200, 40, 20)),
        "cleared area shows the parent backdrop"
    );
}

fn render_on(fx: &Fixture, surface: &mut CpuSkiaSurface) -> RendererCacheStats {
    surface.reset_cache_stats();
    let (scene, registry) = fx.backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&fx.store, registry)))
        .expect("render");
    surface.cache_stats()
}

#[test]
fn removed_nodes_drop_their_pictures_in_every_presenter() {
    let mut fx = Fixture::new();
    let mut changes = ChangeSet::default();
    let survivor = {
        let mut tx = fx.store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[fx.node, n]);
        tx.edit::<Layout>(n)
            .width(Length::points(40.0))
            .height(Length::points(40.0));
        tx.edit::<ParityPlugin>(n)
            .color_rgba(ColorRgba::rgb(40, 220, 40).to_u32());
        tx.commit_into(&mut changes);
        n
    };
    fx.backend.commit(&fx.store, &changes).expect("commit");
    let mut second = CpuSkiaSurface::new(160, 160).expect("second presenter");
    assert_eq!(fx.render(1.0).plugin_entries, 2);
    let both = render_on(&fx, &mut second);
    assert_eq!(both.plugin_entries, 2);
    let survivor_bytes = both.plugin_bytes / 2;

    // Two commits between frames: the second presenter still sees the first commit's removal.
    let mut changes = ChangeSet::default();
    {
        let mut tx = fx.store.tx();
        tx.remove(fx.node);
        tx.commit_into(&mut changes);
    }
    fx.backend.commit(&fx.store, &changes).expect("remove commit");
    fx.backend
        .commit(&fx.store, &ChangeSet::default())
        .expect("empty commit");

    for st in [fx.render(1.0), render_on(&fx, &mut second)] {
        assert_eq!((st.plugin_entries, st.plugin_recordings, st.plugin_hits), (1, 0, 1));
        assert_eq!(st.plugin_bytes, survivor_bytes, "only the survivor's picture stays");
        assert_eq!(st.evictions, 0, "removal is not an LRU eviction");
    }
    assert!(fx.store.is_live(survivor));

    // A backend reset starts a new log: presenters drop every picture on their next frame.
    fx.backend.reset();
    let st = render_on(&fx, &mut second);
    assert_eq!((st.plugin_entries, st.plugin_bytes), (0, 0));
}

/// Two plugins on one node: the second draws, then clears translucently (`BlendMode::Src` after
/// [`PluginCanvas::isolate`], like `SkiaCanvasSink::clear`). The clear replaces only its own
/// plugin's pixels: the first plugin's ink stays underneath, as with one DOM element per plugin.
#[test]
fn a_translucent_post_draw_clear_replaces_only_its_own_plugins_pixels() {
    #[derive(nativeview_store::NvTable)]
    #[nv_table(name = "nv.test.plugin_pictures.clearing_canvas", storage = "sparse")]
    #[allow(dead_code)]
    struct ClearingCanvasPlugin {
        #[effect(paint)]
        tag: u32,
    }
    struct GreenSystem;
    impl crate::CompositorTableSystem for GreenSystem {
        fn slot(&self) -> TableSlot {
            ParityPlugin::slot()
        }
    }
    impl SkiaTableSystem for GreenSystem {
        fn composites_src_over(&self) -> bool {
            true
        }
        fn paint(&self, _: &NodeStore, _: NodeId, target: &PluginCanvas<'_>) -> bool {
            let rect = (0.0, 0.0, target.width(), target.height());
            crate::table_system::fill_test_rect(target, rect, ColorRgba::rgb(0, 200, 0));
            true
        }
    }
    struct ClearingCanvasSystem;
    impl crate::CompositorTableSystem for ClearingCanvasSystem {
        fn slot(&self) -> TableSlot {
            ClearingCanvasPlugin::slot()
        }
    }
    impl SkiaTableSystem for ClearingCanvasSystem {
        fn composites_src_over(&self) -> bool {
            true
        }
        fn paint(&self, _: &NodeStore, _: NodeId, target: &PluginCanvas<'_>) -> bool {
            crate::table_system::fill_test_rect(
                target,
                (0.0, 0.0, 8.0, 8.0),
                ColorRgba::rgb(0, 0, 255),
            );
            target.isolate();
            let mut paint = skia_safe::Paint::default();
            paint.set_blend_mode(skia_safe::BlendMode::Src);
            paint.set_color(Color::from_argb(128, 255, 0, 0));
            let full = skia_safe::Rect::from_wh(target.width(), target.height());
            target.canvas().draw_rect(full, &paint);
            true
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .width(Length::points(16.0))
            .height(Length::points(16.0));
        tx.edit::<ParityPlugin>(n).color_rgba(0);
        tx.edit::<ClearingCanvasPlugin>(n).tag(1);
        tx.commit_into(&mut changes);
    }
    let mut backend = SkiaBackend::new();
    backend.register_table_system(GreenSystem);
    backend.register_table_system(ClearingCanvasSystem);
    let viewport = Viewport {
        width: 16.0,
        height: 16.0,
        scale_factor: 1.0,
    };
    backend.set_viewport(SurfaceId::ROOT, viewport);
    backend.commit(&store, &changes).expect("commit");
    let mut surface = CpuSkiaSurface::new(16, 16).expect("cpu surface");
    for frame in 0..2 {
        let (scene, registry) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((&store, registry)))
            .expect("render");
        let mut buf = PixelBuffer::new(16, 16);
        surface.copy_to_pixel_buffer(&mut buf).expect("readback");
        // Half-transparent red over the first plugin's green, both where the second plugin drew
        // blue (replaced, not blended) and where it drew nothing.
        for (x, y) in [(4, 4), (12, 12)] {
            let (r, g, b) = buf.get_rgb(x, y).expect("pixel");
            assert!(
                (126..=130).contains(&r) && (98..=102).contains(&g) && b == 0,
                "frame {frame} ({x},{y}): {:?}",
                (r, g, b)
            );
        }
    }
    assert_eq!(surface.cache_stats().plugin_entries, 1);
}

/// The 16 MiB picture budget bounds real memory only if `Picture::approximate_bytes_used` counts
/// path data: a 100k-point translucent polyline must weigh at least its points.
#[test]
fn picture_bytes_count_large_path_data() {
    const POINTS: usize = 100_000;
    struct PolylineSystem;
    impl crate::CompositorTableSystem for PolylineSystem {
        fn slot(&self) -> TableSlot {
            ParityPlugin::slot()
        }
    }
    impl SkiaTableSystem for PolylineSystem {
        fn paint(&self, _: &NodeStore, _: NodeId, target: &PluginCanvas<'_>) -> bool {
            let mut builder = skia_safe::PathBuilder::new();
            builder.move_to((0.0, 0.0));
            for i in 1..POINTS {
                let x = (i % 400) as f32 * 0.1;
                builder.line_to((x, (i / 400) as f32 * 0.16));
            }
            let mut paint = skia_safe::Paint::default();
            paint.set_style(skia_safe::PaintStyle::Stroke);
            paint.set_anti_alias(true);
            paint.set_color(Color::from_argb(96, 255, 255, 255));
            target.draw_path(&builder.detach(), &paint);
            true
        }
    }

    let mut fx = Fixture::new();
    fx.backend.register_table_system(PolylineSystem);
    fx.backend
        .commit(&fx.store, &ChangeSet::default())
        .expect("registry commit");
    let st = fx.render(1.0);
    assert_eq!((st.plugin_recordings, st.plugin_entries), (1, 1));
    let point_bytes = POINTS * std::mem::size_of::<skia_safe::Point>();
    assert!(
        st.plugin_bytes >= point_bytes,
        "picture bytes {} undercount {POINTS} path points ({point_bytes} bytes)",
        st.plugin_bytes
    );
}
