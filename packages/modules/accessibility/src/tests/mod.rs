use std::borrow::Cow;
use std::collections::HashMap;

use accesskit::{
    Action, ActionData, ActionRequest, Affine, AutoComplete, HasPopup, Invalid, Live, Orientation,
    Point, Rect, Role, ScrollUnit, TextPosition, TextSelection, Toggled, TreeId,
};
use nativeview_abi::InteractionEvent;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{
    Accessibility, AriaAutoComplete, AriaCurrent, AriaHasPopup, AriaLive, AriaOrientation,
    AriaRelations, AriaRole, AriaTriState, DebugId, Display, Interaction, Layout, Position, Scroll,
    ScrollAxes, TextContent, Transform, Visual,
};
use nativeview_text_input::{InputKind, TextInput};

use crate::{
    aria_role_to_accesskit, byte_offset_to_char_index, char_index_to_byte_offset,
    encode_store_node_id, encode_text_run_id, A11yAction, A11yGeometryProvider,
    AccessKitTreeBridge, ResolvedA11yAction, StoreEpoch,
};

#[derive(Default)]
struct MapGeo {
    scale: f32,
    rects: HashMap<NodeId, LayoutRect>,
    scroll_offsets: HashMap<NodeId, (f32, f32)>,
    scroll_contents: HashMap<NodeId, (f32, f32)>,
    sticky_deltas: HashMap<NodeId, (f32, f32)>,
    focused: Option<NodeId>,
    values: HashMap<NodeId, String>,
    selections: HashMap<NodeId, (usize, usize)>,
    display_none: HashMap<NodeId, bool>,
    display_contents: HashMap<NodeId, bool>,
}

impl MapGeo {
    fn new(scale: f32) -> Self {
        Self {
            scale,
            ..Default::default()
        }
    }
}

impl A11yGeometryProvider for MapGeo {
    fn scale_factor(&self) -> f32 {
        self.scale
    }
    fn layout_rect(&self, id: NodeId) -> Option<LayoutRect> {
        self.rects.get(&id).copied()
    }
    fn scroll_offset(&self, id: NodeId) -> (f32, f32) {
        self.scroll_offsets.get(&id).copied().unwrap_or((0.0, 0.0))
    }
    fn scroll_content_size(&self, id: NodeId) -> Option<(f32, f32)> {
        self.scroll_contents.get(&id).copied()
    }
    fn sticky_delta(&self, id: NodeId) -> (f32, f32) {
        self.sticky_deltas.get(&id).copied().unwrap_or((0.0, 0.0))
    }
    fn focused_node(&self) -> Option<NodeId> {
        self.focused
    }
    fn text_input_value(&self, id: NodeId) -> Option<Cow<'_, str>> {
        self.values.get(&id).map(|s| Cow::Borrowed(s.as_str()))
    }
    fn text_selection_bytes(&self, id: NodeId) -> Option<(usize, usize)> {
        self.selections.get(&id).copied()
    }
    fn is_display_none(&self, store: &NodeStore, id: NodeId) -> bool {
        self.display_none
            .get(&id)
            .copied()
            .unwrap_or_else(|| nativeview_tables::tables::is_node_display_none(store, id))
    }
    fn is_display_contents(&self, store: &NodeStore, id: NodeId) -> bool {
        self.display_contents
            .get(&id)
            .copied()
            .unwrap_or_else(|| nativeview_tables::tables::is_display_contents(store, id))
    }
}


mod dirty_and_display;
mod lists;
mod incremental_and_actions;
mod roles_and_tree;
