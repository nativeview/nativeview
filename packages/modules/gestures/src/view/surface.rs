//! The per-`ReactiveSurface` gesture registry ([`ViewGestures`]): every node's attached
//! gestures (merged into one `nv.gesture` row), their callbacks by recognizer slot, the
//! automatic `touch-action`, and callback dispatch for both engine placements:
//!
//! - **Stage 2** (an engine in the host scene: `RuntimeGestureEngine`, the web host): its
//!   `NV_TABLE_GESTURE` events reach each gesture node's raw listeners.
//! - **Stage 3** (a host without one): [`ViewGestures::on_input`] feeds the targeted pointer and
//!   trackpad events the gesture nodes subscribe to into a surface-local
//!   [`GestureEngineState`]. The first Stage 2 event switches it off for good, so no callback
//!   fires twice.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, GestureEventKind, InteractionEvent, NodeId, SurfaceId,
    TimestampUs, ValidatedEvent,
};
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample, TrackpadSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_interop::traits::{ContainerSize, ReactiveTraitStore, use_trait_store};
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, in_scope, is_scope_alive, is_scope_faulted, throw_error,
};
use nativeview_store::{NodeSlotTable, NodeStore, Transaction};
use nativeview_tables::tables::{Interaction, TouchAction};

use super::gesture::{Gesture, Tree};
use super::handlers::{Handlers, terminal};
use crate::compose::{NodeGestures, TreePriority};
use crate::engine::{GestureCommandQueue, GestureEngineState, GestureHost, GestureStateManager};
use crate::events::GestureEvent;
use crate::recognizer::Recognizer;
use crate::table::{GestureTable, derived_touch_action};

/// Commands a Stage 3 dispatch applies before it returns (callbacks queueing commands from
/// callbacks of those commands' events stop here).
const MAX_COMMAND_ROUNDS: usize = 4;

/// One attached gesture (`.gesture(...)` and friends).
struct Entry {
    id: u32,
    priority: TreePriority,
    gesture: Gesture,
    scope: ScopeId,
}

/// One recognizer slot of a node's compiled graph.
struct Slot {
    entry: u32,
    scope: ScopeId,
    handlers: Rc<Handlers>,
    /// Between `Began` and `End` / `Failed` / `Cancelled`.
    live: bool,
}

#[derive(Default)]
struct NodeRecord {
    entries: Vec<Entry>,
    slots: Vec<Slot>,
    /// The `touch-action` this registry wrote (cleared once the app set its own).
    auto_touch: Option<TouchAction>,
}

/// What one attached gesture needs from the host.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Needs {
    /// `GestureEventKind` bits of its recognizers.
    pub(crate) kinds: u8,
    /// A pinch or rotation (trackpad samples).
    pub(crate) trackpad: bool,
}

#[derive(Default)]
struct Inner {
    nodes: NodeSlotTable<NodeRecord>,
    /// The surface's root trait store: its `ContainerSize` is the viewport the host reported.
    traits: Option<ReactiveTraitStore>,
    next_entry: u32,
    /// The host scene runs an engine (its events arrived).
    stage2: bool,
    stage2_queue: Option<GestureCommandQueue>,
    local: GestureEngineState,
    out: EventBatchBuf,
}

/// The gesture registry of one `ReactiveSurface` (see the module docs).
#[derive(Default)]
pub(crate) struct ViewGestures {
    inner: RefCell<Inner>,
}

/// Runs `f` inside `scope`, routing a panic to its error boundary.
fn invoke(scope: ScopeId, f: impl FnOnce()) {
    if !is_scope_alive(scope) || is_scope_faulted(scope) {
        return;
    }
    if let Err(e) = catch_boundary_panic(|| in_scope(scope, f)) {
        in_scope(scope, || throw_error(e));
    }
}

fn kind_of(r: &Recognizer) -> GestureEventKind {
    match r {
        Recognizer::Tap(_) => GestureEventKind::Tap,
        Recognizer::LongPress(_) => GestureEventKind::LongPress,
        Recognizer::Pan(_) => GestureEventKind::Pan,
        Recognizer::Swipe(_) => GestureEventKind::Swipe,
        Recognizer::Pinch(_) => GestureEventKind::Pinch,
        Recognizer::Rotate(_) => GestureEventKind::Rotate,
        Recognizer::Manual(_) => GestureEventKind::StateChange,
        Recognizer::Custom(_) => GestureEventKind::Custom,
    }
}

fn needs_of(g: &Gesture, n: &mut Needs) {
    match &g.tree {
        Tree::Leaf(r) => {
            n.kinds |= 1 << kind_of(r) as u8;
            n.trackpad |= matches!(r, Recognizer::Pinch(_) | Recognizer::Rotate(_));
        }
        Tree::Group(_, children) => children.iter().for_each(|c| needs_of(c, n)),
    }
}

/// Appends `g`'s recognizer slots (depth first, the order `NodeGestures::compile` numbers them)
/// with their own callbacks followed by the ones their compositions add.
fn collect_slots(g: &Gesture, inherited: &Handlers, entry: &Entry, out: &mut Vec<Slot>) {
    let mut own = g.handlers.clone();
    own.extend(inherited);
    match &g.tree {
        Tree::Leaf(_) => out.push(Slot {
            entry: entry.id,
            scope: entry.scope,
            handlers: Rc::new(own),
            live: false,
        }),
        Tree::Group(_, children) => children
            .iter()
            .for_each(|c| collect_slots(c, &own, entry, out)),
    }
}

impl NodeRecord {
    /// Compiles every attached gesture into the node's `nv.gesture` row and slot table, and
    /// keeps the automatic `touch-action` in step.
    fn sync(&mut self, tx: &mut Transaction<'_>, node: NodeId) {
        self.slots.clear();
        let compiled = (!self.entries.is_empty())
            .then(|| {
                self.entries
                    .iter()
                    .fold(NodeGestures::new(), |g, e| {
                        let spec = e.gesture.spec();
                        match e.priority {
                            TreePriority::Default => g.gesture(spec),
                            TreePriority::High => g.high_priority_gesture(spec),
                            TreePriority::Simultaneous => g.simultaneous_gesture(spec),
                        }
                    })
                    .compile()
                    .inspect_err(|e| {
                        // An out-of-range configuration (`min_pointers(0)`, a NaN distance, ...)
                        // is a programming error; release builds attach nothing.
                        debug_assert!(false, "gestures of {node:?} do not compile: {e:?}");
                    })
                    .ok()
            })
            .flatten();
        let derived = match &compiled {
            Some(value) => {
                value.write(tx, node);
                for e in &self.entries {
                    collect_slots(&e.gesture, &Handlers::default(), e, &mut self.slots);
                }
                derived_touch_action(value.flags)
            }
            None => {
                if tx.store().has::<GestureTable>(node) {
                    tx.detach::<GestureTable>(node);
                }
                TouchAction::AUTO
            }
        };
        let current = tx
            .store()
            .try_row::<Interaction>(node)
            .map_or(TouchAction::AUTO, |r| r.touch_action());
        // The app's own `touch-action` (a style or class) wins; ours follows the gestures.
        if current == TouchAction::AUTO || Some(current) == self.auto_touch {
            if current != derived {
                tx.set(node, Interaction::TOUCH_ACTION, derived);
            }
            self.auto_touch = (derived != TouchAction::AUTO).then_some(derived);
        } else {
            self.auto_touch = None;
        }
    }
}

/// The Stage 3 engine's view of the surface: the targeted event's node is the hit; nothing
/// arbitrates with host scrolling (the host's own arenas run before the app sees the samples).
struct ViewHost<'a> {
    store: &'a NodeStore,
    surface: SurfaceId,
    hit: Option<NodeId>,
    viewport: [f32; 2],
}

impl GestureHost for ViewHost<'_> {
    fn store(&self) -> &NodeStore {
        self.store
    }
    fn surface(&self) -> SurfaceId {
        self.surface
    }
    fn hit(&self) -> Option<NodeId> {
        self.hit
    }
    fn viewport(&self) -> [f32; 2] {
        self.viewport
    }
    fn scroll_pending(&self, _key: PointerKey) -> bool {
        false
    }
    fn cancel_scroll(&mut self) {}
    fn cancel_context_menu(&mut self, _key: PointerKey) {}
    fn take_over(&mut self, _key: PointerKey, _timestamp: TimestampUs) {}
}

enum Sample {
    Pointer(PointerSample),
    Trackpad(TrackpadSample),
}

fn sample_of(ev: &ValidatedEvent<'_>) -> Option<Sample> {
    let phase = match ev.interaction()? {
        InteractionEvent::PointerDown => PointerPhase::Down,
        InteractionEvent::PointerMove => PointerPhase::Move,
        InteractionEvent::PointerUp => PointerPhase::Up,
        InteractionEvent::PointerCancel => PointerPhase::Cancel,
        InteractionEvent::Magnify | InteractionEvent::Rotate => {
            return TrackpadSample::from_event(ev).map(Sample::Trackpad);
        }
        _ => return None,
    };
    Some(Sample::Pointer(PointerSample {
        key: PointerKey::new(PointerType::try_from_u8(ev.pointer_type())?, ev.pointer_id()),
        phase,
        button: ev.pointer_button(),
        buttons: ev.pointer_buttons(),
        x: ev.x(),
        y: ev.y(),
        primary: ev.is_primary(),
        modifiers: EventFlags(ev.flags().0 & EventFlags::MOD_MASK.0),
        timestamp: ev.timestamp(),
        ext: ev.pointer_ext(),
    }))
}

impl Inner {
    /// The viewport the host last reported (`[0, 0]` before the first layout, or without a
    /// root trait store).
    fn viewport(&self) -> [f32; 2] {
        self.traits.as_ref().map_or([0.0; 2], |t| {
            let size = t.peek::<ContainerSize>();
            [size.width, size.height]
        })
    }
}

impl ViewGestures {
    /// Keeps the surface's root trait store (from the mounting scope's context) for the
    /// viewport custom recognizers see.
    pub(crate) fn bind_traits(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.traits.is_none() {
            inner.traits = use_trait_store();
        }
    }

    /// Attaches `gesture` to `node`, returning its entry id and what it needs.
    pub(crate) fn attach(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        priority: TreePriority,
        gesture: Gesture,
        scope: ScopeId,
    ) -> (u32, Needs) {
        let mut needs = Needs::default();
        needs_of(&gesture, &mut needs);
        let mut inner = self.inner.borrow_mut();
        inner.next_entry = inner.next_entry.wrapping_add(1);
        let id = inner.next_entry;
        let Some(rec) = inner.nodes.get_or_insert_with(node, NodeRecord::default) else {
            return (id, needs);
        };
        rec.entries.push(Entry {
            id,
            priority,
            gesture,
            scope,
        });
        rec.sync(tx, node);
        (id, needs)
    }

    /// Detaches entry `id` from `node` (`tx` is `None` while the node itself unmounts), running
    /// `on_finalize(false)` for its recognizers caught mid-gesture.
    pub(crate) fn detach(&self, tx: Option<&mut Transaction<'_>>, node: NodeId, id: u32) {
        let mut cut: Vec<Rc<Handlers>> = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            let Some(rec) = inner.nodes.get_mut(node) else {
                return;
            };
            cut.extend(
                rec.slots
                    .iter()
                    .filter(|s| s.entry == id && s.live)
                    .map(|s| Rc::clone(&s.handlers)),
            );
            rec.entries.retain(|e| e.id != id);
            match tx {
                Some(tx) if tx.store().is_live(node) => rec.sync(tx, node),
                _ => rec.slots.retain(|s| s.entry != id),
            }
            if rec.entries.is_empty() {
                let _ = inner.nodes.remove(node);
            }
        }
        // The gesture's scope is disposing: run its finalizers directly (scope disposal isolates
        // their panics).
        for h in cut {
            h.finalize_with(false);
        }
    }

    /// Runs the callbacks of `ev` (recognizer `slot` of `node`); `entry` limits them to one
    /// attached gesture (each gesture's own Stage 2 listener).
    fn dispatch(
        &self,
        node: NodeId,
        slot: u16,
        ev: &GestureEvent,
        entry: Option<u32>,
        queue: GestureCommandQueue,
    ) {
        let (scope, handlers) = {
            let mut inner = self.inner.borrow_mut();
            let Some(s) = inner
                .nodes
                .get_mut(node)
                .and_then(|r| r.slots.get_mut(usize::from(slot)))
                .filter(|s| entry.is_none_or(|e| e == s.entry))
            else {
                return;
            };
            s.live = terminal(ev.common().phase).is_none();
            (s.scope, Rc::clone(&s.handlers))
        };
        let manager = GestureStateManager::new(queue, node, slot);
        invoke(scope, || handlers.fire(ev, &manager));
    }

    /// A Stage 2 `NV_TABLE_GESTURE` event for attached gesture `entry` of `node`.
    pub(crate) fn on_stage2(&self, node: NodeId, entry: u32, ev: &ValidatedEvent<'_>) {
        let (Some(g), Some(slot)) = (GestureEvent::decode(ev), ev.gesture_slot()) else {
            return;
        };
        let queue = {
            let mut inner = self.inner.borrow_mut();
            if !inner.stage2 {
                // The host scene recognizes: the local engine stands down for good. Its engine
                // published its command queue before emitting (a host that publishes none
                // gets an inert queue).
                inner.stage2 = true;
                inner.local.reset();
                inner.stage2_queue =
                    Some(GestureCommandQueue::published(ev.surface()).unwrap_or_default());
            }
            inner.stage2_queue.clone().unwrap_or_default()
        };
        self.dispatch(node, slot, &g, Some(entry), queue);
    }

    /// A targeted interaction event (Stage 3): pointer and trackpad samples drive the local
    /// engine until the host scene shows it runs one. Deadlines (long press, double-tap windows)
    /// run on the timestamps of the samples that follow.
    pub(crate) fn on_input(&self, store: &NodeStore, ev: &ValidatedEvent<'_>) {
        let mut out = {
            let mut inner = self.inner.borrow_mut();
            if inner.stage2 || inner.nodes.is_empty() {
                return;
            }
            let Some(sample) = sample_of(ev) else {
                return;
            };
            let inner = &mut *inner;
            let now_ms = ev.timestamp().0 / 1_000;
            let mut out = core::mem::take(&mut inner.out);
            out.clear();
            let mut host = ViewHost {
                store,
                surface: ev.surface(),
                hit: None,
                viewport: inner.viewport(),
            };
            inner.local.tick(&mut host, now_ms, &mut out);
            host.hit = Some(ev.node()).filter(|n| !n.is_null());
            match &sample {
                Sample::Pointer(s) => inner.local.on_pointer(&mut host, s, &mut out),
                Sample::Trackpad(t) => inner.local.on_trackpad(&mut host, t, &mut out),
            }
            host.hit = None;
            // Arms the deadlines this sample set at its own time.
            inner.local.tick(&mut host, now_ms, &mut out);
            out
        };
        for _ in 0..MAX_COMMAND_ROUNDS {
            let queue = self.inner.borrow().local.commands();
            for g in out.as_validated().iter() {
                if let (Some(e), Some(slot)) = (GestureEvent::decode(&g), g.gesture_slot()) {
                    self.dispatch(g.node(), slot, &e, None, queue.clone());
                }
            }
            out.clear();
            if !queue.is_pending() {
                break;
            }
            let mut inner = self.inner.borrow_mut();
            let mut host = ViewHost {
                store,
                surface: ev.surface(),
                hit: None,
                viewport: inner.viewport(),
            };
            inner
                .local
                .tick(&mut host, ev.timestamp().0 / 1_000, &mut out);
        }
        out.clear();
        self.inner.borrow_mut().out = out;
    }
}
