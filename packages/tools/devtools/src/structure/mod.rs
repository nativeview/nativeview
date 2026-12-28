//! Structural `view!` editing UX for the DevTools Elements tree pane.
//!
//! Provides pointer drag-to-reorder/reparent, a compact action strip, right-click context menu,
//! searchable component insert picker, inline extract-component form, global undo/redo wiring,
//! scoped keyboard shortcuts, and automatic post-edit focus tracking.

pub(crate) mod actions;
pub(crate) mod context_menu;
pub(crate) mod dev_status;
pub(crate) mod drag;
pub(crate) mod drag_view;
pub(crate) mod extract_form;
pub(crate) mod insert_picker;
pub(crate) mod matching;
pub(crate) mod shortcuts;
pub(crate) mod state;
pub(crate) mod types;

pub use context_menu::clamp_menu_position;
pub use drag::{
    DRAG_THRESHOLD_PX, HOVER_EXPAND_DELAY_MS, RowDragFeedback, can_accept_children,
    compute_drop_zone, compute_drop_zone_norm, exceeds_drag_threshold, is_descendant_of,
    update_hover_expand, validate_drop_target,
};
pub use matching::{
    can_unwrap_node, default_insert_args, effective_place_pos, filter_catalog_entries,
    find_newly_inserted_node, find_node_for_place, is_editable_source_place,
    is_valid_component_name, same_source_file, sibling_move_target, structural_place_of,
};
pub use types::{
    DropTarget, DropValidity, ExtractFormState, HoverExpandState, InsertCategory,
    InsertPickerState, TreeContextMenuState, TreeDragState,
};
