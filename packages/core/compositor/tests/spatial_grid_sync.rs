//! Integration test verifying `CompositorScene` refreshes `StackingPlan`'s `ScopeSpatialGrid`
//! on incremental `LAYOUT` deltas even when no scope in the scene clips (`!has_any_clip()`).

use nativeview_compositor::{CompositorScene, SceneSyncEnv, SyncCommitParams};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

#[test]
fn overflow_visible_2d_grid_refreshes_spatial_grid_on_incremental_layout_move() {
    let vp = Viewport {
        width: 1000.0,
        height: 1000.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    // 200-cell `overflow: visible` 2D grid directly under `NodeId::ROOT` (`!has_any_clip()`).
    // Cell #50 is placed at `(200, 200)` (row 2, col 10 -> wait: lay out 20x10 with 20px pitch,
    // placing cell #50 explicitly at `(200, 200)` with no other cell overlapping `(200..240, 200..240)`
    // or `(800..840, 800..840)`).
    let cell_50 = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(vp.width))
            .height(Length::points(vp.height));

        let mut cells = Vec::with_capacity(200);
        for i in 0..200usize {
            let cell = tx.create();
            let (x, y) = if i == 50 {
                (200.0, 200.0)
            } else {
                // Keep all other 199 cells in `[0..760) x [0..160)` and `[0..760) x [300..560)` so
                // neither `(210, 210)` nor `(810, 810)` overlaps any other cell.
                let col = (i % 20) as f32;
                let row = (i / 20) as f32;
                let y = if row < 4.0 {
                    row * 35.0
                } else {
                    300.0 + (row - 4.0) * 35.0
                };
                (col * 35.0, y)
            };
            tx.edit::<Layout>(cell)
                .position(Position::Absolute)
                .inset_left(Length::points(x))
                .inset_top(Length::points(y))
                .width(Length::points(30.0))
                .height(Length::points(30.0));
            tx.edit::<Visual>(cell).background(Rgba::rgb(40, 120, 220));
            cells.push(cell);
        }
        tx.set_children(NodeId::ROOT, &cells);
        tx.commit_into(&mut changes);
        cells[50]
    };

    let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
    layout_scene.set_viewport(vp);
    let out = layout_scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);

    let mut comp = CompositorScene::new();
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport: vp,
            viewport_dirty: true,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    let root_scope = comp.stacking_plan().root.expect("root scope");
    assert!(
        !comp.stacking_plan().has_any_clip(),
        "scene must be overflow: visible with no clipping scopes"
    );
    assert!(
        comp.stacking_plan().has_any_spatial_grid(),
        "200-cell root scope must build a ScopeSpatialGrid"
    );
    assert!(comp.stacking_plan().scope_spatial_grid(root_scope).is_some());

    // Before move: hits cell #50 at (210, 210), misses at (810, 810).
    assert_eq!(
        layout_scene.hit_test_with_plan(
            &store,
            comp.stacking_plan(),
            210.0,
            210.0,
            |_, b| b,
            |id| id != NodeId::ROOT,
        ),
        Some(cell_50)
    );
    assert_eq!(
        layout_scene.hit_test_with_plan(
            &store,
            comp.stacking_plan(),
            810.0,
            810.0,
            |_, b| b,
            |id| id != NodeId::ROOT,
        ),
        None
    );

    // Incremental LAYOUT move of cell #50 from (200, 200) to (800, 800).
    let prev_rebuilds = comp.stats().stacking_rebuilds;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(cell_50)
            .inset_left(Length::points(800.0))
            .inset_top(Length::points(800.0));
        tx.commit_into(&mut changes);
    }
    let out = layout_scene.commit_frame(&store, &changes);
    assert!(out.layout_ran);
    let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes: &changes,
            viewport: vp,
            viewport_dirty: false,
            layout_ran: out.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );

    assert_eq!(
        comp.stats().stacking_rebuilds, prev_rebuilds,
        "moving cell #50 must take the incremental LAYOUT delta path, not full StackingPlan rebuild"
    );
    assert!(comp.stacking_plan().scope_spatial_grid(root_scope).is_some());

    // After move: hits cell #50 at (810, 810), misses at (210, 210).
    assert_eq!(
        layout_scene.hit_test_with_plan(
            &store,
            comp.stacking_plan(),
            810.0,
            810.0,
            |_, b| b,
            |id| id != NodeId::ROOT,
        ),
        Some(cell_50)
    );
    assert_eq!(
        layout_scene.hit_test_with_plan(
            &store,
            comp.stacking_plan(),
            210.0,
            210.0,
            |_, b| b,
            |id| id != NodeId::ROOT,
        ),
        None
    );
}
