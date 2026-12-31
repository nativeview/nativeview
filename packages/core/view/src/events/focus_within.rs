//! Learn about the focus in a part of the tree. `Focus` and `Blur` reach only the element itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, ValidatedEvent};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_engine::semantics::{is_subtree_inert, is_within_subtree};
use nativeview_reactive::{Callback, current_scope_id, on_cleanup_in_scope};
use nativeview_store::NodeId;
use nativeview_tables::tables::Interaction;

use super::ViewInputCtx;
use crate::context::MountCx;
use crate::modifier::Modifier;

/// Tells the callback which element in here has the focus, the one with this modifier included, and
/// `None` when the focus goes away. The element does not become a focus target by it.
pub struct FocusWithin(
    /// Hears of every move of the focus in here, into it and out of it.
    pub Callback<Option<NodeId>>,
);

struct Watch {
    root: NodeId,
    at: Cell<Option<NodeId>>,
    change: Callback<Option<NodeId>>,
}

#[derive(Default)]
struct Watches(RefCell<Vec<Rc<Watch>>>);

impl InputInterceptor<ViewInputCtx<'_>> for Rc<Watches> {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'_>) -> Disposition {
        let target = ev.node();
        let is_focus = ev.interaction() == Some(InteractionEvent::Focus);
        if is_focus && is_subtree_inert(cx.store(), target) {
            return Disposition::PassThrough;
        }
        let mut next = 0;
        loop {
            // The callback may add and remove watches.
            let watch = self.0.borrow().get(next).cloned();
            let Some(watch) = watch else { break };
            next += 1;
            let at = if is_focus {
                is_within_subtree(cx.store(), target, watch.root).then_some(target)
            } else {
                watch.at.get().filter(|&at| at != target)
            };
            if watch.at.replace(at) != at {
                cx.mark_changed();
                let _ = watch.change.try_call(at);
            }
        }
        Disposition::PassThrough
    }
}

impl Modifier for FocusWithin {
    fn apply(self, cx: &mut MountCx<'_>, root: NodeId) {
        const KEY: u64 = Key64::of("nv.view.focus_within").0;
        let Some(watches) = cx.surface_state(KEY, Watches::default) else { return };
        let kinds = InputKinds::EMPTY.with(InteractionEvent::Focus).with(InteractionEvent::Blur);
        cx.ensure_input_interceptor(KEY, kinds, InputPriority::NORMAL, || Box::new(Rc::clone(&watches)));
        // The Web tells about the focus only where somebody asks for it.
        cx.subscribe_event_passive::<Interaction>(root, InteractionEvent::Focus, false);
        cx.subscribe_event_passive::<Interaction>(root, InteractionEvent::Blur, false);
        let watch = Rc::new(Watch { root, at: Cell::new(None), change: self.0 });
        watches.0.borrow_mut().push(Rc::clone(&watch));
        let scope = cx.node_scope(root).unwrap_or_else(current_scope_id);
        on_cleanup_in_scope(scope, move || watches.0.borrow_mut().retain(|w| !Rc::ptr_eq(w, &watch)));
    }
}
