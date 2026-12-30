//! Headless cross-container drag-and-drop & sortable coordinator (`nativeview_primitives::dnd`).
//!
//! Composes over `OverlayLayer::Hint`, `nativeview-motion` (`ProjectionEngine`),
//! `nativeview-physics` (`VelocityTracker`), `nativeview-gestures` (`PanConfig`, `GestureSpec`),
//! and a surface-shared `ViewFrameTick` + `InputInterceptor` hub with zero visual opinions and
//! zero steady-state allocations during drag.

pub mod activation;
mod attach;
pub mod auto_scroll;
pub mod collision;
pub mod coordinator;
pub mod engine;
pub mod geometry;
pub mod hover_expand;
pub mod keyboard;
mod navigation;
mod projection_bridge;
mod registry;
mod settlement;
pub mod sortable;
mod surface_hub;
pub mod types;

pub use activation::{
    ActivationDecision, ActivationPhase, DEFAULT_POINTER_ACTIVATION_DISTANCE_PX,
    DEFAULT_TOUCH_LONG_PRESS_MS, DEFAULT_TOUCH_MOVE_TOLERANCE_PX, PointerActivationConfig,
    PointerActivator, dnd_gesture_spec, dnd_touch_gesture,
};
pub use attach::{Draggable, Droppable};
pub use auto_scroll::{
    AutoScrollConfig, DEFAULT_AUTO_SCROLL_EDGE_PX, DEFAULT_AUTO_SCROLL_EXPONENT,
    DEFAULT_AUTO_SCROLL_MAX_SPEED, ScrollContainerState, ScrollStep, compute_auto_scroll_velocity,
    compute_nested_auto_scroll,
};
pub use collision::{
    CollisionAlgorithm, CollisionDetector, CollisionHit, CollisionTarget, detect_collision,
    resolve_drop_position,
};
pub use coordinator::{
    DragDropCoordinator, provide_dnd_coordinator, try_use_dnd_coordinator, use_dnd_coordinator,
};
pub use engine::DragDropEngine;
pub use geometry::{
    DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropPosition, DropZoneConfig,
};
pub use hover_expand::{DEFAULT_HOVER_EXPAND_DELAY_MS, HoverExpandState};
pub use keyboard::{
    DefaultDndAnnouncements, DndAnnouncementKind, DndAnnouncements, DndKeyCommand, parse_dnd_key,
};
pub use sortable::{
    Container, DndContainerContext, Handle, Sortable, SortableItemContext,
    use_dnd_container_context, use_sortable_item,
};
pub use types::{
    ContainerDescriptor, DEFAULT_DROP_FADE_MS, DEFAULT_LIFT_SCALE, DEFAULT_MAX_TILT_DEG, DndEvent,
    DndTickOutcome, DragDropConfig, DragInputMode, DragOverlayPose, DropAnimationKind,
    ItemDescriptor, reorder_vec, resolve_insertion_index, transfer_item,
};

use std::borrow::Cow;

use nativeview_interop::traits::{ReducedMotion, use_trait};
use nativeview_reactive::{Callback, create_effect, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaLive, AriaRole, Interaction, Overlay as OverlayTable, OverlayFlags, OverlayLayer,
    PointerEvents,
};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ChildrenFn, ModifierList, Node, OptProp, OptTextProp, Prop,
    Show, Text, View, component, table_effect, use_style_env,
};

#[inline]
fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
    }
}

/// Root provider for headless cross-container drag-and-drop (`dnd::Root`).
///
/// Supplies [`DragDropCoordinator`] via context, registers it on the surface-shared
/// `ViewFrameTick` + `InputInterceptor` hub (multi-provider and remount safe, capturing surface
/// pointer move/up/cancel, Escape cancel, and trailing-click suppression), and mounts an
/// assertive ARIA live region for structured screen-reader announcements.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    /// Optional external [`DragDropCoordinator`] (creates an internal coordinator when omitted).
    #[prop(optional, strip_option)]
    coordinator: Option<DragDropCoordinator>,
    /// Coordinator configuration (applied when owning the coordinator).
    #[prop(default)]
    config: Prop<DragDropConfig>,
    /// Lifecycle callback invoked for `DragStart`, `DragOver`, `HoverExpand`, `DragEnd`, and
    /// `DragCancel` (honored for both internal and external coordinators).
    #[prop(optional, strip_option, into)]
    on_event: Option<Callback<DndEvent>>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let config_copy = config.into_copy();
    let nv_copy = nv_style.into_copy();
    let owns_coord = coordinator.is_none();

    let coord = match coordinator {
        Some(ext) => {
            if on_event.is_some() {
                ext.set_provider_on_event(on_event);
            }
            ext
        }
        None => {
            let mut init = untrack(|| config_copy.get());
            init.reduced_motion = init.reduced_motion || use_trait::<ReducedMotion>();
            DragDropCoordinator::new(init, on_event)
        }
    };
    provide_dnd_coordinator(coord);

    if owns_coord {
        create_effect(move || {
            let mut next = config_copy.get();
            next.reduced_motion = next.reduced_motion || use_trait::<ReducedMotion>();
            coord.set_config(next);
        });
    } else {
        create_effect(move || {
            coord.set_reduced_motion(use_trait::<ReducedMotion>());
        });
    }

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(coord.mount_driver_modifier()));
    mods.extend_list(with);

    let live_region = Node::new()
        .data_slot("dnd-live-region")
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Assertive),
        )
        .style(
            TypedStyle::new()
                .position_absolute()
                .width_px(1.0)
                .height_px(1.0)
                .opacity(0.0)
                .pointer_events_none(),
        )
        .child(Text(move || coord.live_announcement()));

    let mut root = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "dnd-root"))
        .class(class)
        .with(mods)
        .child(children)
        .child(live_region);

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        root = root.style(move || nv_copy.get().unwrap_or_default());
    }
    root
}

/// Unstyled top-layer floating drag preview (`dnd::Overlay`).
///
/// Hoists into [`OverlayLayer::Hint`] with `OverlayFlags::MANUAL` and `PointerEvents::None` so
/// pointer events pass through cleanly to drop targets underneath while tracking the active item
/// 1:1 and playing spring fly-back or fade drop settlement. `class` and `nv_style` are the look of the preview.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Overlay(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    /// Whether the preview makes room for a target that it would cover, as a name that is smaller than what people
    /// drop on it: it is small then, and below the pointer.
    #[prop(default)]
    is_aside: Prop<bool>,
    children: ChildrenFn,
) -> impl View {
    let coord = try_use_dnd_coordinator();
    let test_id_copy = test_id.into_copy();
    let data_slot_copy = data_slot.into_copy();
    let nv_copy = nv_style.into_copy();
    let class_copy = class.into_copy();
    let is_aside = is_aside.into_copy();
    let pose = move || coord.map_or_else(DragOverlayPose::default, |c| c.overlay_pose());

    Show::new(
        Prop::Derived(Box::new(move || {
            coord.is_some_and(|c| c.overlay_pose().visible)
        })),
        move || {
            let children = children.clone();
            let mut mods = ModifierList::new();
            mods.push(AnyModifier::new(table_effect(
                Prop::Derived(Box::new(move || {
                    coord.is_some_and(|c| c.overlay_pose().visible)
                })),
                |tx, node, &open| {
                    let flags = if open {
                        OverlayFlags::OPEN | OverlayFlags::MANUAL
                    } else {
                        OverlayFlags::MANUAL
                    };
                    tx.edit::<OverlayTable>(node)
                        .layer(OverlayLayer::Hint)
                        .options(flags);
                    tx.edit::<Interaction>(node)
                        .pointer_events(Some(PointerEvents::None));
                },
            )));

            Node::new()
                .test_id(test_id_copy)
                .data_slot(OptTextProp::Derived(Box::new(move || {
                    Some(data_slot_copy.get().unwrap_or(Cow::Borrowed("dnd-overlay")))
                })))
                .aria(AriaProps::new().hidden(true))
                .style(move || {
                    let pose = pose();
                    // A pose is a place on the surface, and that can be anywhere in a page.
                    let mut st = TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_top_px(0.0)
                        .translate(pose.rect.x, pose.rect.y)
                        .scale(pose.scale)
                        .rotate(pose.tilt_deg)
                        .opacity(pose.opacity)
                        .pointer_events_none();
                    if pose.rect.width > 0.0 {
                        st = st.width_px(pose.rect.width);
                    }
                    if pose.rect.height > 0.0 {
                        st = st.height_px(pose.rect.height);
                    }
                    st
                })
                .with(mods)
                .child(
                    // The place follows the pointer at once. Only what the preview does in it takes time.
                    Node::new()
                        .class(move || class_copy.get())
                        .style(move || {
                            let (x, y, scale) =
                                if is_aside.get() { untrack(pose).aside() } else { (0.0, 0.0, 1.0) };
                            let mut st = TypedStyle::new()
                                .width_pct(100.0)
                                .height_pct(100.0)
                                .transform_origin(0.0, 0.0)
                                .translate(x, y)
                                .scale(scale);
                            if !use_style_env().reduced_motion {
                                st = st.transition_transform().duration_ms(160);
                            }
                            st.merge_opt(nv_copy.get().as_ref())
                        })
                        .child(children.call()),
                )
        },
    )
}

/// Unstyled reactive drop indicator (`dnd::DropIndicator`) visible only when `(container_id,
/// item_id, position)` matches the coordinator's active drop target.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DropIndicator(
    /// Target container identifier.
    #[prop(into)]
    container_id: String,
    /// Optional target item identifier (`None` matches empty-container drops).
    #[prop(optional, strip_option, into)]
    item_id: Option<String>,
    /// Directional drop zone to match (`Before`, `On`, or `After`).
    #[prop(default = DropPosition::Before)]
    position: DropPosition,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
) -> impl View {
    let cid = DndContainerId::of(&container_id);
    let iid = item_id.as_deref().map(DndItemId::of);
    let coord = try_use_dnd_coordinator();
    let test_id_copy = test_id.into_copy();
    let data_slot_copy = data_slot.into_copy();
    let nv_copy = nv_style.into_copy();
    let class_copy = class.into_copy();

    Show::new(
        Prop::Derived(Box::new(move || {
            coord.is_some_and(|c| c.drop_position_for(cid, iid) == Some(position))
        })),
        move || {
            let mut node = Node::new()
                .test_id(test_id_copy)
                .data_slot(OptTextProp::Derived(Box::new(move || {
                    Some(
                        data_slot_copy
                            .get()
                            .unwrap_or(Cow::Borrowed("dnd-drop-indicator")),
                    )
                })))
                .aria(AriaProps::new().hidden(true))
                .class(move || class_copy.get());
            if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
                node = node.style(move || nv_copy.get().unwrap_or_default());
            }
            node
        },
    )
}
