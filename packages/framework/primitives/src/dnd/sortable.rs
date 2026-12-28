//! Headless compound DnD container, sortable item, and drag-handle primitives
//! (`dnd::{Container, Sortable, Handle, use_sortable_item, use_dnd_container_context}`).

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_gestures::NodeGestureExt;
use nativeview_reactive::{
    CopyProp, create_effect, on_cleanup, provide_context, try_use_context, untrack,
};
use nativeview_store::NodeId;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaOrientation, AriaRole, Interaction, ScrollAxes, TouchAction};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, Modifier, ModifierList, MountCx, Node, OptProp, OptTextProp,
    Prop, TextProp, TypedEventModifier, View, component, table_effect, use_node_ref,
};

use super::activation::dnd_touch_gesture;
use super::auto_scroll::ScrollContainerState;
use super::coordinator::try_use_dnd_coordinator;
use super::geometry::{DndAxis, DndContainerId, DndItemId, DndPoint, DndRect, DropZoneConfig};
use super::types::{ContainerDescriptor, ItemDescriptor};

/// Reactive context provided by [`Container`] to descendant items and drop indicators.
#[derive(Clone, Copy)]
pub struct DndContainerContext {
    /// Identifier of the enclosing container.
    pub id: DndContainerId,
    /// Layout axis of the enclosing container.
    pub axis: CopyProp<DndAxis>,
    /// Optional explicit text direction (`Ltr` / `Rtl`) of the enclosing container.
    pub direction: CopyProp<Option<LayoutDirection>>,
    /// Nesting depth of this container (`0` = outermost).
    pub depth: u16,
}

/// Reads the enclosing [`DndContainerContext`], if inside a [`Container`].
#[inline]
pub fn use_dnd_container_context() -> Option<DndContainerContext> {
    try_use_context::<DndContainerContext>()
}

/// Reactive context provided by [`Sortable`] to descendant [`Handle`] nodes.
#[derive(Clone, Copy)]
pub struct SortableItemContext {
    /// Identifier of the owning sortable item.
    pub item_id: DndItemId,
    /// Identifier of the owning container.
    pub container_id: DndContainerId,
    /// Whether this item is currently disabled.
    pub disabled: CopyProp<bool>,
}

/// Reads the enclosing [`SortableItemContext`], if inside a [`Sortable`].
#[inline]
pub fn use_sortable_item() -> Option<SortableItemContext> {
    try_use_context::<SortableItemContext>()
}

#[inline]
fn event_now_ms(ts_us: u64) -> u64 {
    ts_us / 1_000
}

#[inline]
fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
    }
}

/// Passively subscribes a pointer-capture owner (`Sortable` or `Handle`) to move, up, cancel,
/// and capture-loss events independently of `nativeview-gestures` so Web and native backends
/// always route captured events into `DndSurfaceDriver` without installing dummy callbacks.
struct PointerCaptureSubscriptions;

impl Modifier for PointerCaptureSubscriptions {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        for event in [
            InteractionEvent::PointerMove,
            InteractionEvent::PointerUp,
            InteractionEvent::PointerCancel,
            InteractionEvent::LostPointerCapture,
        ] {
            cx.subscribe_event_passive::<Interaction>(node, event, false);
        }
    }
}

/// Headless droppable / sortable container (`dnd::Container`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Container(
    /// Stable container identifier (hashed via `Key64::of`).
    #[prop(into)]
    container_id: String,
    /// Accessible container name used in ARIA live-region announcements (e.g. `"To Do"`).
    #[prop(default)]
    label: OptTextProp,
    /// Layout sorting axis (`Vertical`, `Horizontal`, or `Grid`).
    #[prop(default)]
    axis: Prop<DndAxis>,
    /// Optional explicit text direction (`Ltr` / `Rtl`).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Accepted item group bitmask (defaults to `u64::MAX`, accepting all groups).
    #[prop(default = u64::MAX)]
    accept_groups: Prop<u64>,
    /// Disables dropping into this container.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Marks this container as collapsible so hovering it triggers `DndEvent::HoverExpand`.
    #[prop(default = false)]
    collapsible: Prop<bool>,
    /// Directional drop zone policy for container-surface drops.
    #[prop(default = DropZoneConfig::CONTAINER_ONLY)]
    zone: Prop<DropZoneConfig>,
    /// Enables edge auto-scroll tracking on this container (`ScrollAxes` inferred from `axis`).
    #[prop(default = false)]
    scrollable: bool,
    /// Nesting depth for nested scroll container chaining (`0` = outermost).
    #[prop(default = 0u16)]
    scroll_depth: u16,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let cid = DndContainerId::of(&container_id);
    let label_copy = label.into_copy();
    let axis_copy = axis.into_copy();
    let dir_copy = direction.into_copy();
    let accept_copy = accept_groups.into_copy();
    let dis_copy = disabled.into_copy();
    let coll_copy = collapsible.into_copy();
    let zone_copy = zone.into_copy();
    let nv_copy = nv_style.into_copy();
    let node_ref = use_node_ref();

    let parent_ctx = use_dnd_container_context();
    let parent_cid = parent_ctx.map(|parent| parent.id);
    let effective_depth = if scroll_depth > 0 {
        scroll_depth
    } else {
        parent_ctx.map_or(0, |parent| parent.depth.saturating_add(1))
    };

    provide_context(DndContainerContext {
        id: cid,
        axis: axis_copy,
        direction: dir_copy,
        depth: effective_depth,
    });

    if let Some(coord) = try_use_dnd_coordinator() {
        create_effect(move || {
            let ax = axis_copy.get();
            let rtl = dir_copy.get() == Some(LayoutDirection::Rtl);
            let lbl = label_copy.get().map(Cow::into_owned).unwrap_or_default();
            let nid = node_ref.get().unwrap_or(nativeview_store::NodeId::NULL);
            let scroll = scrollable.then(|| {
                let (allow_x, allow_y) = match ax {
                    DndAxis::Vertical => ScrollAxes::Vertical.allow(),
                    DndAxis::Horizontal => ScrollAxes::Horizontal.allow(),
                    DndAxis::Grid => ScrollAxes::Both.allow(),
                };
                ScrollContainerState {
                    container_id: cid,
                    node_id: nid,
                    viewport_rect: DndRect::ZERO,
                    scroll_x: 0.0,
                    scroll_y: 0.0,
                    content_width: 0.0,
                    content_height: 0.0,
                    allow_x,
                    allow_y,
                    rtl,
                    nesting_depth: effective_depth,
                }
            });
            coord.register_container(ContainerDescriptor {
                id: cid,
                node_id: nid,
                parent_container: parent_cid,
                label: lbl,
                axis: ax,
                rtl,
                rect: DndRect::ZERO,
                accept_groups: accept_copy.get(),
                disabled: dis_copy.get(),
                collapsible: coll_copy.get(),
                zone: zone_copy.get(),
                scroll,
            });
        });
        on_cleanup(move || {
            coord.unregister_container(cid, 0);
        });
    }

    let coord_layout = try_use_dnd_coordinator();
    let coord_scroll = coord_layout;

    let mut node = Node::new()
        .node_ref(node_ref)
        .debug_id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "dnd-container"))
        .aria(
            AriaProps::new()
                .role(AriaRole::List)
                .orientation(move || match axis_copy.get() {
                    DndAxis::Vertical => Some(AriaOrientation::Vertical),
                    DndAxis::Horizontal | DndAxis::Grid => Some(AriaOrientation::Horizontal),
                })
                .label(label_copy),
        )
        .class(class)
        .with(with)
        .on_layout(move |cx| {
            let ev = cx.event();
            if let Some(c) = coord_layout {
                c.update_container_rect_at(
                    cid,
                    DndRect::new(ev.x(), ev.y(), ev.width(), ev.height()),
                    event_now_ms(ev.timestamp().0),
                );
            }
        });

    if scrollable {
        node = node.on_scroll(move |cx| {
            let ev = cx.event();
            if let Some(c) = coord_scroll {
                c.update_container_scroll_at(
                    cid,
                    ev.x(),
                    ev.y(),
                    ev.width(),
                    ev.height(),
                    event_now_ms(ev.timestamp().0),
                );
            }
        });
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Headless draggable / sortable item (`dnd::Sortable`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Sortable(
    /// Stable item identifier.
    #[prop(into)]
    item_id: String,
    /// Optional explicit container ID (inferred from enclosing [`Container`] when omitted).
    #[prop(optional, strip_option, into)]
    container_id: Option<String>,
    /// Zero-based position inside the owning container.
    index: Prop<usize>,
    /// Human-readable item label announced to screen readers.
    label: TextProp,
    /// Disables dragging and dropping onto this item.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Directional drop zone policy (`SORTABLE` by default, `NESTED` for folders/trees).
    #[prop(default = DropZoneConfig::SORTABLE)]
    zone: Prop<DropZoneConfig>,
    /// Item group bitmask matched against container `accept_groups` (default `1`).
    #[prop(default = 1u64)]
    group: Prop<u64>,
    /// Marks this item as collapsible for hover-hold auto-expand.
    #[prop(default = false)]
    collapsible: Prop<bool>,
    /// When `true`, only a descendant [`Handle`] initiates pointer drags.
    #[prop(default = false)]
    handle_only: bool,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let iid = DndItemId::of(&item_id);
    let cid = container_id
        .as_deref()
        .map(DndContainerId::of)
        .or_else(|| use_dnd_container_context().map(|c| c.id))
        .unwrap_or(DndContainerId::NULL);

    let index_copy = index.into_copy();
    let label_copy = label.into_copy();
    let dis_copy = disabled.into_copy();
    let zone_copy = zone.into_copy();
    let group_copy = group.into_copy();
    let coll_copy = collapsible.into_copy();
    let nv_copy = nv_style.into_copy();
    let node_ref = use_node_ref();

    provide_context(SortableItemContext {
        item_id: iid,
        container_id: cid,
        disabled: dis_copy,
    });

    let coord = try_use_dnd_coordinator();
    if let Some(c) = coord {
        let reg_token = c.alloc_item_registration_token();
        create_effect(move || {
            let nid = node_ref.get().unwrap_or(nativeview_store::NodeId::NULL);
            c.register_item_owned(
                ItemDescriptor {
                    id: iid,
                    node_id: nid,
                    container: cid,
                    index: index_copy.get(),
                    label: label_copy.get().into_owned(),
                    rect: DndRect::ZERO,
                    disabled: dis_copy.get(),
                    zone: zone_copy.get(),
                    group: group_copy.get(),
                    collapsible: coll_copy.get(),
                },
                reg_token,
            );
        });
        on_cleanup(move || {
            c.unregister_item_if(iid, reg_token, 0);
        });
    }

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(table_effect(
        Prop::Derived(Box::new(move || {
            (
                dis_copy.get(),
                coord.is_some_and(|c| c.is_item_dragging(iid)),
            )
        })),
        |tx, node, &(dis, dragging)| {
            tx.edit::<Interaction>(node)
                .disabled(dis)
                .focusable(!dis)
                .tab_index(if dis { None } else { Some(0) })
                .touch_action(if dragging {
                    TouchAction::NONE
                } else {
                    TouchAction::MANIPULATION
                });
        },
    )));
    if !handle_only && let Some(c) = coord {
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                if untrack(|| dis_copy.get()) {
                    return;
                }
                let ev = *cx.event();
                if ev.pointer_button() != 0 {
                    return;
                }
                if ev.pointer_type() != NV_POINTER_TYPE_TOUCH {
                    cx.set_pointer_capture(cx.current_target());
                }
                c.pointer_down(
                    iid,
                    ev.pointer_id(),
                    ev.pointer_type(),
                    DndPoint::new(ev.x(), ev.y()),
                    event_now_ms(ev.timestamp().0),
                );
            }),
        }));
        mods.push(AnyModifier::new(PointerCaptureSubscriptions));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .node_ref(node_ref)
        .debug_id(id)
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "dnd-sortable"))
        .aria(
            AriaProps::new()
                .role(AriaRole::ListItem)
                .label(OptTextProp::Derived(Box::new(move || {
                    Some(label_copy.get())
                }))),
        )
        .class(class)
        .with(mods)
        .on_layout(move |cx| {
            let ev = cx.event();
            if let Some(c) = coord {
                c.update_item_rect_from(
                    iid,
                    Some(cid),
                    cx.current_target(),
                    DndRect::new(ev.x(), ev.y(), ev.width(), ev.height()),
                    event_now_ms(ev.timestamp().0),
                );
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            let ev = cx.event();
            if ev.is_composing() || ev.ctrl() || ev.meta() || ev.alt() || ev.in_text_input() {
                return;
            }
            if let Some(c) = coord
                && c.handle_key(iid, ev.key(), event_now_ms(ev.timestamp().0))
            {
                cx.prevent_default();
                cx.stop_propagation();
            }
        });

    if !handle_only && let Some(c) = coord {
        node = node.manual_touch_action().gesture(dnd_touch_gesture(
            c.config().activation,
            move |e| {
                c.force_activate_touch_gesture(
                    iid,
                    DndPoint::new(e.common.x, e.common.y),
                    e.common.timestamp.0 / 1_000,
                );
            },
            move |_| {
                c.cancel_pending_touch_gesture(iid);
            },
        ));
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Optional drag-handle slot (`dnd::Handle`) inside a [`Sortable`] item.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Handle(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_sortable_item();
    let coord = try_use_dnd_coordinator();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    if let (Some(item_ctx), Some(c)) = (ctx, coord) {
        mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                if untrack(|| item_ctx.disabled.get()) {
                    return;
                }
                let ev = *cx.event();
                if ev.pointer_button() != 0 {
                    return;
                }
                if ev.pointer_type() != NV_POINTER_TYPE_TOUCH {
                    cx.set_pointer_capture(cx.current_target());
                }
                c.pointer_down(
                    item_ctx.item_id,
                    ev.pointer_id(),
                    ev.pointer_type(),
                    DndPoint::new(ev.x(), ev.y()),
                    event_now_ms(ev.timestamp().0),
                );
                cx.stop_propagation();
            }),
        }));
        mods.push(AnyModifier::new(PointerCaptureSubscriptions));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot(slot_or_default(data_slot, "dnd-handle"))
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .label(accessibility_label),
        )
        .class(class)
        .with(mods);

    if let (Some(item_ctx), Some(c)) = (ctx, coord) {
        let iid = item_ctx.item_id;
        node = node.manual_touch_action().gesture(dnd_touch_gesture(
            c.config().activation,
            move |e| {
                c.force_activate_touch_gesture(
                    iid,
                    DndPoint::new(e.common.x, e.common.y),
                    e.common.timestamp.0 / 1_000,
                );
            },
            move |_| {
                c.cancel_pending_touch_gesture(iid);
            },
        ));
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}
