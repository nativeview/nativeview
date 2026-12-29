//! Focus handoff between a drawer and its originating controls.

use nativeview_abi::InteractionEvent;
use nativeview_store::{NodeId, NodeStore, NvTable, Transaction};
use nativeview_tables::tables::{FocusRequestToken, Interaction};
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

pub(super) struct DrawerContent {
    pub shell: Node,
    pub content: AnyView,
    pub drawer: DrawerController,
}

impl View for DrawerContent {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        fn controls(store: &NodeStore) -> &[NodeId] {
            store
                .table_storage(Interaction::slot())
                .map_or(&[], |s| s.owners)
        }
        let last = Rc::new(Cell::new(None));
        let restore = last.clone();
        let was_open = Cell::new(false);
        let drawer = self.drawer;
        let start = controls(cx.store()).len();
        self.shell
            .with(table_effect(
                move || drawer.can_handle_back(),
                move |tx, main, &open| {
                    if was_open.replace(open) && !open {
                        if let Some(node) = restore.get().filter(|&n| {
                            tx.store().is_live(n)
                                && tx.store().is_connected(n)
                                && tx
                                    .store()
                                    .try_row::<Interaction>(n)
                                    .is_some_and(|r| !r.disabled() && !r.inert())
                        }) {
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
            .child(self.content)
            .mount(cx, target);
        // Focus does not bubble. Listen on originating controls, never the panel.
        let listener: nativeview_view::EventListener =
            Rc::new(move |cx| last.set(Some(cx.target())));
        for i in start..controls(cx.store()).len() {
            let node = controls(cx.store())[i];
            TypedEventModifier::<Interaction> {
                event: InteractionEvent::Focus,
                listener: listener.clone(),
            }
            .apply(cx, node);
        }
    }
}
