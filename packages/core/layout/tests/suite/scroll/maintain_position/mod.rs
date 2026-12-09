//! Comprehensive unit, edge-case, and zero-alloc tests for `ScrollView`
//! `maintainVisibleContentPosition` (RN #29466, #35049, #55545, #58187, #58912, #60263).

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, MaintainVisibleContentPosition, OverflowAnchor,
    Position, Scroll, ScrollAxes, register_core_tables,
};
use nativeview_test_support::count_allocs;

fn make_scene(width: f32, height: f32) -> LaidOutScene<TaffyStoreLayout> {
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport {
        width,
        height,
        scale_factor: 1.0,
    });
    scene
}

fn visual_pos(scene: &LaidOutScene<TaffyStoreLayout>, scroller: NodeId, item: NodeId) -> (f32, f32) {
    let sr = scene.layout_of(scroller).expect("scroller layout");
    let ir = scene.layout_of(item).expect("item layout");
    let (sx, sy) = scene.scroll_offset(scroller);
    ((ir.x - sr.x) - sx, (ir.y - sr.y) - sy)
}


mod alloc_and_topologies;
mod prepend_and_resize;
