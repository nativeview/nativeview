//! Observe focus at a subtree boundary without relying on Focus or Blur bubbling.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, NodeId, ValidatedEvent};
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_engine::semantics::{is_subtree_inert, is_within_subtree};
use nativeview_reactive::{Callback, current_scope_id, on_cleanup_in_scope};
use nativeview_tables::tables::Interaction;
use nativeview_view::{Modifier, MountCx, ViewInputCtx};

struct Watch {
    root: NodeId,
    active: Cell<Option<NodeId>>,
    change: Callback<bool>,
}

#[derive(Default)]
struct Watches {
    entries: RefCell<Vec<Watch>>,
}

struct Observer(Rc<Watches>);

impl InputInterceptor<ViewInputCtx<'_>> for Observer {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'_>) -> Disposition {
        let target = ev.node();
        let entering = ev.interaction() == Some(InteractionEvent::Focus);
        if entering && is_subtree_inert(cx.store(), target) {
            return Disposition::PassThrough;
        }
        for watch in self.0.entries.borrow().iter() {
            if !entering && watch.active.get() != Some(target) {
                continue;
            }
            let inside = entering && is_within_subtree(cx.store(), target, watch.root);
            if watch.active.replace(inside.then_some(target)).is_some() != inside {
                cx.mark_changed();
                let _ = watch.change.try_call(inside);
            }
        }
        Disposition::PassThrough
    }
}

/// Modifier that observes focus entering or leaving a subtree boundary without relying on
/// `Focus` or `Blur` event bubbling.
pub struct FocusWithin(
    /// Callback invoked with `true` when focus enters the subtree and `false` when it leaves.
    pub Callback<bool>,
);

impl Modifier for FocusWithin {
    fn apply(self, cx: &mut MountCx<'_>, root: NodeId) {
        const KEY: u64 = Key64::of("nv.ui.focus_within").0;
        let Some(watches) = cx.surface_state(KEY, Watches::default) else {
            return;
        };
        let observer = Observer(Rc::clone(&watches));
        let kinds = InputKinds::EMPTY
            .with(InteractionEvent::Focus)
            .with(InteractionEvent::Blur);
        cx.ensure_input_interceptor(KEY, kinds, InputPriority::NORMAL, move || {
            Box::new(observer)
        });
        cx.subscribe_event_passive::<Interaction>(root, InteractionEvent::Focus, false);
        cx.subscribe_event_passive::<Interaction>(root, InteractionEvent::Blur, false);
        let scope = cx.node_scope(root).unwrap_or_else(current_scope_id);
        watches.entries.borrow_mut().push(Watch {
            root,
            active: Cell::new(None),
            change: self.0,
        });
        on_cleanup_in_scope(scope, move || {
            watches
                .entries
                .borrow_mut()
                .retain(|watch| watch.root != root);
        });
    }
}
