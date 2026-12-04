//! Tests for `SpatialFocusPolicy<TabOrderPolicy>` decorator composition, modal scope trapping,
//! group LRU memory, commit pruning, and warm zero-allocation traversal.

use nativeview_engine::Viewport;
use nativeview_layout::{
    FocusMove, FocusTraverseFlags, LaidOutScene, TaffyStoreLayout,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    core_realization_order, register_core_tables, FlexDirection, Interaction, Layout, Overflow,
    Overlay, OverlayFlags, OverlayLayer, Scroll, Visual,
};
use nativeview_tv::{
    FocusDirection, SpatialFocusGroupId, SpatialFocusOverrides, SpatialFocusPolicy,
};

nativeview_test_support::install_counting_allocator!();
use nativeview_test_support::count_allocs;

fn make_grid_scene() -> (NodeStore, LaidOutScene<TaffyStoreLayout>, [[NodeId; 3]; 2]) {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let grid = {
        let mut tx = store.tx();
        let root_col = tx.create();
        tx.edit::<Layout>(root_col)
            .width(Length::points(360.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);

        let mut rows = [NodeId::NULL; 2];
        let mut ids = [[NodeId::NULL; 3]; 2];
        for r in 0..2 {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .width(Length::points(360.0))
                .height(Length::points(100.0))
                .flex_direction(FlexDirection::Row);
            for slot in &mut ids[r] {
                let cell = tx.create();
                tx.edit::<Layout>(cell)
                    .width(Length::points(120.0))
                    .height(Length::points(100.0));
                tx.edit::<Interaction>(cell).focusable(true);
                *slot = cell;
            }
            tx.set_children(row, &ids[r]);
            rows[r] = row;
        }
        tx.set_children(root_col, &rows);
        tx.set_children(NodeId::ROOT, &[root_col]);
        tx.commit_into(&mut changes);
        ids
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    });
    scene.commit_frame(&store, &changes);
    (store, scene, grid)
}

#[test]
fn spatial_policy_navigates_2d_and_delegates_tab_to_inner_policy() {
    let (store, mut scene, grid) = make_grid_scene();
    let mut policy = SpatialFocusPolicy::new().with_wrap_axis(true);
    // Assign each row its own group so group LRU memory restores the last visited column.
    for (r, row) in grid.iter().enumerate() {
        for &id in row {
            policy.set_group(id, Some(SpatialFocusGroupId(r as u32 + 1)));
        }
    }
    scene.set_focus_traversal_policy(Box::new(policy));

    // Directional navigation: [0][0] -> Right -> [0][1] -> Down -> [1][1] -> Right -> [1][2] -> Up -> [0][1] (group memory!).
    let o1 = scene.traverse_focus(&store, Some(grid[0][0]), FocusMove::Right, FocusTraverseFlags::NONE);
    assert_eq!(o1.target, Some(grid[0][1]));
    assert!(!o1.wrapped);

    let o2 = scene.traverse_focus(&store, o1.target, FocusMove::Down, FocusTraverseFlags::NONE);
    assert_eq!(o2.target, Some(grid[1][1]));

    let o3 = scene.traverse_focus(&store, o2.target, FocusMove::Right, FocusTraverseFlags::NONE);
    assert_eq!(o3.target, Some(grid[1][2]));

    // Returning to row 0 recalls grid[0][1] via group LRU memory!
    let o4 = scene.traverse_focus(&store, o3.target, FocusMove::Up, FocusTraverseFlags::NONE);
    assert_eq!(o4.target, Some(grid[0][1]));

    // Wrap right from [1][2] -> [1][0] with wrapped=true; NO_WRAP suppresses wrap outside modals.
    let wrapped = scene.traverse_focus(&store, Some(grid[1][2]), FocusMove::Right, FocusTraverseFlags::NONE);
    assert_eq!(wrapped.target, Some(grid[1][0]));
    assert!(wrapped.wrapped);

    let no_wrap = scene.traverse_focus(
        &store,
        Some(grid[1][2]),
        FocusMove::Right,
        FocusTraverseFlags::NO_WRAP,
    );
    assert_eq!(no_wrap.target, None);
    assert!(!no_wrap.wrapped);

    // Tab (Next / Prev / First / Last) delegates cleanly to inner TabOrderPolicy!
    let tab_next = scene.traverse_focus(&store, Some(grid[0][2]), FocusMove::Next, FocusTraverseFlags::NONE);
    assert_eq!(tab_next.target, Some(grid[1][0]));
    let tab_last = scene.traverse_focus(&store, None, FocusMove::Last, FocusTraverseFlags::NONE);
    assert_eq!(tab_last.target, Some(grid[1][2]));
}

#[test]
fn spatial_policy_honors_modal_trap_and_prunes_on_commit() {
    let (mut store, mut scene, grid) = make_grid_scene();
    let mut policy = SpatialFocusPolicy::new();
    policy.set_override(
        grid[0][0],
        SpatialFocusOverrides::new()
            .with_group(SpatialFocusGroupId(1))
            .with_next(FocusDirection::Right, grid[1][2]),
    );
    scene.set_focus_traversal_policy(Box::new(policy));

    // Explicit override works outside modal.
    assert_eq!(
        scene
            .traverse_focus(&store, Some(grid[0][0]), FocusMove::Right, FocusTraverseFlags::NONE)
            .target,
        Some(grid[1][2])
    );

    // Mount an open modal with two buttons: spatial traversal MUST stay trapped in the modal.
    let mut changes = ChangeSet::default();
    let existing_root = store.children(NodeId::ROOT).to_vec();
    let (modal, m_left, m_right) = {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(240.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Row);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let m_left = tx.create();
        tx.edit::<Layout>(m_left)
            .width(Length::points(100.0))
            .height(Length::points(60.0));
        tx.edit::<Interaction>(m_left).focusable(true);
        let m_right = tx.create();
        tx.edit::<Layout>(m_right)
            .width(Length::points(100.0))
            .height(Length::points(60.0));
        tx.edit::<Interaction>(m_right).focusable(true);
        tx.set_children(modal, &[m_left, m_right]);
        let mut next_root = existing_root;
        next_root.push(modal);
        tx.set_children(NodeId::ROOT, &next_root);
        tx.commit_into(&mut changes);
        (modal, m_left, m_right)
    };
    scene.commit_frame(&store, &changes);

    let entered = scene.traverse_focus(&store, Some(grid[0][0]), FocusMove::Right, FocusTraverseFlags::NONE);
    assert!(entered.trapped);
    assert!(entered.target == Some(m_left) || entered.target == Some(m_right));

    let moved = scene.traverse_focus(&store, Some(m_left), FocusMove::Right, FocusTraverseFlags::NONE);
    assert_eq!(moved.target, Some(m_right));
    assert!(moved.trapped);

    // Remove the modal and commit so `on_scene_commit` prunes unmounted modal nodes.
    let kept: Vec<NodeId> = store
        .children(NodeId::ROOT)
        .iter()
        .copied()
        .filter(|&id| id != modal)
        .collect();
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &kept);
        tx.remove(modal);
        tx.commit_into(&mut changes);
    }
    scene.commit_frame(&store, &changes);

    let after = scene.traverse_focus(&store, Some(grid[0][0]), FocusMove::Down, FocusTraverseFlags::NONE);
    assert!(!after.trapped);
    assert_eq!(after.target, Some(grid[1][0]));
}

#[test]
fn spatial_policy_warm_traversal_is_zero_alloc() {
    let (store, mut scene, grid) = make_grid_scene();
    let mut policy = SpatialFocusPolicy::new().with_wrap_axis(true);
    for (r, row) in grid.iter().enumerate() {
        for &id in row {
            policy.set_group(id, Some(SpatialFocusGroupId(r as u32 + 1)));
        }
    }
    scene.set_focus_traversal_policy(Box::new(policy));

    // Warm up arena, slot maps, group memory, and scene scratch buffers.
    let dirs = [
        FocusMove::Right,
        FocusMove::Down,
        FocusMove::Left,
        FocusMove::Up,
        FocusMove::Next,
        FocusMove::Prev,
    ];
    let mut cur = Some(grid[0][0]);
    for i in 0..36 {
        cur = scene
            .traverse_focus(&store, cur, dirs[i % dirs.len()], FocusTraverseFlags::NONE)
            .target
            .or(cur);
    }

    let (moved, allocs) = count_allocs(|| {
        let mut c = cur;
        let mut count = 0usize;
        for i in 0..240 {
            let out = scene.traverse_focus(
                &store,
                c,
                dirs[i % dirs.len()],
                FocusTraverseFlags::NONE,
            );
            if let Some(next) = out.target {
                count += 1;
                c = Some(next);
            }
        }
        count
    });
    assert_eq!(moved, 240);
    assert_eq!(
        allocs, 0,
        "warm SpatialFocusPolicy::traverse must perform 0 heap allocations"
    );
}

#[test]
fn spatial_policy_multi_group_modal_allows_cross_group_navigation_while_trapped() {
    let (mut store, mut scene, grid) = make_grid_scene();
    let mut changes = ChangeSet::default();
    let existing_root = store.children(NodeId::ROOT).to_vec();
    let (m_top, m_bottom) = {
        let mut tx = store.tx();
        let modal = tx.create();
        tx.edit::<Layout>(modal)
            .width(Length::points(240.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let m_top = tx.create();
        tx.edit::<Layout>(m_top)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(m_top).focusable(true);
        let m_bottom = tx.create();
        tx.edit::<Layout>(m_bottom)
            .width(Length::points(200.0))
            .height(Length::points(80.0));
        tx.edit::<Interaction>(m_bottom).focusable(true);
        tx.set_children(modal, &[m_top, m_bottom]);
        let mut next_root = existing_root;
        next_root.push(modal);
        tx.set_children(NodeId::ROOT, &next_root);
        tx.commit_into(&mut changes);
        (m_top, m_bottom)
    };
    scene.commit_frame(&store, &changes);

    let mut policy = SpatialFocusPolicy::new();
    policy.set_group(m_top, Some(SpatialFocusGroupId(10)));
    policy.set_group(m_bottom, Some(SpatialFocusGroupId(20)));
    scene.set_focus_traversal_policy(Box::new(policy));

    // Must move across distinct groups inside the same modal without locking inside group 10.
    let down = scene.traverse_focus(&store, Some(m_top), FocusMove::Down, FocusTraverseFlags::NONE);
    assert_eq!(down.target, Some(m_bottom));
    assert!(down.trapped);

    let up = scene.traverse_focus(&store, Some(m_bottom), FocusMove::Up, FocusTraverseFlags::NONE);
    assert_eq!(up.target, Some(m_top));
    assert!(up.trapped);

    // Background nodes remain completely unreachable while modal is open.
    let from_bg = scene.traverse_focus(&store, Some(grid[0][0]), FocusMove::Down, FocusTraverseFlags::NONE);
    assert!(from_bg.trapped);
    assert!(from_bg.target == Some(m_top) || from_bg.target == Some(m_bottom));
}

#[test]
fn spatial_policy_uses_viewport_visual_rects_across_scroll_and_skips_degenerate_nodes() {
    register_core_tables();
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (scroller, items, zero_sized) = {
        let mut tx = store.tx();
        let scroller = tx.create();
        tx.edit::<Layout>(scroller)
            .width(Length::points(200.0))
            .height(Length::points(120.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(scroller).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(scroller);

        let mut items = Vec::new();
        for _ in 0..8 {
            let cell = tx.create();
            tx.edit::<Layout>(cell)
                .width(Length::points(180.0))
                .height(Length::points(60.0))
                .flex_shrink(0.0);
            tx.edit::<Interaction>(cell).focusable(true);
            items.push(cell);
        }
        // Degenerate 0x0 focusable must be skipped cleanly without breaking spatial search.
        let zero_sized = tx.create();
        tx.edit::<Layout>(zero_sized)
            .width(Length::points(0.0))
            .height(Length::points(0.0));
        tx.edit::<Interaction>(zero_sized).focusable(true);

        let mut children = items.clone();
        children.push(zero_sized);
        tx.set_children(scroller, &children);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        (scroller, items, zero_sized)
    };

    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width: 200.0,
        height: 120.0,
        scale_factor: 1.0,
    });
    scene.set_focus_traversal_policy(Box::new(SpatialFocusPolicy::new()));
    scene.commit_frame(&store, &changes);

    // Scroll down by 240px so items[4] (y=240..300) is now at viewport y=0..60.
    let (_, sy, _) = scene.set_scroll_offset_clamped(&store, scroller, 0.0, 240.0);
    assert!((sy - 240.0).abs() < 1.0);

    // With no current focus, `focus_initial()` picks the top-left *in-viewport* node (items[4]),
    // proving `visit_active_scope_focusables` supplies scrolled `visual_rect_of`, not raw layout!
    let initial = scene.traverse_focus(&store, None, FocusMove::Down, FocusTraverseFlags::NONE);
    assert_eq!(initial.target, Some(items[4]));
    assert_ne!(initial.target, Some(zero_sized));

    // Empty scene returns None without panicking.
    let empty_store = NodeStore::new();
    let mut empty_scene = LaidOutScene::new(TaffyStoreLayout::new());
    empty_scene.set_focus_traversal_policy(Box::new(SpatialFocusPolicy::new()));
    assert_eq!(
        empty_scene
            .traverse_focus(&empty_store, None, FocusMove::Down, FocusTraverseFlags::NONE)
            .target,
        None
    );
}
