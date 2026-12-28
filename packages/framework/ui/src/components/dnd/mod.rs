//! Themed cross-container drag-and-drop & sortable UI components (`DndProvider`, `DragOverlay`,
//! `DropLine`, `DroppableContainer`, `SortableList`, `SortableItem`, `DragHandle`).
//!
//! Every component composes directly over `nativeview_primitives::dnd` with zero private UI
//! imports (`[INV:ui-components-public-imports]`).

pub mod drop_line;
pub mod overlay;
pub mod sortable;

pub use drop_line::DropLine;
pub use nativeview_primitives::dnd::{
    ActivationDecision, ActivationPhase, AutoScrollConfig, CollisionAlgorithm, CollisionDetector,
    CollisionHit, CollisionTarget, ContainerDescriptor, DEFAULT_AUTO_SCROLL_EDGE_PX,
    DEFAULT_AUTO_SCROLL_EXPONENT, DEFAULT_AUTO_SCROLL_MAX_SPEED, DEFAULT_DROP_FADE_MS,
    DEFAULT_HOVER_EXPAND_DELAY_MS, DEFAULT_LIFT_SCALE, DEFAULT_MAX_TILT_DEG,
    DEFAULT_POINTER_ACTIVATION_DISTANCE_PX, DEFAULT_TOUCH_LONG_PRESS_MS,
    DEFAULT_TOUCH_MOVE_TOLERANCE_PX, DefaultDndAnnouncements, DndAnnouncementKind,
    DndAnnouncements, DndAxis, DndContainerId, DndEvent, DndItemId, DndKeyCommand, DndPoint,
    DndRect, DndTickOutcome, DragDropConfig, DragDropCoordinator, DragDropEngine, DragInputMode,
    DragOverlayPose, DropAnimationKind, DropPosition, DropZoneConfig, HoverExpandState,
    ItemDescriptor, PointerActivationConfig, PointerActivator, ScrollContainerState, ScrollStep,
    SortableItemContext, compute_auto_scroll_velocity, compute_nested_auto_scroll,
    detect_collision, dnd_gesture_spec, parse_dnd_key, provide_dnd_coordinator, reorder_vec,
    resolve_drop_position, resolve_insertion_index, transfer_item, try_use_dnd_coordinator,
    use_dnd_coordinator, use_sortable_item,
};
pub use overlay::DragOverlay;
pub use sortable::{DragHandle, DroppableContainer, SortableItem, SortableList};

use nativeview_reactive::Callback;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_view::{AnyView, ModifierList, OptProp, OptTextProp, Prop, View, component};

/// Themed drag-and-drop root provider composing `nativeview_primitives::dnd::Root`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DndProvider(
    /// Optional external [`DragDropCoordinator`].
    #[prop(optional, strip_option)]
    coordinator: Option<DragDropCoordinator>,
    /// Coordinator configuration (collision detector, activation distance, touch long-press,
    /// hover-expand delay, auto-scroll, drop animation).
    #[prop(default)]
    config: Prop<DragDropConfig>,
    /// Lifecycle callback invoked for `DragStart`, `DragOver`, `HoverExpand`, `DragEnd`, and
    /// `DragCancel`.
    #[prop(optional, strip_option, into)]
    on_event: Option<Callback<DndEvent>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let mut b = nativeview_primitives::dnd::Root::builder()
        .config(config)
        .test_id(test_id)
        .data_slot("ui-dnd-provider")
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(children);
    if let Some(coord) = coordinator {
        b = b.coordinator(coord);
    }
    if let Some(cb) = on_event {
        b = b.on_event(cb);
    }
    b.build()
}
