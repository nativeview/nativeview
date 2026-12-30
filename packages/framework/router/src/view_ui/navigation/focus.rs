//! Focus handoff between a drawer and its originating controls.

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    ScopeId, create_child_scope, current_scope_id, in_scope, is_scope_active, provide_context,
    try_use_context,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{Accessibility, AriaRole, FocusRequestToken, Interaction, Scroll};
use nativeview_view::{
    AnyView, ChildTarget, Modifier, MountCx, Node, TypedEventModifier, View, table_effect,
};
use std::{cell::Cell, rc::Rc};

use super::DrawerController;

pub(super) fn request_focus(tx: &mut Transaction<'_>, node: NodeId) {
    let previous = tx
        .store()
        .try_row::<Interaction>(node)
        .map_or(FocusRequestToken::None, |i| i.focus_request());
    tx.edit::<Interaction>(node).focus_request(previous.next());
}

pub(super) fn focus_when(active: impl Fn() -> bool + 'static) -> impl Modifier {
    table_effect(active, |tx, node, &requested| {
        if requested {
            tx.edit::<Interaction>(node)
                .focusable(true)
                .tab_index(Some(-1));
            request_focus(tx, node);
        }
    })
}

/// The app store has no current-focus column and Focus does not bubble.
/// Share the last observed focus target across the shell and every route
/// mounted below it. The owning scope invalidates suspended or removed openers.
#[derive(Clone, Default)]
struct FocusOrigin(Rc<Cell<Option<(ScopeId, NodeId)>>>);

fn can_focus(store: &NodeStore, node: NodeId) -> bool {
    store.try_row::<Interaction>(node).is_some_and(|i| {
        i.focusable()
            || i.tab_index().is_some()
            || i.captures_text_keys()
            || i.listeners().contains(InteractionEvent::Focus)
            || i.listeners().contains(InteractionEvent::Blur)
    }) || store
        .try_row::<Accessibility>(node)
        .is_some_and(|a| a.role() == Some(AriaRole::Button))
}

impl DrawerController {
    /// Observe the focus of a control created later by a `Show` or `Match`.
    /// Attach with `.with(drawer.focus_source())` when building the lazy child.
    /// The drawer and routed screens already observe their initial controls.
    pub fn focus_source(self) -> impl Modifier {
        let origin = try_use_context::<FocusOrigin>();
        let scope = current_scope_id();
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::Focus,
            listener: Rc::new(move |cx| {
                if let Some(origin) = &origin
                    && !self.can_handle_back()
                {
                    origin.0.set(Some((scope, cx.target())));
                }
            }),
        }
    }
}

impl FocusOrigin {
    fn observe(&self, cx: &mut MountCx<'_>, mount: impl FnOnce(&mut MountCx<'_>)) {
        let last = self.0.clone();
        let scope = current_scope_id();
        let listener: nativeview_view::EventListener =
            Rc::new(move |cx| last.set(Some((scope, cx.target()))));
        super::observe_mount::<Interaction>(cx, mount, |cx, node| {
            if can_focus(cx.store(), node) {
                TypedEventModifier::<Interaction> {
                    event: InteractionEvent::Focus,
                    listener: listener.clone(),
                }
                .apply(cx, node);
            }
        });
    }

    fn target(&self, store: &NodeStore) -> Option<NodeId> {
        let (scope, node) = self.0.get()?;
        if !is_scope_active(scope) || !store.is_connected(node) || !can_focus(store, node) {
            return None;
        }
        let mut current = node;
        for _ in 0..MAX_TREE_DEPTH {
            if store
                .try_row::<Interaction>(current)
                .is_some_and(|row| row.disabled() || row.inert())
            {
                return None;
            }
            if current == NodeId::ROOT {
                return Some(node);
            }
            current = store.parent(current)?;
        }
        None
    }
}

pub(crate) fn observe_screen(cx: &mut MountCx<'_>, mount: impl FnOnce(&mut MountCx<'_>)) {
    let scroll = crate::try_use_tab_bar().filter(|bar| bar.bottom);
    let render = |cx: &mut MountCx<'_>| {
        if let Some(bar) = scroll {
            super::observe_mount::<Scroll>(cx, mount, |cx, node| {
                if cx
                    .store()
                    .try_row::<Scroll>(node)
                    .is_some_and(|s| s.axes().allow().1)
                {
                    bar.scroll_source().apply(cx, node);
                }
            });
        } else {
            mount(cx);
        }
    };
    if let Some(origin) = try_use_context::<FocusOrigin>() {
        origin.observe(cx, render);
    } else {
        render(cx);
    }
}

pub(super) struct DrawerContent {
    pub shell: Node,
    pub content: AnyView,
    pub drawer: DrawerController,
}

impl View for DrawerContent {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        in_scope(scope, || {
            let origin = FocusOrigin::default();
            provide_context(origin.clone());
            let restore = origin.clone();
            let was_open = Cell::new(false);
            let drawer = self.drawer;
            let main = self
                .shell
                .with(table_effect(
                    move || drawer.can_handle_back(),
                    move |tx, main, &open| {
                        if was_open.replace(open) && !open {
                            if let Some(node) = restore.target(tx.store()) {
                                request_focus(tx, node);
                            } else {
                                tx.edit::<Interaction>(main)
                                    .focusable(true)
                                    .tab_index(Some(-1));
                                request_focus(tx, main);
                            }
                        }
                    },
                ))
                .child(self.content);
            origin.observe(cx, |cx| main.mount(cx, target));
        });
    }
}
