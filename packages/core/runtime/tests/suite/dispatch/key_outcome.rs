//! `SurfaceRuntime::dispatch_events_with_outcome` maps the app's [`KeyOutcome`] to a
//! [`Disposition`] and never synthesizes a `ContextMenu` for a `ContextMenu` / `Shift+F10` key
//! down the app prevented, on both app-dispatch paths (with and without `DefaultAction`s).

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, KeyOutcome, NodeId, SurfaceId,
    TimestampUs, ValidatedEvent, ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Interaction, Layout};
use nv_runtime::{
    AppFrame, DefaultAction, Disposition, RuntimeApp, RuntimeBuilder, RuntimeInputCtx,
    SurfaceRuntime, KEY_DOWN,
};

/// Reports `outcome` for every `KeyDown` (dirty when `dirty`) and counts `ContextMenu` events.
struct KeyApp {
    store: NodeStore,
    changes: ChangeSet,
    rendered: bool,
    outcome: Rc<Cell<KeyOutcome>>,
    dirty: Rc<Cell<bool>>,
    context_menus: Rc<Cell<u32>>,
    key_outcome: KeyOutcome,
}

impl RuntimeApp for KeyApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if std::mem::replace(&mut self.rendered, true) {
            return AppFrame::Clean;
        }
        AppFrame::Direct { changes: &self.changes }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut dirty = false;
        self.key_outcome = KeyOutcome::Consumed;
        for ev in events.iter() {
            match ev.interaction() {
                Some(InteractionEvent::KeyDown) => {
                    self.key_outcome = self.outcome.get();
                    dirty |= self.dirty.get();
                }
                Some(InteractionEvent::ContextMenu) => {
                    self.context_menus.set(self.context_menus.get() + 1);
                    dirty = true;
                }
                _ => {}
            }
        }
        dirty
    }

    fn take_key_outcome(&mut self) -> KeyOutcome {
        std::mem::take(&mut self.key_outcome)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

struct PassThrough;
impl<'a> DefaultAction<RuntimeInputCtx<'a>> for PassThrough {
    fn run(&mut self, _: &ValidatedEvent<'_>, _: &mut RuntimeInputCtx<'a>) -> Disposition {
        Disposition::PassThrough
    }
}

struct Harness {
    rt: SurfaceRuntime,
    item: NodeId,
    outcome: Rc<Cell<KeyOutcome>>,
    dirty: Rc<Cell<bool>>,
    context_menus: Rc<Cell<u32>>,
}

fn mount(with_default_action: bool) -> Harness {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let item = tx.create();
        tx.edit::<Layout>(item).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Interaction>(item)
            .listeners(EventSet::default().with(InteractionEvent::KeyDown).with(InteractionEvent::ContextMenu));
        tx.set_children(NodeId::ROOT, &[item]);
        tx.commit_into(&mut changes);
        item
    };
    let (outcome, dirty, context_menus) = (Rc::new(Cell::new(KeyOutcome::Unconsumed)), Rc::new(Cell::new(false)), Rc::new(Cell::new(0)));
    let app = KeyApp {
        store,
        changes,
        rendered: false,
        outcome: Rc::clone(&outcome),
        dirty: Rc::clone(&dirty),
        context_menus: Rc::clone(&context_menus),
        key_outcome: KeyOutcome::Consumed,
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    if with_default_action {
        rt.add_default_action(KEY_DOWN, Box::new(PassThrough)).expect("add default action");
    }
    let _ = rt.tick(0.0).expect("initial tick");
    Harness { rt, item, outcome, dirty, context_menus }
}

impl Harness {
    fn key(&mut self, key: &str, shift: bool, outcome: KeyOutcome, dirty: bool) -> Disposition {
        self.outcome.set(outcome);
        self.dirty.set(dirty);
        let mut batch = EventBatchBuf::new();
        let flags = EventFlags::from_modifiers(false, false, shift, false, false);
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: self.item, timestamp: TimestampUs(1), key, code: "", flags, key_code: 0 });
        self.rt.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch").disposition
    }
}

#[test]
fn default_prevented_key_reports_consumed_prevent_default_dirty_or_not() {
    for with_default_action in [false, true] {
        let mut h = mount(with_default_action);
        for dirty in [false, true] {
            assert_eq!(h.key("a", false, KeyOutcome::DefaultPrevented, dirty), Disposition::ConsumedPreventDefault, "da={with_default_action} dirty={dirty}");
        }
        assert_eq!(h.key("a", false, KeyOutcome::Consumed, true), Disposition::Consumed);
        assert_eq!(h.key("a", false, KeyOutcome::Consumed, false), Disposition::PassThrough);
        assert_eq!(h.key("a", false, KeyOutcome::Unconsumed, true), Disposition::PassThrough);
    }
}

#[test]
fn a_batch_of_context_menu_keys_opens_one_menu() {
    for with_default_action in [false, true] {
        let mut h = mount(with_default_action);
        h.outcome.set(KeyOutcome::Unconsumed);
        let mut batch = EventBatchBuf::new();
        for (ts, key) in [(1, "ContextMenu"), (2, "a"), (3, "ContextMenu")] {
            batch.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: h.item, timestamp: TimestampUs(ts), key, code: "", flags: EventFlags::EMPTY, key_code: 0 });
        }
        h.rt.dispatch_events_with_outcome(batch.as_validated()).expect("dispatch");
        assert_eq!(h.context_menus.get(), 1, "da={with_default_action}");
    }
}

#[test]
fn prevented_context_menu_key_never_synthesizes_context_menu() {
    for with_default_action in [false, true] {
        let mut h = mount(with_default_action);
        for (key, shift) in [("ContextMenu", false), ("F10", true)] {
            let before = h.context_menus.get();
            for dirty in [false, true] {
                let d = h.key(key, shift, KeyOutcome::DefaultPrevented, dirty);
                assert_eq!(d, Disposition::ConsumedPreventDefault, "{key} da={with_default_action} dirty={dirty}");
                assert_eq!(h.context_menus.get(), before, "{key} da={with_default_action} dirty={dirty}");
            }
            // An unclaimed key still opens the context menu (dirty or not), and a clean
            // `Consumed` one (an app reporting no outcome) does too.
            h.key(key, shift, KeyOutcome::Unconsumed, true);
            h.key(key, shift, KeyOutcome::Consumed, false);
            assert_eq!(h.context_menus.get(), before + 2, "{key} da={with_default_action}");
            // A dirty `Consumed` key (`stop_propagation()`) does not.
            h.key(key, shift, KeyOutcome::Consumed, true);
            assert_eq!(h.context_menus.get(), before + 2, "{key} da={with_default_action}");
        }
    }
}
