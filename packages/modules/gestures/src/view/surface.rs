//! The per-`ReactiveSurface` gesture registry ([`ViewGestures`]): every node's attached
//! gestures (merged into one `nv.gesture` row), their callbacks by recognizer slot, the
//! automatic `touch-action`, and callback dispatch for both engine placements:
//!
//! - **Stage 2** (an engine in the host scene: `RuntimeGestureEngine`, the web host): its
//!   `NV_TABLE_GESTURE` events reach each gesture node's raw listeners.
//! - **Stage 3** (a host without one): [`ViewGestures::on_input`] feeds the targeted pointer and
//!   trackpad events the gesture nodes subscribe to into a surface-local
//!   [`GestureEngineState`], and [`ViewGestures::on_frame`] runs its deadlines on the host's
//!   frame clock (`ReactiveSurface::tick`) — unless a host engine runs on this thread
//!   ([`host_engine_installed`]); the first Stage 2 event also switches it off for good (an app
//!   in its own dynamic library sees no host marker), so no callback fires twice.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, GestureEventKind, InteractionEvent, NodeId, NvGesturePhase,
    SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_engine::ext::frame::TickDemand;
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
use crate::compose::{GraphError, NodeGestures, TreePriority};
use crate::engine::{
    GestureCommandQueue, GestureEngineState, GestureHost, GestureStateManager,
    host_engine_installed,
};
use crate::graph::GestureGraphRes;
use crate::events::GestureEvent;
use crate::recognizer::Recognizer;
use crate::table::{GestureTable, GestureTableValue, derived_touch_action};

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

/// The gestures attached to one node and their callbacks (a per-surface side table, like the
/// view's listener registry; the node's store row is the flat `nv.gesture` pair).
#[derive(Default)]
struct AttachedGestures {
    entries: Vec<Entry>,
    slots: Vec<Slot>,
    /// The `touch-action` this registry wrote (cleared once the app set its own).
    auto_touch: Option<TouchAction>,
    /// `manual_touch_action` markers: the app owns the node's `touch-action`.
    manual_touch: u32,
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
    nodes: NodeSlotTable<AttachedGestures>,
    /// The surface's root trait store: its `ContainerSize` is the viewport the host reported.
    traits: Option<ReactiveTraitStore>,
    next_entry: u32,
    /// The host scene's engine emitted events (a host whose engine holds no
    /// `HostEngineMark` on this thread, such as an app built as a separate dynamic library).
    stage2: bool,
    /// Commands for a host engine that published no queue go nowhere.
    inert: GestureCommandQueue,
    local: GestureEngineState,
    out: EventBatchBuf,
}

/// The gesture registry of one `ReactiveSurface` (see the module docs).
#[derive(Default)]
pub(crate) struct ViewGestures {
    inner: RefCell<Inner>,
}

/// Runs `f` inside `scope`, routing a panic to its error boundary.
pub(super) fn invoke(scope: ScopeId, f: impl FnOnce()) {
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

impl AttachedGestures {
    /// The node's compiled `nv.gesture` row (`None` without gestures).
    fn compile(&self) -> Result<Option<GestureTableValue>, GraphError> {
        if self.entries.is_empty() {
            return Ok(None);
        }
        let mut gestures = self.entries.iter().fold(NodeGestures::new(), |g, e| {
            let spec = e.gesture.spec();
            match e.priority {
                TreePriority::Default => g.gesture(spec),
                TreePriority::High => g.high_priority_gesture(spec),
                TreePriority::Simultaneous => g.simultaneous_gesture(spec),
            }
        });
        if self.manual_touch > 0 {
            gestures = gestures.manual_touch_action();
        }
        gestures.compile().map(Some)
    }

    /// Writes `compiled` (the row, the slot table and the automatic `touch-action`). A new
    /// graph cancels every recognizer of the old one in the engine, so the slots that were
    /// mid-gesture go to `cut` (their `on_finalize(false)`) and the old graph's late terminal
    /// events find no live slot.
    fn install(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        compiled: Option<GestureTableValue>,
        cut: &mut Vec<Rc<Handlers>>,
    ) {
        let store = tx.store();
        let same_graph = compiled.as_ref().and_then(GestureTableValue::view).is_some_and(|new| {
            store
                .try_row::<GestureTable>(node)
                .and_then(|r| store.resource::<GestureGraphRes>(r.graph()))
                .is_some_and(|old| old == new)
        });
        let old = core::mem::take(&mut self.slots);
        if !same_graph {
            cut.extend(old.iter().filter(|s| s.live).map(|s| Rc::clone(&s.handlers)));
        }
        let derived = match compiled {
            Some(value) => {
                value.write(tx, node);
                for e in &self.entries {
                    collect_slots(&e.gesture, &Handlers::default(), e, &mut self.slots);
                }
                if same_graph {
                    for (new, old) in self.slots.iter_mut().zip(&old) {
                        new.live = old.live;
                    }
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
        // The app's own `touch-action` (a style, a class, `manual_touch_action`) wins; ours
        // follows the gestures and is withdrawn once the app takes over.
        let ours = Some(current) == self.auto_touch;
        if ours || (current == TouchAction::AUTO && self.manual_touch == 0) {
            let target = if self.manual_touch > 0 {
                TouchAction::AUTO
            } else {
                derived
            };
            if current != target {
                tx.set(node, Interaction::TOUCH_ACTION, target);
            }
            self.auto_touch = (target != TouchAction::AUTO).then_some(target);
        } else {
            self.auto_touch = None;
        }
    }

    /// Recompiles after a change, keeping the previous gestures when the change does not
    /// compile (`false`).
    fn resync(&mut self, tx: &mut Transaction<'_>, node: NodeId, cut: &mut Vec<Rc<Handlers>>) -> bool {
        match self.compile() {
            Ok(compiled) => {
                self.install(tx, node, compiled, cut);
                true
            }
            Err(e) => {
                // An out-of-range configuration (`min_pointers(0)`, a NaN distance, ...) is a
                // programming error; release builds keep the node's other gestures.
                debug_assert!(false, "gestures of {node:?} do not compile: {e:?}");
                false
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.manual_touch == 0
    }
}

/// Runs the finalizers of gestures cut mid-gesture.
fn finalize(cut: Vec<Rc<Handlers>>) {
    for h in cut {
        h.finalize_with(false);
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

    /// Attaches `gesture` to `node`, returning its entry id and what it needs (`None`: it does
    /// not compile; the node keeps its other gestures).
    pub(crate) fn attach(
        &self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        priority: TreePriority,
        gesture: Gesture,
        scope: ScopeId,
    ) -> Option<(u32, Needs)> {
        let mut needs = Needs::default();
        needs_of(&gesture, &mut needs);
        let mut cut = Vec::new();
        let attached = {
            let mut inner = self.inner.borrow_mut();
            inner.next_entry = inner.next_entry.wrapping_add(1);
            let id = inner.next_entry;
            let rec = inner.nodes.get_or_insert_with(node, AttachedGestures::default)?;
            rec.entries.push(Entry {
                id,
                priority,
                gesture,
                scope,
            });
            let ok = rec.resync(tx, node, &mut cut);
            if !ok {
                rec.entries.pop();
                if rec.is_empty() {
                    let _ = inner.nodes.remove(node);
                }
            }
            ok.then_some((id, needs))
        };
        finalize(cut);
        attached
    }

    /// Detaches entry `id` from `node` (`tx` is `None` outside a surface transaction or once the
    /// node is gone), running `on_finalize(false)` for the recognizers caught mid-gesture: the
    /// entry's own, and, as the node's graph changes, every other one.
    pub(crate) fn detach(&self, tx: Option<&mut Transaction<'_>>, node: NodeId, id: u32) {
        let mut cut = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            let Some(rec) = inner.nodes.get_mut(node) else {
                return;
            };
            rec.entries.retain(|e| e.id != id);
            let synced = match tx {
                Some(tx) if tx.store().is_live(node) => rec.resync(tx, node, &mut cut),
                _ => false,
            };
            if !synced {
                cut.extend(
                    rec.slots
                        .iter()
                        .filter(|s| s.entry == id && s.live)
                        .map(|s| Rc::clone(&s.handlers)),
                );
                rec.slots.retain(|s| s.entry != id);
            }
            if rec.is_empty() {
                let _ = inner.nodes.remove(node);
            }
        }
        // The gesture's scope may be disposing: its finalizers run directly (scope disposal
        // isolates their panics).
        finalize(cut);
    }

    /// Adds (`true`) or removes a `manual_touch_action` marker on `node`.
    pub(crate) fn mark_manual_touch(&self, tx: Option<&mut Transaction<'_>>, node: NodeId, on: bool) {
        let mut cut = Vec::new();
        {
            let mut inner = self.inner.borrow_mut();
            let Some(rec) = inner.nodes.get_or_insert_with(node, AttachedGestures::default) else {
                return;
            };
            rec.manual_touch = if on {
                rec.manual_touch + 1
            } else {
                rec.manual_touch.saturating_sub(1)
            };
            if let Some(tx) = tx.filter(|tx| tx.store().is_live(node)) {
                rec.resync(tx, node, &mut cut);
            }
            if rec.is_empty() {
                let _ = inner.nodes.remove(node);
            }
        }
        finalize(cut);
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
            let phase = ev.common().phase;
            // Every gesture starts with `Began`, once: anything else for a slot that is not live
            // is a late event of a graph the node replaced (its slots already finalized), and a
            // `Began` for a live slot repeats what Stage 3 reported for the same sample before
            // the first Stage 2 event of the batch switched it off.
            let Some(s) = inner
                .nodes
                .get_mut(node)
                .and_then(|r| r.slots.get_mut(usize::from(slot)))
                .filter(|s| entry.is_none_or(|e| e == s.entry))
                .filter(|s| s.live != (phase == NvGesturePhase::Began))
            else {
                return;
            };
            s.live = terminal(phase).is_none();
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
                // The host scene recognizes: the local engine stands down for good.
                inner.stage2 = true;
                inner.local.reset();
            }
            // Looked up per event: the host may replace its engine (and queue) at any time.
            GestureCommandQueue::published(ev.surface()).unwrap_or_else(|| inner.inert.clone())
        };
        self.dispatch(node, slot, &g, Some(entry), queue);
    }

    /// Whether the surface-local engine recognizes: gestures are attached and neither a host
    /// engine on this thread nor the host scene's events showed one runs.
    fn stage3(inner: &Inner) -> bool {
        !inner.stage2 && !inner.nodes.is_empty() && !host_engine_installed()
    }

    /// A targeted interaction event (Stage 3): pointer and trackpad samples drive the local
    /// engine until the host scene shows it runs one. Deadlines (long press, double-tap
    /// windows) arm and fire on the frame clock ([`Self::on_frame`]). Returns `true` when
    /// gesture callbacks ran.
    pub(crate) fn on_input(&self, store: &NodeStore, ev: &ValidatedEvent<'_>) -> bool {
        if !Self::stage3(&self.inner.borrow()) {
            return false;
        }
        let Some(sample) = sample_of(ev) else {
            return false;
        };
        let hit = Some(ev.node()).filter(|n| !n.is_null());
        self.drive(store, ev.surface(), |local, host, out| {
            host.hit = hit;
            match &sample {
                Sample::Pointer(s) => local.on_pointer(host, s, out),
                Sample::Trackpad(t) => local.on_trackpad(host, t, out),
            }
            host.hit = None;
        })
    }

    /// A frame at frame-clock `now_ms` (Stage 3): arms the deadlines the last samples set and
    /// fires the due ones. Returns `true` when gesture callbacks ran.
    pub(crate) fn on_frame(&self, store: &NodeStore, surface: SurfaceId, now_ms: u64) -> bool {
        if !Self::stage3(&self.inner.borrow()) {
            return false;
        }
        self.drive(store, surface, |local, host, out| local.tick(host, now_ms, out))
    }

    /// The frame the Stage 3 engine needs next at `now_ms` (`Idle` while it does not recognize).
    pub(crate) fn frame_demand(&self, now_ms: u64) -> TickDemand {
        let inner = self.inner.borrow();
        if Self::stage3(&inner) {
            inner.local.demand(now_ms)
        } else {
            TickDemand::Idle
        }
    }

    /// Runs `step` on the local engine, then the callbacks of the gestures it reported and the
    /// commands those callbacks queued. Returns `true` when callbacks ran.
    fn drive(
        &self,
        store: &NodeStore,
        surface: SurfaceId,
        step: impl FnOnce(&mut GestureEngineState, &mut ViewHost<'_>, &mut EventBatchBuf),
    ) -> bool {
        let host = |inner: &Inner| ViewHost {
            store,
            surface,
            hit: None,
            viewport: inner.viewport(),
        };
        let mut out = {
            let mut inner = self.inner.borrow_mut();
            let mut host = host(&inner);
            let inner = &mut *inner;
            let mut out = core::mem::take(&mut inner.out);
            out.clear();
            step(&mut inner.local, &mut host, &mut out);
            out
        };
        let mut ran = false;
        for _ in 0..MAX_COMMAND_ROUNDS {
            let queue = self.inner.borrow().local.commands();
            for g in out.as_validated().iter() {
                if let (Some(e), Some(slot)) = (GestureEvent::decode(&g), g.gesture_slot()) {
                    self.dispatch(g.node(), slot, &e, None, queue.clone());
                    ran = true;
                }
            }
            out.clear();
            if !queue.is_pending() {
                break;
            }
            let mut inner = self.inner.borrow_mut();
            let mut host = host(&inner);
            inner.local.apply_commands(&mut host, &mut out);
        }
        out.clear();
        self.inner.borrow_mut().out = out;
        ran
    }
}
