//! Surface-scoped ordering for transient drawer close targets.

use nativeview_abi::{InteractionEvent, is_close_request_key};
use nativeview_reactive::{
    Memo, ScopeId, Signal, current_scope_id, is_scope_active, on_cleanup, parent_scope_of,
    try_use_context,
};
use nativeview_store::NodeStore;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::Display;
use nativeview_view::{Modifier, MountCx, Node, Show, View};
use std::{cell::RefCell, rc::Rc};

use super::DrawerController;
use crate::view_ui::back::{Overlays, Preview};

/// Global keys normally dispatch in registration order. A displayed router
/// modal owns Back before an overlay drawer, then the active stack handles it.
#[derive(Clone, Copy)]
enum Layer {
    Modal(Signal<u64>),
    Drawer(DrawerController),
}

#[derive(Default)]
struct Layers {
    entries: Vec<(ScopeId, Layer)>,
    scratch: Vec<usize>,
}

#[derive(Clone, Default)]
pub(crate) struct BackLayers(Rc<RefCell<Layers>>);

/// Register the actual modal view, including modals opened after a drawer.
pub(crate) struct ModalBack(pub Signal<u64>);

impl Modifier for ModalBack {
    fn apply(self, cx: &mut MountCx<'_>, _: nativeview_store::NodeId) {
        if try_use_context::<Preview>().is_none() {
            BackLayers::for_surface(cx).register(current_scope_id(), Layer::Modal(self.0));
        }
    }
}

impl BackLayers {
    pub fn for_surface(cx: &mut MountCx<'_>) -> Self {
        const KEY: u64 = nativeview_hash::xxh64(b"nativeview.router.back-layers", 0);
        cx.surface_state(KEY, Self::default)
            .as_deref()
            .cloned()
            .unwrap_or_default()
    }

    pub(in crate::view_ui) fn overlays<'a>(&self, store: &'a NodeStore) -> Overlays<'a> {
        Overlays::new(store, &mut self.0.borrow_mut().scratch)
    }

    fn register(&self, id: ScopeId, layer: Layer) {
        self.0.borrow_mut().entries.push((id, layer));
        let layers = self.clone();
        on_cleanup(move || layers.0.borrow_mut().entries.retain(|&(scope, _)| scope != id));
    }

    fn top(&self) -> Option<(ScopeId, Layer)> {
        let mut overlay = None;
        for &(id, layer) in self.0.borrow().entries.iter().rev() {
            if !is_scope_active(id) {
                continue;
            }
            match layer {
                Layer::Modal(rev) if rev.is_alive() => return Some((id, layer)),
                Layer::Drawer(d) if overlay.is_none() && d.can_handle_back() => {
                    overlay = Some((id, layer))
                }
                _ => {}
            }
        }
        overlay
    }

    fn contains(layer: ScopeId, scope: ScopeId) -> bool {
        std::iter::successors(Some(scope), |s| parent_scope_of(*s)).any(|s| s == layer)
    }

    /// The panel may contain its own swipeable stack. Only the background
    /// behind the active drawer or routed modal must yield the drag.
    pub fn allows_pointer(&self, scope: ScopeId) -> bool {
        self.top().is_none_or(|(layer, _)| Self::contains(layer, scope))
    }

    /// A drawer owns system Back until closed. A modal gives its own
    /// children first refusal, then its presenting router can dismiss it.
    pub fn allows_back(&self, scope: ScopeId, owner: Option<Signal<u64>>) -> bool {
        match self.top() {
            Some((modal, Layer::Modal(router))) => owner == Some(router) || Self::contains(modal, scope),
            Some((_, Layer::Drawer(_))) => false,
            None => true,
        }
    }

    pub fn listener(self, drawer: DrawerController, panel: ScopeId) -> impl View {
        let preview = try_use_context::<Preview>().is_some();
        let open = Memo::new(move || !preview && drawer.can_handle_back());
        Show::new(open, move || {
            self.register(panel, Layer::Drawer(drawer));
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
                        || order.top().map(|(scope, _)| scope) != Some(panel)
                        || order.overlays(cx.store()).blocks_back(cx.current_target())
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
