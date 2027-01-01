//! Per-node attached gesture graph records, Stage 3 host adapter, and event sample decoding.

use std::rc::Rc;

use nativeview_abi::{
    EventFlags, GestureEventKind, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample, TrackpadSample};
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerKey, PointerType};
use nativeview_reactive::ScopeId;
use nativeview_store::{NodeStore, Transaction};
use nativeview_tables::tables::{Interaction, TouchAction};

use super::gesture::{Gesture, Tree};
use super::handlers::Handlers;
use crate::compose::{GraphError, NodeGestures, TreePriority};
use crate::engine::GestureHost;
use crate::graph::GestureGraphRes;
use crate::recognizer::Recognizer;
use crate::table::{GestureTable, GestureTableValue, derived_touch_action};

/// One attached gesture (`.gesture(...)` and friends).
pub(super) struct Entry {
    pub(super) id: u32,
    pub(super) priority: TreePriority,
    pub(super) gesture: Gesture,
    pub(super) scope: ScopeId,
}

/// One recognizer slot of a node's compiled graph.
pub(super) struct Slot {
    pub(super) entry: u32,
    pub(super) scope: ScopeId,
    pub(super) handlers: Rc<Handlers>,
    /// Between `Began` and `End` / `Failed` / `Cancelled`.
    pub(super) live: bool,
}

/// The gestures attached to one node and their callbacks (a per-surface side table, like the
/// view's listener registry; the node's store row is the flat `nv.gesture` pair).
#[derive(Default)]
pub(super) struct AttachedGestures {
    pub(super) entries: Vec<Entry>,
    pub(super) slots: Vec<Slot>,
    /// The `touch-action` this registry wrote (cleared once the app set its own).
    auto_touch: Option<TouchAction>,
    /// `manual_touch_action` markers: the app owns the node's `touch-action`.
    pub(super) manual_touch: u32,
}

/// What one attached gesture needs from the host.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Needs {
    /// `GestureEventKind` bits of its recognizers.
    pub(crate) kinds: u8,
    /// A pinch or rotation (trackpad samples).
    pub(crate) trackpad: bool,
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

pub(super) fn needs_of(g: &Gesture, n: &mut Needs) {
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
        // Temporary suppression belongs to the active gesture. Compare and
        // update the same underlying policy, even when both resolve to NONE.
        let current = tx
            .store()
            .try_row::<Interaction>(node)
            .map_or(TouchAction::AUTO, |r| r.authored_touch_action());
        let ours = Some(current) == self.auto_touch;
        if ours || (current == TouchAction::AUTO && self.manual_touch == 0) {
            let target = if self.manual_touch > 0 { TouchAction::AUTO } else { derived };
            if current != target {
                tx.set(node, Interaction::TOUCH_ACTION, target);
            }
            self.auto_touch = (target != TouchAction::AUTO).then_some(target);
        } else {
            self.auto_touch = None;
        }
    }

    pub(super) fn resync(
        &mut self,
        tx: &mut Transaction<'_>,
        node: NodeId,
        cut: &mut Vec<Rc<Handlers>>,
    ) -> bool {
        match self.compile() {
            Ok(compiled) => {
                self.install(tx, node, compiled, cut);
                true
            }
            Err(e) => {
                debug_assert!(false, "gestures of {node:?} do not compile: {e:?}");
                false
            }
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.manual_touch == 0
    }
}

/// Runs the finalizers of gestures cut mid-gesture.
pub(super) fn finalize(cut: Vec<Rc<Handlers>>) {
    for h in cut {
        h.finalize_with(false);
    }
}

/// One active Stage 3 contact: remembers its down target so asynchronous take-overs (e.g.
/// `LongPress` firing on the frame clock) still know which node was dragged or pressed.
#[derive(Clone, Copy)]
pub(super) struct ActiveContact {
    pub(super) key: PointerKey,
    pub(super) down_node: NodeId,
    /// The node whose gesture took it.
    pub(super) taken_by: Option<NodeId>,
    /// Who had claimed it at the last sample before that.
    pub(super) before: Option<NodeId>,
}

/// The Stage 3 engine's view of the surface: the targeted event's node is the hit; nothing
/// arbitrates with host scrolling (the host's own arenas run before the app sees the samples).
pub(super) struct ViewHost<'a> {
    pub(super) store: &'a NodeStore,
    pub(super) surface: SurfaceId,
    pub(super) hit: Option<NodeId>,
    pub(super) viewport: [f32; 2],
    pub(super) contacts: &'a mut [Option<ActiveContact>; MAX_ACTIVE_POINTERS],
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
    fn take_over(&mut self, key: PointerKey, node: NodeId, _timestamp: TimestampUs) {
        if let Some(contact) = self
            .contacts
            .iter_mut()
            .flatten()
            .find(|c| c.key == key)
        {
            contact.taken_by = Some(node);
            return;
        }
        if let Some(down_node) = self.hit
            && !down_node.is_null()
            && let Some(slot) = self.contacts.iter_mut().find(|s| s.is_none())
        {
            *slot = Some(ActiveContact {
                key,
                down_node,
                taken_by: Some(node),
                before: None,
            });
        }
    }
}

pub(super) enum Sample {
    Pointer(PointerSample),
    Trackpad(TrackpadSample),
}

pub(super) fn sample_of(ev: &ValidatedEvent<'_>) -> Option<Sample> {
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
