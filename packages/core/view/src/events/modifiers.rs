//! Event listener [`Modifier`]s (`TypedEventModifier`, `RawEventModifier`, `CustomEventModifier`)
//! shared by `Node`, `LeafNode`, `TextView`, and public `.with(...)` composition.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_reactive::{current_scope_id, on_node_cleanup_in_scope};
use nativeview_store::{HasEvents, NodeId, TableKey, ValidatedEvent};
use nativeview_tables::tables::MenuInputs;
use nativeview_abi::EventId;

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::Modifier;

use super::{EventCx, EventListener};

/// Typed event listener [`Modifier`] synchronizing `T::LISTENERS` on mount and scope dispose.
pub struct TypedEventModifier<T: HasEvents> {
    /// Strongly typed table event variant to listen for.
    pub event: T::Event,
    /// Shared listener callback invoked when `event` fires on the node.
    pub listener: EventListener,
}

/// Context-menu listener [`Modifier`] that takes some of the requests (`Node::on_context_menu_for`).
pub struct ContextMenuModifier {
    inputs: MenuInputs,
    listener: EventListener,
}

impl ContextMenuModifier {
    /// Calls `handler` for the requests in `inputs`.
    pub fn new(inputs: MenuInputs, handler: impl Fn(&mut EventCx<'_, ValidatedEvent<'_>>) + 'static) -> Self {
        // A request that an ancestor or another listener of the node takes comes by here as well.
        let listener: EventListener = Rc::new(move |cx| {
            if inputs.take(cx.event().menu_input()) {
                handler(cx);
            }
        });
        Self { inputs, listener }
    }
}

impl Modifier for ContextMenuModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(scope);
        let token = cx.events.add_menu_listener(&mut cx.tx, node, self.inputs, self.listener, scope);
        on_node_cleanup_in_scope(scope, node_scope, move |payload, node_scope_disposing| {
            let _ = with_mount_cx(payload, |cx| {
                cx.events.remove_listener(&mut cx.tx, node, token, node_scope_disposing);
            });
        });
    }
}

impl<T: HasEvents> Modifier for TypedEventModifier<T> {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let has_rect_obs = cx.node_rects.has_observers(node);
        let token = cx.events.add_typed_listener_with_rect_observer::<T>(
            &mut cx.tx,
            node,
            self.event,
            self.listener,
            cur_scope,
            has_rect_obs,
        );
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, node_scope_disposing| {
            let _ = with_mount_cx(payload, |cx| {
                let has_rect_obs = cx.node_rects.has_observers(node);
                cx.events.remove_listener_with_rect_observer(
                    &mut cx.tx,
                    node,
                    token,
                    node_scope_disposing,
                    has_rect_obs,
                );
            });
        });
    }
}

/// Raw `(TableKey, EventId)` listener [`Modifier`].
pub struct RawEventModifier {
    /// Target table key emitting the event.
    pub table: TableKey,
    /// Raw numeric event identifier within `table`.
    pub event: EventId,
    /// Shared listener callback invoked when `(table, event)` fires on the node.
    pub listener: EventListener,
}

impl Modifier for RawEventModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let token = cx
            .events
            .add_raw_listener(node, self.table, self.event, self.listener, cur_scope);
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, node_scope_disposing| {
            let _ = with_mount_cx(payload, |cx| {
                cx.events
                    .remove_listener(&mut cx.tx, node, token, node_scope_disposing);
            });
        });
    }
}

/// Named custom event (`NV_TABLE_CUSTOM`) listener [`Modifier`].
pub struct CustomEventModifier {
    /// Custom event name matched against incoming `NV_TABLE_CUSTOM` events.
    pub name: Cow<'static, str>,
    /// Shared listener callback invoked when `name` fires on the node.
    pub listener: EventListener,
}

impl Modifier for CustomEventModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let token = cx
            .events
            .add_custom_listener(node, self.name, self.listener, cur_scope);
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, node_scope_disposing| {
            let _ = with_mount_cx(payload, |cx| {
                cx.events
                    .remove_listener(&mut cx.tx, node, token, node_scope_disposing);
            });
        });
    }
}
