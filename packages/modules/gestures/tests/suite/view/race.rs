//! Stage 2 and Stage 3 never both fire, whatever order a batch carries a press's pointer and
//! gesture events in; the surface recognizes nothing while a host engine lives on its thread;
//! and a node whose graph changes mid-gesture finalizes the gestures it cut, once.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NodeId, SurfaceId, TimestampUs,
};
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::view::{Gesture, GestureModifier, NodeGestureExt};
use nativeview_gestures::{GestureCommandQueue, GestureEngineState, GestureHost, TreePriority, host_engine_installed};
use nativeview_reactive::Signal;
use nativeview_store::NodeStore;
use nativeview_tables::tables::Interaction;
use nativeview_view::Node;

use super::fixture::{Down, Log, Move, S, Stage, Up, ViewFx, id_slot, log, place, push, take};

/// An engine outside this thread's view of things (no `HostEngineMark`), as an app built as
/// its own dynamic library sees its host's engine.
pub(super) struct Foreign<'a> {
    pub(super) store: &'a NodeStore,
    pub(super) hit: Option<NodeId>,
    pub(super) commands: GestureCommandQueue,
}

impl GestureHost for Foreign<'_> {
    fn store(&self) -> &NodeStore {
        self.store
    }
    fn surface(&self) -> SurfaceId {
        S
    }
    fn hit(&self) -> Option<NodeId> {
        self.hit
    }
    fn viewport(&self) -> [f32; 2] {
        [800.0, 600.0]
    }
    fn scroll_pending(&self, _: PointerKey) -> bool {
        false
    }
    fn cancel_scroll(&mut self) {}
    fn cancel_context_menu(&mut self, _: PointerKey) {}
    fn take_over(&mut self, key: PointerKey, node: NodeId, _: TimestampUs) {
        self.commands.take_over(key, node);
    }
}

fn manual(log: &Log) -> Gesture<nativeview_gestures::StateChangeEvent> {
    let (a, b, c, d) = (log.clone(), log.clone(), log.clone(), log.clone());
    Gesture::manual()
        .on_touches_down(move |_, _| push(&a, "down"))
        .on_touches_move(move |_, _| push(&b, "move"))
        .on_begin(move |_| push(&c, "begin"))
        .on_finalize(move |ok| push(&d, format!("finalize {ok}")))
}

#[test]
fn pointer_events_ahead_of_engine_events_fire_callbacks_once() {
    let log = log();
    let id = id_slot();
    let (l, slot) = (log.clone(), Rc::clone(&id));
    let mut f = ViewFx::new(Stage::Three, move || {
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 400.0, 400.0))
                .gesture(manual(&l)),
        )
    });
    let node = id.get();
    let mut engine = GestureEngineState::new();
    let (mut side, mut batch) = (EventBatchBuf::new(), EventBatchBuf::new());
    for (i, (kind, phase, x)) in [
        (Down, PointerPhase::Down, 100.0),
        (Move, PointerPhase::Move, 120.0),
        (Move, PointerPhase::Move, 140.0),
        (Up, PointerPhase::Up, 140.0),
    ]
    .into_iter()
    .enumerate()
    {
        let ms = i as u64 * 16;
        // The scene resolves the targeted pointer event; the foreign engine recognizes the same
        // sample; the batch carries the pointer event first.
        f.resolve_touch(kind, 1, ms, x, 100.0);
        side.clear();
        let s = PointerSample {
            key: PointerKey::new(PointerType::Touch, 1),
            phase,
            button: 0,
            buttons: u16::from(phase != PointerPhase::Up),
            x,
            y: 100.0,
            primary: true,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(ms * 1_000),
            ext: None,
        };
        let mut host = Foreign {
            store: f.surface.store(),
            hit: Some(node),
            commands: engine.commands(),
        };
        engine.on_pointer(&mut host, &s, &mut side);
        batch.clear();
        batch.extend_from_validated(f.out.as_validated());
        batch.extend_from_validated(side.as_validated());
        let _ = f.surface.dispatch_events(batch.as_validated());
        f.reconcile();
    }
    assert_eq!(
        take(&log),
        ["down", "begin", "move", "move", "finalize false"],
        "each callback once (the manual gesture never activated, so lifting fails it)"
    );
}

#[test]
fn a_host_engine_on_the_thread_keeps_the_surface_from_recognizing() {
    let log = log();
    let id = id_slot();
    let presses = Rc::new(Cell::new(0));
    let (l, slot, p) = (log.clone(), Rc::clone(&id), Rc::clone(&presses));
    let mut f = ViewFx::new(Stage::Two, move || {
        Node::new().child(
            Node::new()
                .with(place(&slot, 0.0, 0.0, 400.0, 400.0))
                .on_pointer(InteractionEvent::PointerDown, move |_| p.set(p.get() + 1))
                .gesture(manual(&l)),
        )
    });
    assert!(host_engine_installed());
    let node = id.get();
    let listeners = f.surface.store().try_row::<Interaction>(node).map(|r| r.listeners());
    assert_eq!(
        listeners.map(|l| l.contains(InteractionEvent::PointerMove)),
        Some(false),
        "no Stage 3 subscriptions under a host engine"
    );
    // Only the app's pointer event reaches the surface: nothing recognizes it there.
    f.resolve_touch(Down, 1, 0, 100.0, 100.0);
    let mut pointer_only = EventBatchBuf::new();
    for ev in f.out.as_validated().iter() {
        if ev.interaction().is_some() {
            pointer_only.push_validated(ev);
        }
    }
    let _ = f.surface.dispatch_events(pointer_only.as_validated());
    assert_eq!(presses.get(), 1);
    assert!(take(&log).is_empty(), "the surface never recognizes beside a host engine");
    // The scene's own events then fire the callbacks once.
    f.dispatch();
    assert_eq!(take(&log), ["down", "begin"]);
}

#[test]
fn removing_an_earlier_gesture_mid_gesture_finalizes_the_live_one_once() {
    for stage in super::fixture::BOTH {
        let log = log();
        let sig = Rc::new(Cell::new(None));
        let (l, s) = (log.clone(), Rc::clone(&sig));
        let mut f = ViewFx::new(stage, move || {
            let tap_on = Signal::new(true);
            s.set(Some(tap_on));
            let (a, b, c) = (l.clone(), l.clone(), l);
            Node::new().child(
                Node::new()
                    .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
                    // Entry 0 (slot 0) while `tap_on`; the pan is entry 1 (slot 1, then 0).
                    .when(tap_on, || {
                        GestureModifier::new(TreePriority::Simultaneous, Gesture::long_press())
                    })
                    .simultaneous_gesture(
                        Gesture::pan()
                            .on_update(move |e| push(&a, format!("pan {:.0}", e.translation_x)))
                            .on_cancel(move |_| push(&b, "pan cancel"))
                            .on_finalize(move |ok| push(&c, format!("pan finalize {ok}"))),
                    ),
            )
        });
        let tap_on = sig.get().expect("mounted");
        f.touch(Down, 1, 0, 100.0, 100.0);
        let t = f.drag(1, 0, [100.0, 100.0], [160.0, 100.0], 3);
        take(&log);
        f.surface.in_root_scope(|| tap_on.set(false));
        f.reconcile();
        assert_eq!(take(&log), ["pan finalize false"], "{stage:?}: cut by the new graph");
        // The old graph's late cancellation finds no live slot; nothing misroutes.
        f.drag(1, t, [160.0, 100.0], [200.0, 100.0], 2);
        f.touch(Up, 1, t + 48, 200.0, 100.0);
        assert!(take(&log).is_empty(), "{stage:?}");
        // The pan (now slot 0) recognizes the next drag.
        f.touch(Down, 1, 1_000, 100.0, 100.0);
        let t = f.drag(1, 1_000, [100.0, 100.0], [160.0, 100.0], 3);
        f.touch(Up, 1, t + 16, 160.0, 100.0);
        let got = take(&log);
        assert_eq!(got.last().map(String::as_str), Some("pan finalize true"), "{stage:?}: {got:?}");
        assert!(got.iter().any(|s| s.starts_with("pan ") && s != "pan finalize true"), "{got:?}");
    }
}
