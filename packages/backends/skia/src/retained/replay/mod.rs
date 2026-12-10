//! Skia `Canvas` replay sink over [`nativeview_compositor::replay_scene_into`].

pub(crate) mod scope_stack;
pub(crate) mod skia;

pub use nativeview_compositor::materialize_scene_display_list;
pub use nativeview_compositor::replay::{
    replay_scene_into, snap_world_rect, translate_rect, ReplaySink,
};
