//! What makes a node something to drag, and what makes it a place to drop something: [`Draggable`] and [`Droppable`].
//!
//! [`super::Sortable`] and [`super::Container`] are nodes with these. A view whose nodes have a role, keys and a Tab stop of
//! their own, as the cards of a board, takes only the modifiers.

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, LayoutEvent, NV_POINTER_TYPE_TOUCH, ScrollEvent};
use nativeview_gestures::TreePriority;
use nativeview_gestures::view::{GestureModifier, ManualTouchAction};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, untrack};
use nativeview_store::NodeId;
use nativeview_tables::tables::{Interaction, Layout, Scroll};
use nativeview_view::{Modifier, MountCx, TypedEventModifier, WhenModifier, table_cleanup};

use super::activation::dnd_touch_gesture;
use super::coordinator::{DragDropCoordinator, try_use_dnd_coordinator};
use super::geometry::{DndItemId, DndPoint, DndRect};
use super::types::{ContainerDescriptor, ItemDescriptor};

const fn millis(timestamp_us: u64) -> u64 {
    timestamp_us / 1_000
}

/// Makes a node something that people can drag: with the mouse or a pen after a few pixels, and with a finger after a
/// moment, so that a list still scrolls. Below a [`Root`](super::Root) only; elsewhere, it does nothing.
pub struct Draggable {
    item: Box<dyn Fn() -> ItemDescriptor>,
    has_handle: bool,
}

impl Draggable {
    /// `item` says what it is, and what can be dropped on it. It runs again when something that it reads changes, but its
    /// id and its container stay the same. Its node and its place on the screen are known here, so they can be left out.
    pub fn new(item: impl Fn() -> ItemDescriptor + 'static) -> Self {
        Self { item: Box::new(item), has_handle: false }
    }

    /// Only a [`Handle`](super::Handle) in the node picks it up if `has_handle` is true.
    #[must_use]
    pub const fn by_handle(mut self, has_handle: bool) -> Self {
        self.has_handle = has_handle;
        self
    }
}

impl Modifier for Draggable {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Some(coord) = try_use_dnd_coordinator() else {
            return;
        };
        let Self { item, has_handle } = self;
        let (id, container, enabled) = untrack(|| {
            let item = item();
            (item.id, item.container, !item.disabled)
        });
        let token = coord.alloc_item_registration_token();
        let enabled = LocalSignal::new(enabled);
        create_effect(move || {
            let item = item();
            enabled.set_if_changed(!item.disabled);
            coord.register_item_owned(ItemDescriptor { node_id: node, rect: DndRect::ZERO, ..item }, token);
        });
        on_cleanup(move || coord.unregister_item_if(id, token, 0));
        TypedEventModifier::<Layout> {
            event: LayoutEvent::Layout,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                let rect = DndRect::new(ev.x(), ev.y(), ev.width(), ev.height());
                coord.update_item_rect_from(id, Some(container), cx.current_target(), rect, millis(ev.timestamp().0));
            }),
        }
        .apply(cx, node);
        // Keep geometry registered while locked. The gesture graph and subscriptions exist
        // only while the item can actually accept a drag.
        WhenModifier::new(move || enabled.get(), move || DragTarget { coord, id, has_handle }).apply(cx, node);
    }
}

struct DragTarget {
    coord: DragDropCoordinator,
    id: DndItemId,
    has_handle: bool,
}

impl Modifier for DragTarget {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Self { coord, id, has_handle } = self;
        // A distance-only grip reserves panning for as long as it is enabled.
        // On a handle-only card the rest of the row still scrolls until pickup.
        if has_handle || coord.config().activation.touch_long_press_ms != 0 {
            WhenModifier::new(move || coord.is_item_dragging(id), || DragTouchAction).apply(cx, node);
        }
        on_cleanup(move || {
            if coord.pointer_owner() == Some(node) {
                coord.cancel(0);
            }
        });
        if has_handle {
            // Once the handle is gone the item must still receive the captured samples.
            subscribe_drag_events(cx, node);
        } else {
            Grip { coord, item: id, is_part: false }.apply(cx, node);
        }
    }
}

/// Suppress host gestures for this scope without changing the app's policy.
struct DragTouchAction;

impl Modifier for DragTouchAction {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        cx.tx().edit::<Interaction>(node).suppress_touch_action(true);
        table_cleanup(|tx, node| {
            tx.edit::<Interaction>(node).suppress_touch_action(false);
        }).apply(cx, node);
    }
}

fn subscribe_drag_events(cx: &mut MountCx<'_>, node: NodeId) {
    for event in [
        InteractionEvent::PointerMove,
        InteractionEvent::PointerUp,
        InteractionEvent::PointerCancel,
        InteractionEvent::LostPointerCapture,
    ] {
        cx.subscribe_event_passive::<Interaction>(node, event, false);
    }
}

/// Where people take hold of an item: the item itself, or a part of it.
#[derive(Clone, Copy)]
pub(super) struct Grip {
    pub coord: DragDropCoordinator,
    pub item: DndItemId,
    /// A press on a part means only the part.
    pub is_part: bool,
}

impl Modifier for Grip {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        if self.is_part && let Some(item) = super::use_sortable_item() {
            WhenModifier::new(move || !item.disabled.get(), move || EnabledGrip(self)).apply(cx, node);
        } else {
            EnabledGrip(self).apply(cx, node);
        }
    }
}

struct EnabledGrip(Grip);

impl Modifier for EnabledGrip {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Grip { coord, item, is_part } = self.0;
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                let ev = *cx.event();
                let at = DndPoint::new(ev.x(), ev.y());
                if ev.pointer_button() != 0
                    || !coord.pointer_down(item, ev.pointer_id(), ev.pointer_type(), at, millis(ev.timestamp().0))
                {
                    return;
                }
                if ev.pointer_type() != NV_POINTER_TYPE_TOUCH && let Some(owner) = coord.pointer_owner() {
                    cx.set_pointer_capture(owner);
                }
                if is_part {
                    cx.stop_propagation();
                }
            }),
        }
        .apply(cx, node);
        subscribe_drag_events(cx, node);
        let activation = coord.config().activation;
        // The first movement may already cross scroll slop. Exclude host panning
        // before down, leaving implicit capture (and taps) on the original child.
        if activation.touch_long_press_ms == 0 {
            DragTouchAction.apply(cx, node);
            return;
        }
        ManualTouchAction.apply(cx, node);
        let hold = dnd_touch_gesture(
            activation,
            move |hold| {
                let at = DndPoint::new(hold.common.x, hold.common.y);
                coord.force_activate_touch_gesture(item, at, millis(hold.common.timestamp.0));
            },
            move |_| coord.cancel_pending_touch_gesture(item),
        );
        GestureModifier::new(TreePriority::Default, hold).apply(cx, node);
    }
}

/// Makes a node a place where people can drop what they drag. Below a [`Root`](super::Root) only; elsewhere, it does
/// nothing.
pub struct Droppable {
    container: Box<dyn Fn() -> ContainerDescriptor>,
    scroll_to: Option<Rc<dyn Fn(f32, f32)>>,
}

impl Droppable {
    /// `container` says what it is and what it takes. It runs again when something that it reads changes, but its id stays
    /// the same, and whether it [scrolls](ContainerDescriptor::scroll). Its node and its place on the screen are known here,
    /// so they can be left out.
    pub fn new(container: impl Fn() -> ContainerDescriptor + 'static) -> Self {
        Self { container: Box::new(container), scroll_to: None }
    }

    /// Scrolls the node, for one that somebody else scrolls too, as a virtual list. Without it, the node is asked to scroll.
    ///
    /// Whoever scrolls it also says where it is, with
    /// [`update_container_scroll`](DragDropCoordinator::update_container_scroll): what scrolls can be a node in this one.
    #[must_use]
    pub fn scroll_to(mut self, scroll_to: impl Fn(f32, f32) + 'static) -> Self {
        self.scroll_to = Some(Rc::new(scroll_to));
        self
    }
}

impl Modifier for Droppable {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Some(coord) = try_use_dnd_coordinator() else {
            return;
        };
        let Self { container, scroll_to } = self;
        let (id, can_scroll) = untrack(|| {
            let container = container();
            (container.id, container.scroll.is_some())
        });
        create_effect(move || {
            let mut now = ContainerDescriptor { node_id: node, rect: DndRect::ZERO, ..container() };
            if let Some(scroll) = &mut now.scroll {
                scroll.node_id = node;
            }
            coord.register_container(now);
        });
        let says_where = can_scroll && scroll_to.is_none();
        coord.set_scroller(id, scroll_to);
        on_cleanup(move || {
            coord.set_scroller(id, None);
            coord.unregister_container(id, 0);
        });
        TypedEventModifier::<Layout> {
            event: LayoutEvent::Layout,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                let rect = DndRect::new(ev.x(), ev.y(), ev.width(), ev.height());
                coord.update_container_rect_at(id, rect, millis(ev.timestamp().0));
            }),
        }
        .apply(cx, node);
        if says_where {
            TypedEventModifier::<Scroll> {
                event: ScrollEvent::Scroll,
                listener: Rc::new(move |cx| {
                    let ev = cx.event();
                    let now = millis(ev.timestamp().0);
                    coord.update_container_scroll_at(id, ev.x(), ev.y(), ev.width(), ev.height(), now);
                }),
            }
            .apply(cx, node);
        }
    }
}
