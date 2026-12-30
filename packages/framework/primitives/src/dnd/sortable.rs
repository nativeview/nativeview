//! Headless compound DnD container, sortable item, and drag-handle primitives
//! (`dnd::{Container, Sortable, Handle, use_sortable_item, use_dnd_container_context}`).

use std::borrow::Cow;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{CopyProp, provide_context, try_use_context, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaOrientation, AriaRole, Interaction, ScrollAxes};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, TextProp, View, component,
    table_effect,
};

use super::attach::{Draggable, Droppable, Grip};
use super::auto_scroll::ScrollContainerState;
use super::coordinator::try_use_dnd_coordinator;
use super::geometry::{DndAxis, DndContainerId, DndItemId, DropZoneConfig};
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
fn slot_or_default(slot: OptTextProp, fallback: &'static str) -> OptTextProp {
    match slot {
        OptTextProp::Static(None) => OptTextProp::Static(Some(Cow::Borrowed(fallback))),
        other => other,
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
    /// Whether this is only the name of a place, see [`ContainerDescriptor::is_label`].
    #[prop(default = false)]
    is_label: Prop<bool>,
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
    let is_label = is_label.into_copy();
    let zone_copy = zone.into_copy();
    let nv_copy = nv_style.into_copy();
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

    let place = Droppable::new(move || {
        let axis = axis_copy.get();
        let rtl = dir_copy.get() == Some(LayoutDirection::Rtl);
        let scroll = scrollable.then(|| {
            let (allow_x, allow_y) = match axis {
                DndAxis::Vertical => ScrollAxes::Vertical.allow(),
                DndAxis::Horizontal => ScrollAxes::Horizontal.allow(),
                DndAxis::Grid => ScrollAxes::Both.allow(),
            };
            ScrollContainerState { allow_x, allow_y, rtl, nesting_depth: effective_depth, ..ScrollContainerState::new(cid) }
        });
        ContainerDescriptor {
            parent_container: parent_cid,
            axis,
            rtl,
            accept_groups: accept_copy.get(),
            disabled: dis_copy.get(),
            collapsible: coll_copy.get(),
            is_label: is_label.get(),
            zone: zone_copy.get(),
            scroll,
            ..ContainerDescriptor::new(cid, label_copy.get().map(Cow::into_owned).unwrap_or_default())
        }
    });

    let mut node = Node::new()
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
        .with(place)
        .with(with);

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

    provide_context(SortableItemContext {
        item_id: iid,
        container_id: cid,
        disabled: dis_copy,
    });

    let coord = try_use_dnd_coordinator();
    let grabbed = Draggable::new(move || ItemDescriptor {
        disabled: dis_copy.get(),
        zone: zone_copy.get(),
        group: group_copy.get(),
        collapsible: coll_copy.get(),
        ..ItemDescriptor::new(iid, cid, index_copy.get(), label_copy.get())
    });

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(table_effect(
        Prop::Derived(Box::new(move || dis_copy.get())),
        |tx, node, &dis| {
            tx.edit::<Interaction>(node)
                .disabled(dis)
                .focusable(!dis)
                .tab_index(if dis { None } else { Some(0) });
        },
    )));
    mods.push(AnyModifier::new(grabbed.by_handle(handle_only)));
    mods.extend_list(with);

    let mut node = Node::new()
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
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| dis_copy.get()) {
                return;
            }
            let ev = cx.event();
            if ev.is_composing() || ev.ctrl() || ev.meta() || ev.alt() || ev.in_text_input() {
                return;
            }
            if let Some(c) = coord
                && c.handle_key(iid, ev.key(), ev.timestamp().0 / 1_000)
            {
                cx.prevent_default();
                cx.stop_propagation();
            }
        });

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
    if let (Some(item), Some(coord)) = (ctx, coord) {
        mods.push(AnyModifier::new(Grip { coord, item: item.item_id, is_part: true }));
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

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}
