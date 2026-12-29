use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::ColorRgba;
use nativeview_compositor::{
    replay_scene_into, CompositorScene, LocalPaintOp, ReplaySink, SceneSyncEnv, SyncCommitParams,
};
use nativeview_engine::{LayoutRect, Viewport};
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Overflow, Scroll, ScrollAxes, Transform, Visual};

#[derive(Default)]
struct NullReplaySink {
    ops: usize,
}

impl ReplaySink for NullReplaySink {
    #[inline] fn push_opacity(&mut self, _alpha: f32) {}
    #[inline] fn pop_opacity(&mut self) {}
    #[inline] fn push_transform(&mut self, _matrix: [f32; 6]) {}
    #[inline] fn pop_transform(&mut self) {}
    #[inline] fn push_clip(&mut self, _rect: LayoutRect, _radius: f32) {}
    #[inline] fn pop_clip(&mut self) {}
    #[inline]
    fn paint_local_op(
        &mut self,
        _scene: &CompositorScene,
        _op: LocalPaintOp,
        _wx: f32,
        _wy: f32,
        _width: f32,
        _height: f32,
    ) {
        self.ops += 1;
    }
    #[inline]
    fn paint_scrollbar_thumb(&mut self, _rect: LayoutRect, _radius: f32, _color: ColorRgba) {
        self.ops += 1;
    }
    #[inline]
    fn paint_backdrop(&mut self, _rect: LayoutRect, _color: ColorRgba) {
        self.ops += 1;
    }
}

fn bench_replay(c: &mut Criterion, name: &str, scene: &CompositorScene) {
    c.bench_function(name, |b| {
        b.iter(|| {
            let mut sink = NullReplaySink::default();
            replay_scene_into(black_box(scene), &mut sink);
            black_box(sink.ops)
        });
    });
}

fn bench_compositor_replay(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let viewport = Viewport { width: 1280.0, height: 800.0, scale_factor: 2.0 };
    let scroll_id = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(1280.0))
            .height(Length::points(800.0));
        let sc = tx.create();
        tx.edit::<Layout>(sc)
            .width(Length::points(1280.0))
            .height(Length::points(800.0));
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical);
        let mut children = Vec::with_capacity(200);
        for i in 0..200u32 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .width(Length::points(1200.0))
                .height(Length::points(36.0))
                .flex_shrink(0.0);
            tx.edit::<Visual>(row).background(Rgba::rgb((i % 255) as u8, 40, 60));
            children.push(row);
        }
        tx.set_children(sc, &children);
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.commit_into(&mut changes);
        sc
    };
    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    layout.set_viewport(viewport);
    let outcome = layout.commit_frame(&store, &changes);
    let mut scene = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    let _ = scene.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport,
            viewport_dirty: true,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    bench_replay(c, "compositor_replay_200_rows_null_sink", &scene);

    c.bench_function("compositor_scroll_update_200_rows", |b| {
        let mut offset = 0.0f32;
        b.iter(|| {
            offset = (offset + 4.0) % 400.0;
            let env = SceneSyncEnv::minimal(&store, &layout, None);
            black_box(scene.update_scroll(&env, scroll_id, 0.0, offset))
        });
    });

    let row = store.children(scroll_id)[0];
    let mut tx = store.tx();
    tx.edit::<Transform>(row).translate_x(1.0);
    tx.commit_into(&mut changes);
    layout.commit_frame(&store, &changes);
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    scene.update_composite_nodes(&env, &[row], false);
    bench_replay(c, "compositor_replay_200_rows_promoted_content", &scene);
}

criterion_group!(benches, bench_compositor_replay);
criterion_main!(benches);
