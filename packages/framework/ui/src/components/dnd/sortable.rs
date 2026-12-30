//! Themed [`DroppableContainer`], [`SortableList`], [`SortableItem`], and [`DragHandle`]
//! components composing `nativeview_primitives::dnd::*` with zero private UI imports.

use std::borrow::Cow;

use nativeview_abi::{FlexAlign, FlexDirection};
use nativeview_primitives::dnd::{
    DndAxis, DndContainerId, DndItemId, DropPosition, DropZoneConfig, try_use_dnd_coordinator,
    use_dnd_container_context,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{CursorKind, FlexWrap, Overflow};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text, TextProp, View, component,
};

use crate::components::dnd::DropLine;
use crate::theme::{composite, use_theme};

/// Themed droppable container recipe composing `nativeview_primitives::dnd::Container`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DroppableContainer(
    /// Stable container identifier.
    #[prop(into)]
    container_id: String,
    /// Accessible name announced by screen readers (e.g. `"Backlog"`).
    #[prop(default)]
    label: OptTextProp,
    /// Sorting axis (`Vertical`, `Horizontal`, or `Grid`).
    #[prop(default)]
    axis: Prop<DndAxis>,
    /// Optional explicit text direction (`Ltr` / `Rtl`).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Bitmask of accepted item groups (`u64::MAX` accepts all groups).
    #[prop(default = u64::MAX)]
    accept_groups: Prop<u64>,
    /// Disables dropping into this container.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Enables hover-hold auto-expand on this container.
    #[prop(default = false)]
    collapsible: Prop<bool>,
    /// Whether this is only the name of a place that people see elsewhere or not at all, like that of a closed folder. The
    /// preview becomes small and hangs below the pointer while it is over the name, and goes into it on a drop.
    #[prop(default = false)]
    is_label: Prop<bool>,
    /// Directional drop zone policy for empty-container drops.
    #[prop(default = DropZoneConfig::CONTAINER_ONLY)]
    zone: Prop<DropZoneConfig>,
    /// Enables edge auto-scroll tracking on this container.
    #[prop(default = false)]
    scrollable: bool,
    /// Scroll nesting depth (`0` = outermost).
    #[prop(default = 0u16)]
    scroll_depth: u16,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let cid = DndContainerId::of(&container_id);
    let coord = try_use_dnd_coordinator();
    let axis_copy = axis.into_copy();
    let dir_copy = direction.into_copy();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let themed_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme();
        let ax = axis_copy.get();
        let dis = dis_copy.get();
        let is_over = coord.is_some_and(|c| c.is_container_over(cid));
        let bg = if is_over {
            composite(theme.state.hover, theme.surface.subtle)
        } else {
            theme.surface.subtle
        };
        let border_color = if is_over {
            theme.border.focus
        } else {
            theme.border.subtle
        };
        let mut st = TypedStyle::new()
            .position_relative()
            .padding(theme.spacing.sm)
            .gap(theme.spacing.sm)
            .bg(bg)
            .border(1.0, border_color)
            .radius(theme.radius.lg)
            .opacity(if dis { 0.55 } else { 1.0 });
        if let Some(dir) = dir_copy.get() {
            st = st.direction(dir);
        }
        st = match ax {
            DndAxis::Vertical => st.flex_direction(FlexDirection::Column),
            DndAxis::Horizontal => st
                .flex_direction(FlexDirection::Row)
                .align_items(FlexAlign::Center),
            DndAxis::Grid => st
                .flex_direction(FlexDirection::Row)
                .flex_wrap(FlexWrap::Wrap)
                .align_items(FlexAlign::FlexStart),
        };
        if scrollable {
            st = match ax {
                DndAxis::Vertical => st.overflow_y(Overflow::Auto),
                DndAxis::Horizontal => st.overflow_x(Overflow::Auto),
                DndAxis::Grid => st.overflow_x(Overflow::Auto).overflow_y(Overflow::Auto),
            };
        }
        Some(st.merge_opt(nv_copy.get().as_ref()))
    }));

    nativeview_primitives::dnd::Container::builder()
        .container_id(container_id)
        .label(label)
        .axis(axis_copy)
        .direction(dir_copy)
        .accept_groups(accept_groups)
        .disabled(dis_copy)
        .collapsible(collapsible)
        .is_label(is_label)
        .zone(zone)
        .scrollable(scrollable)
        .scroll_depth(scroll_depth)
        .test_id(test_id)
        .data_slot("ui-droppable-container")
        .class(class)
        .nv_style(themed_style)
        .with(with)
        .children(children)
        .build()
}

/// Themed sortable list/lane/grid container composing [`DroppableContainer`] and a container-level
/// [`DropLine`] for empty-lane / container-surface drops.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SortableList(
    /// Stable container identifier.
    #[prop(into)]
    container_id: String,
    /// Accessible label for the list or Kanban lane.
    #[prop(default)]
    label: OptTextProp,
    /// Sorting axis (`Vertical`, `Horizontal`, or `Grid`).
    #[prop(default)]
    axis: Prop<DndAxis>,
    /// Optional explicit text direction (`Ltr` / `Rtl`).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Whether the list currently contains zero items (shows empty-target placeholder).
    #[prop(default = false)]
    is_empty: Prop<bool>,
    /// Placeholder label shown when `is_empty` is `true` (defaults to `"Drop items here"`).
    #[prop(default)]
    empty_label: OptTextProp,
    /// Bitmask of accepted item groups (`u64::MAX` accepts all groups).
    #[prop(default = u64::MAX)]
    accept_groups: Prop<u64>,
    /// Disables dropping into this list.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Enables hover-hold auto-expand on this list.
    #[prop(default = false)]
    collapsible: Prop<bool>,
    /// Enables edge auto-scroll tracking.
    #[prop(default = false)]
    scrollable: bool,
    /// Scroll nesting depth (`0` = outermost).
    #[prop(default = 0u16)]
    scroll_depth: u16,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let empty_copy = is_empty.into_copy();
    let empty_lbl_copy = empty_label.into_copy();
    let axis_copy = axis.into_copy();
    let dir_copy = direction.into_copy();
    let cid_for_line = container_id.clone();

    let empty_view = Show::new(
        Prop::Derived(Box::new(move || empty_copy.get())),
        move || {
            Node::new()
                .data_slot("ui-sortable-list-empty")
                .style(move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .flex_col()
                        .gap(theme.spacing.xs)
                        .padding(theme.spacing.md)
                        .min_height_px(theme.scaled_control_px(44.0))
                        .radius(theme.radius.md)
                        .border(1.0, theme.border.subtle)
                })
                .child(
                    Text(move || {
                        empty_lbl_copy
                            .get()
                            .unwrap_or(Cow::Borrowed("Drop items here"))
                            .into_owned()
                    })
                    .style(move || {
                        let theme = use_theme();
                        TypedStyle::new()
                            .color(theme.text.tertiary)
                            .font_size(theme.typography.caption.size)
                    }),
                )
        },
    );

    let container_on_line = DropLine::builder()
        .container_id(cid_for_line)
        .position(DropPosition::On)
        .axis(OptProp::Derived(Box::new(move || Some(axis_copy.get()))))
        .direction(dir_copy)
        .build();

    DroppableContainer::builder()
        .container_id(container_id)
        .label(label)
        .axis(axis_copy)
        .direction(dir_copy)
        .accept_groups(accept_groups)
        .disabled(disabled)
        .collapsible(collapsible)
        .scrollable(scrollable)
        .scroll_depth(scroll_depth)
        .test_id(test_id)
        .class(class)
        .nv_style(nv_style)
        .with(with)
        .children(AnyView::new((children, empty_view, container_on_line)))
        .build()
}

/// Themed sortable item recipe composing `nativeview_primitives::dnd::Sortable` and layout-neutral
/// `Before` / `After` [`DropLine`] overlays (zero layout shift).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn SortableItem(
    /// Stable item identifier.
    #[prop(into)]
    item_id: String,
    /// Owning container identifier.
    #[prop(into)]
    container_id: String,
    /// Zero-based index within `container_id`.
    index: Prop<usize>,
    /// Human-readable accessible label announced to screen readers.
    label: TextProp,
    /// Optional axis override (inferred from enclosing `SortableList`/`DroppableContainer` when omitted).
    #[prop(default)]
    axis: OptProp<DndAxis>,
    /// Optional explicit text direction (`Ltr` / `Rtl`; inferred from container when omitted).
    #[prop(default)]
    direction: OptProp<LayoutDirection>,
    /// Disables dragging and dropping onto this item.
    #[prop(default = false)]
    disabled: Prop<bool>,
    /// Directional drop zone policy (`SORTABLE` by default, `NESTED` for folder/tree rows).
    #[prop(default = DropZoneConfig::SORTABLE)]
    zone: Prop<DropZoneConfig>,
    /// Item group bitmask matched against container `accept_groups`.
    #[prop(default = 1u64)]
    group: Prop<u64>,
    /// Marks this item as collapsible for hover-hold auto-expand.
    #[prop(default = false)]
    collapsible: Prop<bool>,
    /// When `true`, only a child [`DragHandle`] starts pointer drags.
    #[prop(default = false)]
    handle_only: bool,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let iid = DndItemId::of(&item_id);
    let cid = DndContainerId::of(&container_id);
    let coord = try_use_dnd_coordinator();
    let container_ctx = use_dnd_container_context();
    let axis_copy = axis.into_copy();
    let dir_copy = direction.into_copy();
    let dis_copy = disabled.into_copy();
    let nv_copy = nv_style.into_copy();

    let themed_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme();
        let dis = dis_copy.get();
        let is_dragging = coord.is_some_and(|c| c.is_item_dragging(iid));
        let is_drop_on =
            coord.is_some_and(|c| c.drop_position_for(cid, Some(iid)) == Some(DropPosition::On));

        let bg = if is_drop_on {
            composite(theme.state.hover, theme.surface.raised)
        } else {
            theme.surface.raised
        };
        let border_color = if is_dragging || is_drop_on {
            theme.border.focus
        } else {
            theme.border.default
        };
        let cursor = if dis {
            CursorKind::NotAllowed
        } else if handle_only {
            CursorKind::Default
        } else if is_dragging {
            CursorKind::Grabbing
        } else {
            CursorKind::Grab
        };
        let mut st = TypedStyle::new()
            .flex_col()
            .padding(theme.spacing.sm)
            .min_height_px(theme.scaled_control_px(36.0))
            .bg(bg)
            .border(1.0, border_color)
            .radius(theme.radius.md)
            .cursor(cursor)
            .opacity(if dis {
                0.5
            } else if is_dragging {
                0.42
            } else {
                1.0
            });
        if let Some(dir) = dir_copy
            .get()
            .or_else(|| container_ctx.and_then(|c| c.direction.get()))
        {
            st = st.direction(dir);
        }
        Some(st.merge_opt(nv_copy.get().as_ref()))
    }));

    let before_line = DropLine::builder()
        .container_id(container_id.clone())
        .item_id(item_id.clone())
        .position(DropPosition::Before)
        .axis(axis_copy)
        .direction(dir_copy)
        .build();

    let after_line = DropLine::builder()
        .container_id(container_id.clone())
        .item_id(item_id.clone())
        .position(DropPosition::After)
        .axis(axis_copy)
        .direction(dir_copy)
        .build();

    let sortable_node = nativeview_primitives::dnd::Sortable::builder()
        .item_id(item_id)
        .container_id(container_id)
        .index(index)
        .label(label)
        .disabled(dis_copy)
        .zone(zone)
        .group(group)
        .collapsible(collapsible)
        .handle_only(handle_only)
        .test_id(test_id)
        .data_slot("ui-sortable-item")
        .class(class)
        .nv_style(themed_style)
        .with(with)
        .children(children)
        .build();

    Node::new()
        .data_slot("ui-sortable-item-wrap")
        .style(move || {
            let mut st = TypedStyle::new().position_relative();
            if let Some(dir) = dir_copy
                .get()
                .or_else(|| container_ctx.and_then(|c| c.direction.get()))
            {
                st = st.direction(dir);
            }
            st
        })
        .child(sortable_node)
        .child(before_line)
        .child(after_line)
}

/// Themed drag-handle control composing `nativeview_primitives::dnd::Handle`.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn DragHandle(
    /// Accessible label for the grip handle (defaults to `"Drag handle"`).
    #[prop(default)]
    accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Optional custom handle glyph (renders a themed grip indicator when omitted).
    #[prop(optional, strip_option)]
    children: Option<AnyView>,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let label_copy = accessibility_label.into_copy();
    let resolved_label = OptTextProp::Derived(Box::new(move || {
        Some(label_copy.get().unwrap_or(Cow::Borrowed("Drag handle")))
    }));
    let themed_style = OptProp::Derived(Box::new(move || {
        let theme = use_theme();
        Some(
            TypedStyle::new()
                .flex_row()
                .align_items(FlexAlign::Center)
                .min_width_px(theme.scaled_control_px(24.0))
                .min_height_px(theme.scaled_control_px(24.0))
                .padding_xy(theme.spacing.xs, theme.spacing.xs)
                .radius(theme.radius.sm)
                .cursor(CursorKind::Grab)
                .color(theme.text.tertiary)
                .merge_opt(nv_copy.get().as_ref()),
        )
    }));

    let content = children.unwrap_or_else(|| {
        AnyView::new(Text("::").style(move || {
            let theme = use_theme();
            TypedStyle::new()
                .color(theme.text.tertiary)
                .font_size(theme.typography.label.size)
                .font_weight(600)
        }))
    });

    nativeview_primitives::dnd::Handle::builder()
        .accessibility_label(resolved_label)
        .test_id(test_id)
        .data_slot("ui-drag-handle")
        .class(class)
        .nv_style(themed_style)
        .with(with)
        .children(content)
        .build()
}
