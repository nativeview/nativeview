//! Data types and reactive signal container for Elements tree structural editing.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use nativeview_engine::devtools::{ComponentCatalogEntry, SourcePlace, SourcePlacement};
use nativeview_reactive::LocalSignal;
use nativeview_view::FrameJobHandle;

/// Category filter tabs in the searchable Insert picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InsertCategory {
    /// Every insertable item (primitives, project components, and UI library components).
    #[default]
    All,
    /// Built-in `view!` primitives (`Node`, `LeafNode`, `Text`).
    Primitives,
    /// Project `#[component]` items defined in watched app files.
    Project,
    /// `nativeview-ui` library components.
    Library,
}

impl InsertCategory {
    /// Returns whether a [`ComponentCatalogEntry::source`] tag belongs to this category.
    pub fn matches_source(self, source: &str) -> bool {
        match self {
            Self::All => true,
            Self::Primitives => source == "primitive",
            Self::Project => source == "project",
            Self::Library => source == "library",
        }
    }
}

/// Active state of the inline searchable component Insert picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertPickerState {
    /// Target anchor element in the app source.
    pub target_place: SourcePlace,
    /// Where to insert relative to `target_place`.
    pub placement: SourcePlacement,
    /// Live search query text.
    pub query: String,
    /// Active category filter chip.
    pub category: InsertCategory,
    /// Keyboard-highlighted row index within the filtered catalog.
    pub highlighted: usize,
    /// Generation counter bumping the controlled search `Input` and autofocus request.
    pub generation: u32,
}

/// Active state of the inline Extract Component form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractFormState {
    /// Subtree root element in the app source.
    pub target_place: SourcePlace,
    /// Current PascalCase component name draft.
    pub draft: String,
    /// Inline client-side validation or compiler error message.
    pub error: Option<String>,
    /// `true` while the Tier-2 extract build is in flight.
    pub submitting: bool,
    /// Generation counter bumping the controlled name `Input` and autofocus request.
    pub generation: u32,
}

/// Active state of the Elements tree row context menu.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeContextMenuState {
    /// Right-clicked `NodeId` raw value.
    pub node_id: u32,
    /// Element definition/origin `SourcePlace` when available.
    pub place: Option<SourcePlace>,
    /// Component call-site `SourcePlace` when this row starts a component boundary.
    pub used_place: Option<SourcePlace>,
    /// Anchor X coordinate in DevTools root surface space (logical px).
    pub x: f32,
    /// Anchor Y coordinate in DevTools root surface space (logical px).
    pub y: f32,
}

/// Validated drop destination for an active Elements tree drag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropTarget {
    /// Hovered target `NodeId` raw value.
    pub node_id: u32,
    /// Hovered target's editable [`SourcePlace`].
    pub place: SourcePlace,
    /// Placement relative to `place` (`Before`, `InsideLast`, or `After`).
    pub placement: SourcePlacement,
}

/// Validation outcome for a pointer-drag hover target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropValidity {
    /// Target accepts the dragged element at `placement`.
    Valid(DropTarget),
    /// Target cannot accept the dragged element; displays muted prohibition feedback.
    Invalid {
        /// Hovered target `NodeId` raw value.
        node_id: u32,
        /// Human-readable reason shown near the drag ghost.
        reason: String,
    },
}

/// Hover-to-auto-expand timer state for collapsed container rows during drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoverExpandState {
    /// Collapsed container `NodeId` currently hovered with `InsideLast`.
    pub node_id: u32,
    /// Monotonic timestamp (ms) when hovering this collapsed container began.
    pub started_ms: u64,
    /// `true` once auto-expand has already fired for this hover dwell.
    pub expanded: bool,
}

/// Pointer drag-to-reorder & reparent state in the Elements tree.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeDragState {
    /// Dragged `NodeId` raw value.
    pub source_id: u32,
    /// Dragged element's editable [`SourcePlace`].
    pub source_place: SourcePlace,
    /// Short chip label shown on the floating drag ghost (e.g. `<nv.visual>` or `Card`).
    pub source_label: String,
    /// Pointer-down start X coordinate.
    pub start_x: f32,
    /// Pointer-down start Y coordinate.
    pub start_y: f32,
    /// Current pointer X coordinate.
    pub pointer_x: f32,
    /// Current pointer Y coordinate.
    pub pointer_y: f32,
    /// `true` once a real pressed-button mask (`buttons != 0`) was observed during this drag.
    pub saw_pressed_buttons: bool,
    /// `true` once pointer movement exceeded [`crate::structure::DRAG_THRESHOLD_PX`].
    pub active: bool,
    /// Current validated drop target or prohibition reason.
    pub drop: Option<DropValidity>,
    /// Hover dwell timer for auto-expanding collapsed containers.
    pub hover_expand: Option<HoverExpandState>,
}

/// Pending post-edit selection target retained across async hot-patch refresh ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingFocus {
    pub(crate) place: Option<SourcePlace>,
    pub(crate) pre_edit_ids: Option<BTreeSet<u32>>,
    pub(crate) target_parent_id: Option<u32>,
    pub(crate) remaining_refreshes: u8,
}

/// Structural editing UI signals embedded inside [`crate::source::edit::SourceEditing`].
#[derive(Clone, Copy)]
pub(crate) struct StructureUiState {
    pub(crate) catalog: LocalSignal<Vec<ComponentCatalogEntry>>,
    pub(crate) catalog_loading: LocalSignal<bool>,
    pub(crate) catalog_error: LocalSignal<Option<String>>,
    pub(crate) insert_picker: LocalSignal<Option<InsertPickerState>>,
    pub(crate) extract_form: LocalSignal<Option<ExtractFormState>>,
    pub(crate) context_menu: LocalSignal<Option<TreeContextMenuState>>,
    pub(crate) drag: LocalSignal<Option<TreeDragState>>,
    pub(crate) pending_focus: LocalSignal<Option<PendingFocus>>,
    pub(crate) verifying: LocalSignal<bool>,
    pub(crate) rollback_banner: LocalSignal<Option<String>>,
    /// Per-row pre-scroll `(top_y, height)` in logical px.
    pub(crate) row_rects: LocalSignal<BTreeMap<u32, (f32, f32)>>,
    pub(crate) tree_scroll_top: LocalSignal<f32>,
    pub(crate) pane_width: LocalSignal<f32>,
    pub(crate) pane_height: LocalSignal<f32>,
    pub(crate) root_size: LocalSignal<(f32, f32)>,
    pub(crate) picker_gen: LocalSignal<u32>,
    pub(crate) extract_gen: LocalSignal<u32>,
    pub(crate) suppress_next_press: LocalSignal<bool>,
    pub(crate) hover_expand_job: LocalSignal<Option<Rc<FrameJobHandle>>>,
    pub(crate) dev_status_job: LocalSignal<Option<Rc<FrameJobHandle>>>,
}

impl StructureUiState {
    pub(crate) fn new() -> Self {
        Self {
            catalog: LocalSignal::new(Vec::new()),
            catalog_loading: LocalSignal::new(false),
            catalog_error: LocalSignal::new(None),
            insert_picker: LocalSignal::new(None),
            extract_form: LocalSignal::new(None),
            context_menu: LocalSignal::new(None),
            drag: LocalSignal::new(None),
            pending_focus: LocalSignal::new(None),
            verifying: LocalSignal::new(false),
            rollback_banner: LocalSignal::new(None),
            row_rects: LocalSignal::new(BTreeMap::new()),
            tree_scroll_top: LocalSignal::new(0.0),
            pane_width: LocalSignal::new(0.0),
            pane_height: LocalSignal::new(0.0),
            root_size: LocalSignal::new((0.0, 0.0)),
            picker_gen: LocalSignal::new(0),
            extract_gen: LocalSignal::new(0),
            suppress_next_press: LocalSignal::new(false),
            hover_expand_job: LocalSignal::new(None),
            dev_status_job: LocalSignal::new(None),
        }
    }
}
