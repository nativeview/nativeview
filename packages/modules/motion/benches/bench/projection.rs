//! `ProjectionEngine` at 120 Hz: 100 FLIP rows gliding after a list reflow plus 10 shared
//! elements flying between screens.

use std::collections::HashMap;
use std::hint::black_box;

use criterion::{BatchSize, Criterion};
use nativeview_abi::{Key64, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{authored_transform, ProjectionLayout};
use nativeview_motion::{
    write_layout_projection, LayoutAnimMode, LayoutProjection, Motion, ProjectionEngine, SharedElementConfig,
};
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::register_core_tables;
use nativeview_tables::transform::Transform2D;

const ROWS: usize = 100;
const SHARED: usize = 10;

struct Layout<'a> {
    store: &'a NodeStore,
    rects: &'a HashMap<NodeId, LayoutRect>,
}

impl ProjectionLayout for Layout<'_> {
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.store.is_live(id).then(|| self.rects.get(&id).copied()).flatten()
    }
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        authored_transform(self.store, id)
    }
}

struct Scene {
    store: NodeStore,
    engine: ProjectionEngine,
    rects: HashMap<NodeId, LayoutRect>,
}

impl Scene {
    fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        self.engine.on_commit(&self.store, &changes.created, &changes.touched, &changes.removed, detached);
        out
    }

    fn layout(&mut self) {
        self.engine.on_layout(&Layout { store: &self.store, rects: &self.rects }, false);
    }
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> LayoutRect {
    LayoutRect { x, y, width, height }
}

fn shared(i: usize) -> Option<LayoutProjection> {
    Some(LayoutProjection {
        layout_id: Key64(0x5EED_0000 + i as u64),
        shared: SharedElementConfig::new(),
        ..LayoutProjection::new(LayoutAnimMode::None)
    })
}

/// The scene one frame after the reflow and the navigation: every flight just started.
fn flying() -> ProjectionEngine {
    register_core_tables();
    let mut s = Scene { store: NodeStore::new(), engine: ProjectionEngine::new(), rects: HashMap::new() };
    let (rows, thumbs) = s.commit(|tx| {
        let rows: Vec<NodeId> = (0..ROWS).map(|_| tx.create()).collect();
        let thumbs: Vec<NodeId> = (0..SHARED).map(|_| tx.create()).collect();
        for &r in &rows {
            write_layout_projection(tx, r, Some(LayoutProjection::new(LayoutAnimMode::Bounds)));
        }
        for (i, &t) in thumbs.iter().enumerate() {
            write_layout_projection(tx, t, shared(i));
        }
        let all: Vec<NodeId> = rows.iter().chain(&thumbs).copied().collect();
        tx.set_children(NodeId::ROOT, &all);
        (rows, thumbs)
    });
    for (i, &r) in rows.iter().enumerate() {
        s.rects.insert(r, rect(0.0, i as f32 * 40.0, 390.0, 40.0));
    }
    for (i, &t) in thumbs.iter().enumerate() {
        s.rects.insert(t, rect(16.0 + i as f32 * 36.0, 8.0, 32.0, 32.0));
    }
    s.layout();
    // The first row leaves (every other row glides up) and each thumbnail opens a hero.
    s.commit(|tx| {
        tx.remove(rows[0]);
        for &t in &thumbs {
            tx.remove(t);
        }
        let heroes: Vec<NodeId> = (0..SHARED).map(|_| tx.create()).collect();
        for (i, &h) in heroes.iter().enumerate() {
            write_layout_projection(tx, h, shared(i));
        }
        let all: Vec<NodeId> = rows[1..].iter().chain(&heroes).copied().collect();
        tx.set_children(NodeId::ROOT, &all);
    });
    for (i, &r) in rows[1..].iter().enumerate() {
        s.rects.insert(r, rect(0.0, i as f32 * 40.0, 390.0, 40.0));
    }
    let heroes: Vec<NodeId> = s.store.children(NodeId::ROOT)[ROWS - 1..].to_vec();
    for &h in &heroes {
        s.rects.insert(h, rect(0.0, 120.0, 390.0, 260.0));
    }
    s.layout();
    assert!(heroes.iter().all(|&h| s.engine.is_flying(h)), "every shared element flies");
    assert!(s.engine.needs_tick(), "the reflowed rows glide");
    s.engine
}

/// One 120 Hz frame of 99 FLIP rows and 10 shared-element flights (each iteration ticks a
/// fresh copy of the just-started scene; the copy is setup, not measured).
pub fn bench(c: &mut Criterion) {
    let engine = flying();
    c.bench_function("motion_projection_tick_100_flip_10_shared", |b| {
        b.iter_batched_ref(
            || engine.clone(),
            |warm| {
                let moving = warm.tick(black_box(1.0 / 120.0));
                warm.drain_changed(|id| {
                    black_box(id);
                });
                black_box(moving)
            },
            BatchSize::SmallInput,
        );
    });
}
