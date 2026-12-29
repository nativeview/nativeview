//! Surface-scoped ordering for transient drawer close targets.

use nativeview_abi::{InteractionEvent, is_close_request_key};
use nativeview_reactive::{Memo, ScopeId, current_scope_id, is_scope_active, on_cleanup};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{MountCx, Node, Show, View};
use std::{cell::RefCell, rc::Rc};

use super::DrawerController;
use crate::view_ui::back::store_has_close_owning_overlay;

/// Non-modal global handlers otherwise run in registration order. A drawer takes
/// precedence only for the lifetime of its visible overlay, newest first.
#[derive(Clone, Default)]
pub(crate) struct DrawerBack(Rc<RefCell<Vec<(ScopeId, DrawerController)>>>);

impl DrawerBack {
    pub fn for_surface(cx: &mut MountCx<'_>) -> Self {
        const KEY: u64 = nativeview_hash::xxh64(b"nativeview.router.open-drawers", 0);
        cx.surface_state(KEY, Self::default)
            .as_deref()
            .cloned()
            .unwrap_or_default()
    }

    pub fn top(&self) -> Option<ScopeId> {
        self.0.borrow().iter().rev().find_map(|&(id, drawer)| {
            (drawer.can_handle_back() && is_scope_active(id)).then_some(id)
        })
    }

    pub fn listener(self, drawer: DrawerController) -> impl View {
        let open = Memo::new(move || drawer.can_handle_back());
        Show::new(open, move || {
            let id = current_scope_id();
            self.0.borrow_mut().push((id, drawer));
            let registered = self.clone();
            on_cleanup(move || registered.0.borrow_mut().retain(|&(scope, _)| scope != id));
            let order = self.clone();
            Node::new()
                .style(TypedStyle::new().display(Display::None))
                .global_key_target(true)
                .on_key(InteractionEvent::KeyDown, move |cx| {
                    let e = cx.event();
                    if !is_close_request_key(e.key())
                        || e.is_composing()
                        || e.repeat()
                        || e.alt()
                        || e.ctrl()
                        || e.meta()
                        || e.shift()
                        || order.top() != Some(id)
                        || store_has_close_owning_overlay(cx.store())
                    {
                        return;
                    }
                    cx.stop_propagation();
                    cx.prevent_default();
                    drawer.close();
                })
        })
    }
}
