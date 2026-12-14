//! 2D spatial hash grid acceleration for large [`StackingScope`](super::StackingScope) hit-testing.
//!
//! When a non-transformed scope contains at least [`SPATIAL_GRID_THRESHOLD`] items sharing a
//! common [`ClipScrollIdx`], building a [`SpatialGrid2D<u32>`] over the scope's unscrolled layout
//! bounds reduces 2D grid/spreadsheet/canvas point hit-testing from O(N) (or O(sqrt N) under 1D
//! viewport-band culling) to **O(1)** with **0 allocations** on query and **0 steady-state
//! allocations** across layout rebuilds.

use nativeview_engine::LayoutRect;
use nativeview_store::NodeId;

use crate::SpatialGrid2D;

use super::{ClipScrollIdx, ItemOutsetPads, ScopeIdx, StackingPlan};

/// Minimum item count in a non-transformed scope before a 2D spatial hash grid is built for
/// O(1) hit-testing.
pub const SPATIAL_GRID_THRESHOLD: usize = 128;

/// Boundary padding (in logical pixels) applied to indexed AABBs to preserve inclusive `>=`/`<=`
/// hit semantics under floating-point ULP drift after subtracting large scroll offsets.
const SPATIAL_AABB_PAD: f32 = 0.5;

/// Precomputed 2D spatial hash index for one [`StackingScope`](super::StackingScope).
#[derive(Debug, Clone, Default)]
pub struct ScopeSpatialGrid {
    /// Whether this pooled grid currently holds a valid spatial index for its owning scope.
    pub active: bool,
    /// Common [`ClipScrollIdx`] shared by every item in the owning scope.
    pub common_cs: ClipScrollIdx,
    /// Spatial hash grid mapping unscrolled layout AABBs to relative item indices (`0..items_len`).
    pub grid: SpatialGrid2D<u32>,
}

impl ScopeSpatialGrid {
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.active = false;
        self.common_cs = ClipScrollIdx::NONE;
        self.grid.clear();
    }
}

impl StackingPlan {
    /// Returns the precomputed [`ScopeSpatialGrid`] for `scope`, or `None` when absent/ineligible.
    #[inline]
    pub fn scope_spatial_grid(&self, scope: ScopeIdx) -> Option<&ScopeSpatialGrid> {
        let &slot = self.scope_spatial_idx.get(scope.index())?;
        if slot == u32::MAX {
            return None;
        }
        self.spatial_grids.get(slot as usize).filter(|g| g.active)
    }

    /// Returns `true` when at least one scope currently has an active [`ScopeSpatialGrid`].
    #[inline]
    pub fn has_any_spatial_grid(&self) -> bool {
        self.spatial_grids[..self.spatial_grids_used]
            .iter()
            .any(|g| g.active)
    }

    /// Clears all per-scope spatial grid assignments while retaining pooled [`SpatialGrid2D`]
    /// heap capacities for future rebuilds.
    pub(crate) fn clear_scope_spatial_grids(&mut self) {
        self.scope_spatial_idx.clear();
        for g in &mut self.spatial_grids[..self.spatial_grids_used] {
            g.clear();
        }
        self.spatial_grids_used = 0;
    }

    /// Invalidates the cached spatial grid for `scope` (e.g. after in-place z-index re-sort)
    /// while preserving its assigned pool slot in [`Self::scope_spatial_idx`] for 0-alloc reuse.
    #[inline]
    pub(crate) fn invalidate_single_scope_spatial(&mut self, scope: ScopeIdx) {
        if let Some(&slot) = self.scope_spatial_idx.get(scope.index())
            && slot != u32::MAX
            && let Some(grid) = self.spatial_grids.get_mut(slot as usize)
        {
            grid.clear();
        }
    }

    /// Returns the shared [`ClipScrollIdx`] when scope `s` is eligible for 2D spatial grid
    /// acceleration: non-transformed, `items_len >= min_items`, every item shares `common_cs`,
    /// and no child scope escapes `common_cs` (e.g. via a `position: fixed` descendant).
    pub(crate) fn spatial_candidate_cs(&self, s: usize, min_items: usize) -> Option<ClipScrollIdx> {
        let sc = self.scopes[s];
        let len = sc.items_len.as_usize();
        if sc.has_transform || len < min_items {
            return None;
        }
        let start = sc.items_start as usize;
        let end = start + len;
        let items = self.ordered_items.get(start..end)?;
        let common_cs = items[0].clip_scroll;
        for it in items {
            if it.clip_scroll != common_cs {
                return None;
            }
            if common_cs.is_some() && it.child_scope.is_some() {
                let cs = self.scopes[it.child_scope.index()];
                if !self.is_clip_descendant(cs.min_descendant_clip, common_cs) {
                    return None;
                }
            }
        }
        Some(common_cs)
    }

    /// Rebuilds [`Self::scope_spatial_idx`] and pooled [`Self::spatial_grids`] for every eligible
    /// scope using already-computed [`Self::scope_extents`].
    pub(crate) fn build_scope_spatial_grids(
        &mut self,
        min_items: usize,
        rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
    ) {
        let n_scopes = self.scopes.len();
        self.clear_scope_spatial_grids();
        self.scope_spatial_idx.resize(n_scopes, u32::MAX);

        for s in 0..n_scopes {
            let Some(common_cs) = self.spatial_candidate_cs(s, min_items) else {
                continue;
            };
            let slot = self.spatial_grids_used;
            if slot == self.spatial_grids.len() {
                self.spatial_grids.push(ScopeSpatialGrid::default());
            }
            if self.populate_scope_spatial_grid(s, slot, common_cs, rect_of, outset_of) {
                self.scope_spatial_idx[s] = slot as u32;
                self.spatial_grids_used += 1;
            }
        }
    }

    /// Refreshes (or clears) the spatial grid for a single scope `scope_idx` using its updated
    /// child extents in [`Self::scope_extents`].
    pub(crate) fn refresh_single_scope_spatial(
        &mut self,
        scope_idx: ScopeIdx,
        min_items: usize,
        rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
    ) {
        let s = scope_idx.index();
        if s >= self.scopes.len() {
            return;
        }
        if self.scope_spatial_idx.len() < self.scopes.len() {
            self.scope_spatial_idx.resize(self.scopes.len(), u32::MAX);
        }
        let Some(common_cs) = self.spatial_candidate_cs(s, min_items) else {
            self.invalidate_single_scope_spatial(scope_idx);
            return;
        };
        let existing = self.scope_spatial_idx[s];
        let (slot, is_new) = if existing != u32::MAX && (existing as usize) < self.spatial_grids.len()
        {
            (existing as usize, false)
        } else {
            let idx = self.spatial_grids_used;
            if idx == self.spatial_grids.len() {
                self.spatial_grids.push(ScopeSpatialGrid::default());
            }
            (idx, true)
        };
        if self.populate_scope_spatial_grid(s, slot, common_cs, rect_of, outset_of) {
            self.scope_spatial_idx[s] = slot as u32;
            if is_new {
                self.spatial_grids_used += 1;
            }
        }
    }

    fn populate_scope_spatial_grid(
        &mut self,
        s: usize,
        slot: usize,
        common_cs: ClipScrollIdx,
        rect_of: &impl Fn(NodeId) -> Option<LayoutRect>,
        outset_of: &impl Fn(NodeId) -> ItemOutsetPads,
    ) -> bool {
        const OVERFLOW_AABB: (f32, f32, f32, f32) = (
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::INFINITY,
        );

        let sc = self.scopes[s];
        let start = sc.items_start as usize;
        let len = sc.items_len.as_usize();
        let end = start + len;

        // Disjoint field borrows so we can stream directly into the pooled `SpatialGrid2D`.
        let items = &self.ordered_items[start..end];
        let extents = &self.scope_extents;
        let entry = &mut self.spatial_grids[slot];
        entry.common_cs = common_cs;

        let iter = items.iter().enumerate().map(|(rel_idx, it)| {
            let idx = rel_idx as u32;
            let aabb = if it.child_scope.is_some() {
                let ext = extents[it.child_scope.index()];
                if ext.disqualified || !ext.has_bounds {
                    // Unbounded / transformed / sticky child scope: place in overflow so it is
                    // always tested without forfeiting O(1) indexing for the remaining items.
                    OVERFLOW_AABB
                } else {
                    (
                        ext.min_x - SPATIAL_AABB_PAD,
                        ext.min_y - SPATIAL_AABB_PAD,
                        ext.max_x + SPATIAL_AABB_PAD,
                        ext.max_y + SPATIAL_AABB_PAD,
                    )
                }
            } else if let Some(r) = rect_of(it.node_id)
                && r.x.is_finite()
                && r.y.is_finite()
                && r.width.is_finite()
                && r.height.is_finite()
            {
                let p = outset_of(it.node_id);
                (
                    r.x - p.left - SPATIAL_AABB_PAD,
                    r.y - p.top - SPATIAL_AABB_PAD,
                    r.x + r.width + p.right + SPATIAL_AABB_PAD,
                    r.y + r.height + p.bottom + SPATIAL_AABB_PAD,
                )
            } else {
                // Missing or non-finite leaf rect: route to overflow so it is never silently dropped.
                OVERFLOW_AABB
            };
            (aabb, idx)
        });

        entry.grid.rebuild_from_iter(iter);
        if entry.grid.is_empty() || entry.grid.overflow_len().saturating_mul(2) >= len {
            entry.clear();
            return false;
        }
        entry.active = true;
        true
    }
}

#[cfg(all(test, feature = "taffy"))]
mod tests {
    use nativeview_engine::{LayoutRect, Viewport};
    use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
    use nativeview_tables::tables::{Layout, Position};

    use super::*;
    use crate::scene::stacking::SceneStackingStyleSource;
    use crate::{LaidOutScene, TaffyStoreLayout};

    #[test]
    fn invalidate_and_refresh_reuses_pool_slot_without_growth_and_routes_none_leaf_to_overflow() {
        let vp = Viewport {
            width: 800.0,
            height: 600.0,
            scale_factor: 1.0,
        };
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let cells: Vec<NodeId> = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(800.0))
                .height(Length::points(600.0));
            let mut kids = Vec::with_capacity(SPATIAL_GRID_THRESHOLD + 16);
            for i in 0..(SPATIAL_GRID_THRESHOLD + 16) {
                let c = tx.create();
                tx.edit::<Layout>(c)
                    .position(Position::Absolute)
                    .inset_left(Length::points((i % 16) as f32 * 40.0))
                    .inset_top(Length::points((i / 16) as f32 * 40.0))
                    .width(Length::points(36.0))
                    .height(Length::points(36.0));
                kids.push(c);
            }
            tx.set_children(NodeId::ROOT, &kids);
            tx.commit_into(&mut changes);
            kids
        };

        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(vp);
        scene.commit_frame(&store, &changes);

        let mut plan = StackingPlan::default();
        let style = SceneStackingStyleSource::new(scene.style_cascade(), |_, b| b);
        plan.build(&store, &[], &[], &style);
        plan.build_scope_bands(
            super::super::BAND_CULL_MIN_ITEMS,
            |id| scene.layout_of(id),
            |_| ItemOutsetPads::ZERO,
        );

        let root_scope = plan.root.expect("root scope");
        assert!(plan.has_any_spatial_grid());
        assert!(plan.scope_spatial_grid(root_scope).is_some());
        let initial_pool_len = plan.spatial_grids.len();
        let initial_used = plan.spatial_grids_used;
        assert_eq!(initial_pool_len, 1);
        assert_eq!(initial_used, 1);

        // Alternating invalidate / refresh must reuse the exact same slot without growing the pool.
        for _ in 0..16 {
            plan.invalidate_single_scope_spatial(root_scope);
            assert!(plan.scope_spatial_grid(root_scope).is_none());
            assert!(!plan.has_any_spatial_grid());
            assert_eq!(plan.spatial_grids.len(), initial_pool_len);
            assert_eq!(plan.spatial_grids_used, initial_used);

            plan.refresh_single_scope_spatial(
                root_scope,
                SPATIAL_GRID_THRESHOLD,
                &|id| scene.layout_of(id),
                &|_| ItemOutsetPads::ZERO,
            );
            assert!(plan.scope_spatial_grid(root_scope).is_some());
            assert!(plan.has_any_spatial_grid());
            assert_eq!(plan.spatial_grids.len(), initial_pool_len);
            assert_eq!(plan.spatial_grids_used, initial_used);
        }

        // Leaf with `rect_of == None` must be routed to `overflow` rather than dropped.
        let missing_leaf = cells[7];
        plan.refresh_single_scope_spatial(
            root_scope,
            SPATIAL_GRID_THRESHOLD,
            &|id| if id == missing_leaf { None } else { scene.layout_of(id) },
            &|_| ItemOutsetPads::ZERO,
        );
        let grid = plan.scope_spatial_grid(root_scope).expect("grid active");
        assert_eq!(grid.grid.overflow_len(), 1);
        let missing_rel = plan
            .scope_items(root_scope)
            .iter()
            .position(|it| it.node_id == missing_leaf)
            .expect("missing leaf in scope") as u32;
        let mut seen = Vec::new();
        grid.grid.for_each_at_point(9999.0, 9999.0, |idx| seen.push(idx));
        assert!(
            seen.contains(&missing_rel),
            "leaf with rect_of == None must be routed to overflow and visited on point queries"
        );

        // `build_scope_bands` on an empty plan (`n_scopes == 0`) must clear spatial grids.
        plan.scopes.clear();
        plan.build_scope_bands(
            super::super::BAND_CULL_MIN_ITEMS,
            |_: NodeId| -> Option<LayoutRect> { None },
            |_| ItemOutsetPads::ZERO,
        );
        assert!(!plan.has_any_spatial_grid());
        assert_eq!(plan.spatial_grids_used, 0);
        assert!(plan.scope_spatial_grid(root_scope).is_none());
    }
}
