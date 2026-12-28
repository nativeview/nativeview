//! Reactive plugin invalidation tests (watched slots, child mutations, time-varying bypass).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::tables::{Layout, Typography};

use super::cache_parity_tests::ParityPlugin;
use super::super::*;
use crate::table_system::{fill_test_rect, PluginCanvas, SkiaTableSystem};
use crate::{PixelBuffer, SkiaBackend};

#[test]
fn plugin_cache_honors_watches_slot_children_invalidation_and_time_varying_bypass() {
    struct ReactivePluginSystem {
        calls: Arc<AtomicU32>,
        time_varying: Arc<std::sync::atomic::AtomicBool>,
    }

    impl crate::CompositorTableSystem for ReactivePluginSystem {
        fn slot(&self) -> TableSlot { ParityPlugin::slot() }
        fn watched_slots(&self) -> nativeview_store::TableSet {
            nativeview_store::TableSet(Typography::slot().bit())
        }
        fn invalidates_on_children(&self) -> bool { true }
    }

    impl SkiaTableSystem for ReactivePluginSystem {
        fn may_be_time_varying(&self) -> bool { true }
        fn is_time_varying(&self, _store: &NodeStore, _node: NodeId) -> bool {
            self.time_varying.load(Ordering::Relaxed)
        }
        fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let color = store.try_row::<Typography>(node).map_or(ColorRgba::WHITE, |t| ColorRgba::from(t.color()));
            fill_test_rect(target, (0.0, 0.0, target.width(), target.height()), color);
            true
        }
    }

    let calls = Arc::new(AtomicU32::new(0));
    let time_varying = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (node, child) = {
        let mut tx = store.tx();
        let (n, c) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n).width(Length::points(32.0)).height(Length::points(32.0));
        tx.edit::<ParityPlugin>(n).color_rgba(0xFF00_00FF);
        tx.edit::<Typography>(n).color(Rgba::rgb(255, 0, 0));
        tx.commit_into(&mut changes);
        (n, c)
    };
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ReactivePluginSystem {
        calls: Arc::clone(&calls), time_varying: Arc::clone(&time_varying),
    });
    backend.set_viewport(SurfaceId::ROOT, Viewport { width: 64.0, height: 64.0, scale_factor: 1.0 });
    backend.commit(&store, &changes).unwrap();

    let mut surface = CpuSkiaSurface::new(64, 64).unwrap();
    let render = |surface: &mut CpuSkiaSurface, backend: &SkiaBackend, store: &NodeStore| {
        let (scene, reg) = backend.scene_paint_parts();
        surface
            .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
            .unwrap();
    };

    render(&mut surface, &backend, &store);
    render(&mut surface, &backend, &store);
    assert_eq!(calls.load(Ordering::Relaxed), 1, "static frame 2 must hit cache");

    // 1. Watched slot (Typography) change bumps plugin_epoch and re-records with new color.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(node).color(Rgba::rgb(0, 255, 0));
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    render(&mut surface, &backend, &store);
    assert_eq!(calls.load(Ordering::Relaxed), 2, "watched Typography edit must re-record");
    let mut buf = PixelBuffer::new(64, 64);
    surface.copy_to_pixel_buffer(&mut buf).unwrap();
    assert_eq!(buf.get_rgb(16, 16), Some((0, 255, 0)));

    // 2. Child list mutation triggers `invalidates_on_children` and re-records.
    {
        let mut tx = store.tx();
        tx.set_children(node, &[child]);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).unwrap();
    render(&mut surface, &backend, &store);
    assert_eq!(calls.load(Ordering::Relaxed), 3, "children edit must re-record");

    // 3. `is_time_varying == true` bypasses cache on every render without commit.
    time_varying.store(true, Ordering::Relaxed);
    render(&mut surface, &backend, &store);
    render(&mut surface, &backend, &store);
    assert_eq!(calls.load(Ordering::Relaxed), 5, "time-varying plugin must bypass picture cache");
}
