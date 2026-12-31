//! Value-type layout/visual snapshots and visibility helpers over `NodeStore`.

use nativeview_abi::ColorRgba;
use nativeview_engine::snapshots::{LayoutSnapshot, VisualSnapshot};
use nativeview_tables::tables::{Layout as NvLayout, Typography, Visual};
use nativeview_store::{Length, NodeId, NodeStore};

/// Extracts a value-type [`LayoutSnapshot`] from `store` for `id`.
pub fn layout_snapshot_of(store: &NodeStore, id: NodeId) -> LayoutSnapshot {
    let Some(l) = store.try_row::<NvLayout>(id) else {
        return LayoutSnapshot::default();
    };
    let px = |len: Length| if len.is_points() { len.value() } else { 0.0 };
    LayoutSnapshot {
        width: l.width().to_dimension(),
        height: l.height().to_dimension(),
        min_width: l.min_width().to_dimension(),
        min_height: l.min_height().to_dimension(),
        max_width: l.max_width().to_dimension(),
        max_height: l.max_height().to_dimension(),
        flex_direction: l.flex_direction(),
        justify_content: l.justify_content(),
        align_items: l.align_items(),
        align_self: l.align_self(),
        flex_grow: l.flex_grow(),
        flex_shrink: l.flex_shrink(),
        gap: px(l.row_gap()).max(px(l.column_gap())),
        padding: nativeview_abi::EdgeInsets {
            top: px(l.padding_top()),
            right: px(l.padding_right()),
            bottom: px(l.padding_bottom()),
            left: px(l.padding_left()),
        },
        margin: nativeview_abi::EdgeInsets {
            top: px(l.margin_top()),
            right: px(l.margin_right()),
            bottom: px(l.margin_bottom()),
            left: px(l.margin_left()),
        },
    }
}

/// Extracts a value-type [`VisualSnapshot`] from `store` for `id`, resolving any bound
/// store-native [`nativeview_store::SemanticColorBindings`] against `id`'s nearest active
/// [`nativeview_store::TokenPalette`] with zero heap allocations.
pub fn visual_snapshot_of(store: &NodeStore, id: NodeId) -> VisualSnapshot {
    let mut snap = VisualSnapshot::default();
    let live = store.is_live(id);
    if live {
        let v = store.row::<Visual>(id);
        snap.background = ColorRgba::from(v.background());
        snap.border_color = ColorRgba::from(v.border_color());
        snap.border_width = v.border_width();
        snap.border_radius = v.border_radius();
        snap.corner_curve = v.corner_curve();
        snap.corner_shape = v.corner_shape();
        snap.border_style = v.border_style();
        snap.outline_style = v.outline_style();
        snap.corners_logical = v.corners_logical();
        snap.corner_radius_mode = v.corner_radius_mode();
        snap.border_corner_join = v.border_corner_join();
        snap.color_scheme = v.color_scheme();
        snap.outline_color = ColorRgba::from(v.outline_color());
        snap.outline_width = v.outline_width();
        snap.outline_offset = v.outline_offset();
        snap.opacity = v.opacity();
        snap.mix_blend_mode = v.mix_blend_mode();
        snap.z_index = v.z_index().map(nativeview_abi::ZIndex);
    }
    if let Some(t) = store.try_row::<Typography>(id) {
        snap.text_color = ColorRgba::from(t.color());
        snap.font_size = t.font_size();
    }
    if live
        && let Some(bindings) = store.semantic_color_bindings(id)
        && let Some(palette) = store.resolve_node_palette(id)
    {
        if let Some(bg) = bindings.background.resolve(&palette.colors) {
            snap.background = bg;
        }
        if let Some(bc) = bindings.border_color.resolve(&palette.colors) {
            snap.border_color = bc;
        }
        if let Some(oc) = bindings.outline_color.resolve(&palette.colors) {
            snap.outline_color = oc;
        }
        if let Some(tc) = bindings.text_color.resolve(&palette.colors) {
            snap.text_color = tc;
        }
    }
    snap
}
