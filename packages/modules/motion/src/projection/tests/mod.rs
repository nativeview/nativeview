//! [`ProjectionEngine`] unit tests against a real `NodeStore` and hand-written layout rects. Visual
//! rectangles are measured the way a compositor paints them: the node's pose composed over its
//! authored transform, then every ancestor's (posed) transform and scroll offset, or only scroll
//! offsets for top-layer promoted nodes.

mod flip_review;
mod layout_flip;
mod review_regressions;
mod shared_elements;

use std::collections::HashMap;

use nativeview_abi::{Key64, NodeId};
use nativeview_engine::LayoutRect;
use nativeview_physics::HeroRect;
use nativeview_store::{ChangeSet, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{register_core_tables, Visual};
use nativeview_tables::transform::Transform2D;

use super::scale_correct::{hero, map_rect, matrix_of, then, translation};
use super::{write_layout_projection, LayoutAnimMode, LayoutProjection, ProjectionEngine, ProjectionLayout, SharedElementConfig};
use crate::table::Motion;

pub(super) const DT: f32 = 1.0 / 120.0;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> LayoutRect {
    LayoutRect { x, y, width: w, height: h }
}

struct FakeLayout<'a> {
    store: &'a NodeStore,
    rects: &'a HashMap<NodeId, LayoutRect>,
    offsets: &'a HashMap<NodeId, [f32; 2]>,
    sticky: &'a HashMap<NodeId, [f32; 2]>,
    overlay_deltas: &'a HashMap<NodeId, [f32; 2]>,
}

impl ProjectionLayout for FakeLayout<'_> {
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.store.is_live(id).then(|| self.rects.get(&id).copied()).flatten()
    }
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        super::authored_transform(self.store, id)
    }
    fn scroll_offset(&self, id: NodeId) -> Option<[f32; 2]> {
        self.offsets.get(&id).copied()
    }
    fn sticky_offset(&self, id: NodeId) -> [f32; 2] {
        self.sticky.get(&id).copied().unwrap_or([0.0; 2])
    }
    fn overlay_origin_delta(&self, id: NodeId) -> Option<[f32; 2]> {
        self.overlay_deltas.get(&id).copied()
    }
}

pub(super) struct Harness {
    pub store: NodeStore,
    pub eng: ProjectionEngine,
    pub rects: HashMap<NodeId, LayoutRect>,
    pub offsets: HashMap<NodeId, [f32; 2]>,
    pub sticky: HashMap<NodeId, [f32; 2]>,
    pub overlay_deltas: HashMap<NodeId, [f32; 2]>,
}

impl Harness {
    pub fn new() -> Self {
        register_core_tables();
        let _ = Motion::slot();
        Self {
            store: NodeStore::new(),
            eng: ProjectionEngine::new(),
            rects: HashMap::new(),
            offsets: HashMap::new(),
            sticky: HashMap::new(),
            overlay_deltas: HashMap::new(),
        }
    }

    /// Commits `f` and feeds the engine like the hook does.
    pub fn commit<R>(&mut self, f: impl FnOnce(&mut Transaction<'_>) -> R) -> R {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let out = f(&mut tx);
        tx.commit_into(&mut changes);
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        self.eng.on_commit(&self.store, &changes.created, &changes.touched, &changes.removed, detached);
        out
    }

    pub fn layout(&mut self) {
        self.eng.on_layout(
            &FakeLayout {
                store: &self.store,
                rects: &self.rects,
                offsets: &self.offsets,
                sticky: &self.sticky,
                overlay_deltas: &self.overlay_deltas,
            },
            false,
        );
    }

    pub fn scroll(&mut self, id: NodeId, x: f32, y: f32) -> bool {
        self.offsets.insert(id, [x, y]);
        self.eng.set_scroll_offset(id, x, y)
    }

    pub fn tick(&mut self, n: usize) {
        for _ in 0..n {
            self.eng.tick(DT);
        }
    }

    pub fn settle(&mut self) {
        let settled = (0..2000).any(|_| {
            let idle = !self.eng.needs_tick();
            if !idle {
                self.eng.tick(DT);
            }
            idle
        });
        assert!(settled, "engine never settled");
    }

    fn effective(&self, id: NodeId) -> Transform2D {
        let authored = super::authored_transform(&self.store, id);
        self.eng.pose(id).and_then(|p| p.transform(authored)).or(authored).unwrap_or(Transform2D::IDENTITY)
    }

    /// Where `id`'s laid-out box is painted in the viewport.
    pub fn visual(&self, id: NodeId) -> HeroRect {
        let r = self.rects[&id];
        let promoted = self.eng.pose(id).is_some_and(|p| p.promote);
        let mut m = matrix_of(&self.effective(id), r);
        let mut cur = self.store.parent(id);
        while let Some(a) = cur {
            if let Some(o) = self.offsets.get(&a) {
                m = then(&m, &translation(-o[0], -o[1]));
            }
            if !promoted && let Some(ar) = self.rects.get(&a) {
                m = then(&m, &matrix_of(&self.effective(a), *ar));
            }
            cur = self.store.parent(a);
        }
        map_rect(&m, hero(r, 0.0))
    }

    pub fn opacity(&self, id: NodeId) -> f32 {
        self.eng.pose(id).map_or(1.0, |p| p.opacity_of(1.0))
    }

    pub fn velocity(&self, id: NodeId) -> [f32; 4] {
        self.eng.flight_of(id).map_or([0.0; 4], |f| f.velocity())
    }
}

pub(super) fn node(tx: &mut Transaction<'_>, parent: NodeId, spec: Option<LayoutProjection>) -> NodeId {
    let n = tx.create();
    let mut kids = tx.store().children(parent).to_vec();
    kids.push(n);
    tx.set_children(parent, &kids);
    write_layout_projection(tx, n, spec);
    n
}

pub(super) fn layout(mode: LayoutAnimMode) -> Option<LayoutProjection> {
    Some(LayoutProjection::new(mode))
}

pub(super) fn shared(key: &str, cfg: SharedElementConfig) -> Option<LayoutProjection> {
    Some(LayoutProjection { layout_id: Key64::of(key), shared: cfg, ..LayoutProjection::new(LayoutAnimMode::None) })
}

pub(super) fn radius(tx: &mut Transaction<'_>, id: NodeId, r: f32) {
    tx.edit::<Visual>(id).border_radius(r);
}

#[track_caller]
pub(super) fn assert_hero(a: HeroRect, b: HeroRect, eps: f32) {
    let ok = (a.x - b.x).abs() <= eps
        && (a.y - b.y).abs() <= eps
        && (a.width - b.width).abs() <= eps
        && (a.height - b.height).abs() <= eps;
    assert!(ok, "expected {b:?}, got {a:?}");
}

pub(super) fn h(r: LayoutRect) -> HeroRect {
    hero(r, 0.0)
}
