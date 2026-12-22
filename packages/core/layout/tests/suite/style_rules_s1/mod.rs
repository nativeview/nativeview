//! Style IR v2 Slice S1 integration and regression suite for unified `StyleRules` + `NodeSelectors`.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{NodeId, NodeStore, Rgba};
use nativeview_tables::tables::Visual;

mod cascade;
mod layout;
mod regressions;

pub(super) fn vp(w: f32, h: f32) -> Viewport {
    Viewport {
        width: w,
        height: h,
        scale_factor: 1.0,
    }
}

pub(super) fn bg_of(scene: &LaidOutScene<TaffyStoreLayout>, store: &NodeStore, id: NodeId) -> Rgba {
    scene
        .style_cascade()
        .patched(store, id, Visual::BACKGROUND)
        .unwrap_or_else(|| store.row::<Visual>(id).background())
}
