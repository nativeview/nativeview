//! What makes a node something to drag, and what makes it a place to drop something: [`Draggable`] and [`Droppable`].
//!
//! [`super::Sortable`] and [`super::Container`] are nodes with these. A view whose nodes have a role, keys and a Tab stop of
//! their own, as the cards of a board, takes only the modifiers.

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, LayoutEvent, NV_POINTER_TYPE_TOUCH, ScrollEvent};
use nativeview_gestures::TreePriority;
use nativeview_gestures::view::{GestureModifier, ManualTouchAction};
use nativeview_reactive::{create_effect, on_cleanup, untrack};
use nativeview_store::NodeId;
use nativeview_tables::tables::{Interaction, Layout, Scroll, TouchAction};
use nativeview_view::{Modifier, MountCx, TypedEventModifier, table_effect};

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
        let (id, container) = untrack(|| {
            let item = item();
            (item.id, item.container)
        });
        let token = coord.alloc_item_registration_token();
        create_effect(move || {
            coord.register_item_owned(ItemDescriptor { node_id: node, rect: DndRect::ZERO, ..item() }, token);
        });
        on_cleanup(move || coord.unregister_item_if(id, token, 0));
        table_effect(
            move || coord.is_item_dragging(id),
            |tx, node, is_dragged: &bool| {
                let action = if *is_dragged { TouchAction::NONE } else { TouchAction::MANIPULATION };
                tx.edit::<Interaction>(node).touch_action(action);
            },
        )
        .apply(cx, node);
        TypedEventModifier::<Layout> {
            event: LayoutEvent::Layout,
            listener: Rc::new(move |cx| {
                let ev = cx.event();
                let rect = DndRect::new(ev.x(), ev.y(), ev.width(), ev.height());
                coord.update_item_rect_from(id, Some(container), cx.current_target(), rect, millis(ev.timestamp().0));
            }),
        }
        .apply(cx, node);
        if !has_handle {
            Grip { coord, item: id, is_part: false }.apply(cx, node);
        }
    }
}

/// Where people take hold of an item: the item itself, or a part of it.
pub(super) struct Grip {
    pub coord: DragDropCoordinator,
    pub item: DndItemId,
    /// A press on a part means only the part.
    pub is_part: bool,
}

impl Modifier for Grip {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let Self { coord, item, is_part } = self;
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |cx| {
                let ev = *cx.event();
                if ev.pointer_button() != 0 || !coord.can_drag(item) {
                    return;
                }
                if ev.pointer_type() != NV_POINTER_TYPE_TOUCH {
                    cx.set_pointer_capture(cx.current_target());
                }
                let at = DndPoint::new(ev.x(), ev.y());
                coord.hold_at(cx.current_target());
                coord.pointer_down(item, ev.pointer_id(), ev.pointer_type(), at, millis(ev.timestamp().0));
                if is_part {
                    cx.stop_propagation();
                }
            }),
        }
        .apply(cx, node);
        // Every host has to send these to the driver of the surface, also those that send only what somebody listens to.
        for event in [
            InteractionEvent::PointerMove,
            InteractionEvent::PointerUp,
            InteractionEvent::PointerCancel,
            InteractionEvent::LostPointerCapture,
        ] {
            cx.subscribe_event_passive::<Interaction>(node, event, false);
        }
        ManualTouchAction.apply(cx, node);
        let hold = dnd_touch_gesture(
            coord.config().activation,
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
