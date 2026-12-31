//! A focus ring (`:focus-visible`) shows when people came to an element with keys. A native host
//! only reports which element has the focus now. The runtime knows from the input before whether
//! that was a key, for the style and for the `focus_visible` flag that the app reads.

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, FocusMove, FrameId, InteractionEvent, KeyEventInput, NodeId, RawPointerInput, SurfaceId, TimestampUs,
    ValidatedEvents, NV_POINTER_TYPE_TOUCH,
};
use nativeview_layout::FocusTraverseFlags;
use nativeview_store::{ChangeSet, Length, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{Interaction, Layout, Responsive, Visual};
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

use super::incremental_publish::{read_words, VP};

/// `(node, focus_visible)` of every focus event that the app heard of.
type Heard = Arc<Mutex<Vec<(NodeId, bool)>>>;

/// Two buttons with a ring of three points for people who use keys.
struct Buttons {
    store: NodeStore,
    changes: ChangeSet,
    is_new: bool,
    heard: Heard,
}

impl RuntimeApp for Buttons {
    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut heard = self.heard.lock().expect("nobody panicked with it");
        let focus = events.iter().filter(|ev| ev.interaction() == Some(InteractionEvent::Focus));
        heard.extend(focus.map(|ev| (ev.node(), ev.focus_visible())));
        false
    }

    fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
        if std::mem::take(&mut self.is_new) {
            AppFrame::Direct { changes: &self.changes }
        } else {
            AppFrame::Clean
        }
    }
}

struct Session {
    rt: SurfaceRuntime,
    first: NodeId,
    second: NodeId,
    heard: Heard,
}

impl Session {
    fn new() -> Self {
        let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
        let mut tx = store.tx();
        let [first, second] = core::array::from_fn(|_| {
            let id = tx.create();
            tx.edit::<Layout>(id).width(Length::points(100.0)).height(Length::points(40.0));
            tx.edit::<Interaction>(id).focusable(true);
            let rule = StyleRule::new(RulePredicate::state(InteractionState::FOCUS_VISIBLE), RowPatch::new().outline_width(3.0));
            tx.edit::<Responsive>(id).style_rules(Some(&StyleRules::new(vec![rule])));
            tx.edit::<Visual>(id);
            id
        });
        tx.set_children(NodeId::ROOT, &[first, second]);
        tx.commit_into(&mut changes);
        let heard = Heard::default();
        let app = Buttons { store, changes, is_new: true, heard: Arc::clone(&heard) };
        let mut rt = RuntimeBuilder::new().viewport(VP).app(Box::new(app)).build();
        assert!(rt.tick(0.0).expect("two buttons"));
        Self { rt, first, second, heard }
    }

    fn send(&mut self, fill: impl FnOnce(&mut EventBatchBuf)) {
        let mut batch = EventBatchBuf::new();
        fill(&mut batch);
        self.rt.dispatch_events_with_outcome(batch.as_validated()).expect("events");
        self.rt.tick(0.0).expect("a frame");
    }

    fn has_ring(&self, id: NodeId) -> bool {
        let guard = self.rt.acquire_scene().expect("a scene");
        let words = read_words::<Visual>(guard.view(), id);
        words.is_some_and(|words| words[usize::from(Visual::OUTLINE_WIDTH.word())] == 3.0_f32.to_bits())
    }

    /// Which of the two buttons show a ring, and what the app heard since the last time.
    fn seen(&self) -> ([bool; 2], Vec<(NodeId, bool)>) {
        let heard = std::mem::take(&mut *self.heard.lock().expect("nobody panicked with it"));
        ([self.has_ring(self.first), self.has_ring(self.second)], heard)
    }
}

fn key(batch: &mut EventBatchBuf, key: &str) {
    batch.push_key_down(KeyEventInput {
        surface: SurfaceId::ROOT,
        node: NodeId::ROOT,
        timestamp: TimestampUs(1),
        key,
        code: "",
        flags: EventFlags::EMPTY,
        key_code: 0,
    });
}

fn finger(batch: &mut EventBatchBuf, event: InteractionEvent) {
    batch.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(2),
        event,
        x: 5.0,
        y: 5.0,
        pointer_id: 1,
        buttons: u16::from(event == InteractionEvent::PointerDown),
        pointer_type: NV_POINTER_TYPE_TOUCH,
        flags: EventFlags::EMPTY,
    });
}

/// What a native host reports: no word about how people came there.
fn focus(batch: &mut EventBatchBuf, id: NodeId) {
    batch.push_focus(SurfaceId::ROOT, id, TimestampUs(3));
}

#[test]
fn a_key_before_the_focus_shows_a_ring_and_a_finger_does_not() {
    let mut s = Session::new();
    let (first, second) = (s.first, s.second);
    s.send(|batch| focus(batch, first));
    assert_eq!(s.seen(), ([false, false], vec![(first, false)]), "nobody pressed a key");

    s.send(|batch| key(batch, "Tab"));
    s.send(|batch| focus(batch, second));
    assert_eq!(s.seen(), ([false, true], vec![(second, true)]), "Tab");

    s.send(|batch| finger(batch, InteractionEvent::PointerDown));
    s.send(|batch| finger(batch, InteractionEvent::PointerUp));
    s.send(|batch| focus(batch, first));
    assert_eq!(s.seen(), ([false, false], vec![(first, false)]), "a finger");

    s.send(|batch| key(batch, "ArrowDown"));
    s.send(|batch| focus(batch, second));
    assert_eq!(s.seen(), ([false, true], vec![(second, true)]), "the arrows of a remote control");
}

#[test]
fn the_order_inside_of_one_batch_counts() {
    let mut s = Session::new();
    let (first, second) = (s.first, s.second);
    s.send(|batch| {
        focus(batch, first);
        key(batch, "Tab");
        focus(batch, second);
    });
    assert_eq!(s.seen(), ([false, true], vec![(first, false), (second, true)]));
    s.send(|batch| {
        key(batch, "Tab");
        finger(batch, InteractionEvent::PointerDown);
        focus(batch, first);
    });
    assert_eq!(s.seen(), ([false, false], vec![(first, false)]));
}

#[test]
fn a_modifier_alone_gets_nobody_anywhere() {
    let mut s = Session::new();
    let (first, second) = (s.first, s.second);
    for name in ["Shift", "Control", "Alt", "Meta", "CapsLock"] {
        s.send(|batch| finger(batch, InteractionEvent::PointerDown));
        s.send(|batch| finger(batch, InteractionEvent::PointerUp));
        s.send(|batch| key(batch, name));
        for id in [first, second] {
            s.send(|batch| focus(batch, id));
            assert_eq!(s.seen(), ([false, false], vec![(id, false)]), "{name}");
        }
    }
}

/// GTK and others pass on only the keys that somebody listens for, but every host asks where Tab leads to.
#[test]
fn a_host_that_asks_for_the_next_element_does_so_for_a_key() {
    for (direction, has_ring) in [(FocusMove::Next, true), (FocusMove::Prev, true), (FocusMove::Down, true), (FocusMove::First, false)] {
        let mut s = Session::new();
        let first = s.first;
        s.send(|batch| finger(batch, InteractionEvent::PointerDown));
        s.send(|batch| finger(batch, InteractionEvent::PointerUp));
        let _ = s.rt.traverse_focus(None, direction, FocusTraverseFlags::NONE).expect("an answer");
        s.send(|batch| focus(batch, first));
        assert_eq!(s.seen(), ([has_ring, false], vec![(first, has_ring)]), "{direction:?}");
    }
}

/// A browser knows it better, and says so.
#[test]
fn a_host_that_says_it_itself_is_believed() {
    let mut s = Session::new();
    let first = s.first;
    s.send(|batch| finger(batch, InteractionEvent::PointerDown));
    s.send(|batch| batch.push_focus_with_flags(SurfaceId::ROOT, first, TimestampUs(3), EventFlags::FOCUS_VISIBLE));
    assert_eq!(s.seen(), ([true, false], vec![(first, true)]));
}

#[test]
fn from_the_second_time_on_a_marked_focus_allocates_nothing() {
    let mut s = Session::new();
    let mut batch = EventBatchBuf::new();
    key(&mut batch, "Tab");
    focus(&mut batch, s.first);
    focus(&mut batch, s.second);
    let mut send = || {
        s.rt.dispatch_events_with_outcome(batch.as_validated()).expect("events");
        s.heard.lock().expect("nobody panicked with it").clear();
    };
    send();
    let (_, allocs) = count_allocs(send);
    assert_eq!(allocs, 0);
}
