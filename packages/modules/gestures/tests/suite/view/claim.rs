//! A gesture that activates takes its contacts for its node, on every host: whoever follows the same contact from
//! further out, as a navigator does, learns of it and lets go. Otherwise one swipe does two things.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, NodeId, NvGestureSettings, TimestampUs};
use nativeview_engine::ext::gesture::{PointerPhase, PointerSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_gestures::{GestureEngineState, PanEvent, PointerKinds};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_view::{ContactFollower, Node, PointerContact};

use super::fixture::{BOTH, Cancel, Down, Log, Move, S, Stage, Up, ViewFx, id_slot, log, place, push, take};
use super::race::Foreign;

/// Who follows a contact with plain listeners, as the navigators of the router do.
fn follower(log: &Log) -> Node {
    [Down, Move, Up, Cancel].into_iter().fold(Node::new(), |node, kind| {
        let log = log.clone();
        node.on_pointer(kind, move |cx| {
            let owner = cx.explicit_pointer_capture_target();
            let is_free = owner.is_none_or(|owner| owner == cx.current_target());
            push(&log, format!("{kind:?} {}", if is_free { "free" } else { "taken" }));
        })
    })
}

struct Fx {
    host: ViewFx,
    log: Log,
    row: NodeId,
}

impl Fx {
    /// A row with a gesture in something that follows contacts.
    fn new(stage: Stage, gesture: impl FnOnce(Node) -> Node + 'static) -> Self {
        let (log, id) = (log(), id_slot());
        let (outer, slot) = (log.clone(), Rc::clone(&id));
        let host = ViewFx::new(stage, move || {
            let row = gesture(Node::new().with(place(&slot, 0.0, 100.0, 400.0, 100.0)));
            follower(&outer).with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0)).child(row)
        });
        Self { host, log, row: id.get() }
    }

    /// What the follower still takes for its own contact.
    fn free(&self) -> Vec<String> {
        take(&self.log).into_iter().filter(|heard| heard.ends_with("free") && !heard.starts_with("PointerCancel")).collect()
    }
}

fn swipe(node: Node) -> Node {
    node.gesture(Gesture::pan_horizontal().on_start(|_| ()))
}

#[test]
fn a_swipe_takes_the_contact_from_whoever_follows_it_further_out() {
    for stage in BOTH {
        let mut f = Fx::new(stage, swipe);
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        f.host.touch(Move, 1, 16, 297.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerMove free"], "{stage:?}: it decides nothing yet");
        // The sample that activates the swipe is past the slop of the follower too.
        let end = f.host.drag(1, 16, [297.0, 150.0], [100.0, 150.0], 6);
        f.host.touch(Up, 1, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), [""; 0], "{stage:?}");
        // The next contact is free again.
        f.host.touch(Down, 2, 1_000, 300.0, 150.0);
        f.host.touch(Up, 2, 1_016, 300.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerUp free"], "{stage:?}");
    }
}

#[test]
fn a_contact_that_moves_the_other_way_stays_free() {
    for stage in BOTH {
        let mut f = Fx::new(stage, swipe);
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        let end = f.host.drag(1, 0, [300.0, 150.0], [300.0, 20.0], 4);
        f.host.touch(Up, 1, end + 16, 300.0, 20.0);
        let expected = ["PointerDown free"].into_iter().chain(["PointerMove free"; 4]).chain(["PointerUp free"]);
        assert_eq!(f.free(), expected.collect::<Vec<_>>(), "{stage:?}");
    }
}

#[test]
fn a_hold_takes_the_contact_before_it_moves_on() {
    for stage in BOTH {
        let mut f = Fx::new(stage, |node| node.on_long_press(|_| ()));
        f.host.touch(Down, 1, 0, 300.0, 150.0);
        for ms in [16, 200, 400, 600, 800] {
            f.host.tick(ms);
        }
        let _before = f.free();
        let end = f.host.drag(1, 800, [300.0, 150.0], [100.0, 150.0], 4);
        f.host.touch(Up, 1, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), [""; 0], "{stage:?}");
    }
}

#[test]
fn a_tap_takes_nothing_that_lasts() {
    for stage in BOTH {
        let taps = Rc::new(Cell::new(0));
        let count = Rc::clone(&taps);
        let mut f = Fx::new(stage, move |node| node.on_double_tap(move |_| count.set(count.get() + 1)));
        for (id, ms) in [(1, 0), (2, 100)] {
            f.host.touch(Down, id, ms, 300.0, 150.0);
            f.host.touch(Up, id, ms + 16, 300.0, 150.0);
        }
        assert_eq!(taps.get(), 1, "{stage:?}");
        let _taps = f.free();
        f.host.touch(Down, 3, 2_000, 300.0, 150.0);
        let end = f.host.drag(3, 2_000, [300.0, 150.0], [100.0, 150.0], 2);
        f.host.touch(Up, 3, end + 16, 100.0, 150.0);
        assert_eq!(f.free(), ["PointerDown free", "PointerMove free", "PointerMove free", "PointerUp free"], "{stage:?}");
    }
}

#[test]
fn a_control_keeps_a_contact_that_it_claimed() {
    let moves = Rc::new(Cell::new(0));
    let count = Rc::clone(&moves);
    let mut f = Fx::new(Stage::Three, move |node| {
        let control = Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 400.0, 100.0))
            .on_pointer(Down, |cx| assert!(cx.set_pointer_capture(cx.current_target())))
            .on_pointer(Move, move |cx| {
                assert_eq!(cx.explicit_pointer_capture_target(), Some(cx.current_target()));
                count.set(count.get() + 1);
            });
        swipe(node).child(control)
    });
    f.host.touch(Down, 1, 0, 300.0, 150.0);
    let _end = f.host.drag(1, 0, [300.0, 150.0], [100.0, 150.0], 4);
    assert_eq!(moves.get(), 4, "the swipe around it takes nothing");
}

/// In a browser the engine is outside the scene. It tells of the activation, and the browser goes on with the samples.
fn browse(fx: &mut Fx, engine: &mut GestureEngineState, device: PointerType, kind: InteractionEvent, ms: u64, x: f32) {
    let phase = match kind {
        Down => PointerPhase::Down,
        Up => PointerPhase::Up,
        _ => PointerPhase::Move,
    };
    let sample = PointerSample {
        key: PointerKey::new(device, 1),
        phase,
        button: 0,
        buttons: u16::from(phase != PointerPhase::Up),
        x,
        y: 150.0,
        primary: true,
        modifiers: EventFlags::EMPTY,
        timestamp: TimestampUs(ms * 1_000),
        ext: None,
    };
    let mut side = EventBatchBuf::new();
    let host = &mut fx.host;
    let mut foreign = Foreign { store: host.surface.store(), hit: Some(fx.row), commands: engine.commands() };
    engine.on_pointer(&mut foreign, &sample, &mut side);
    host.resolve(device as u8, kind, 1, ms, x, 150.0);
    // It listens before the scene does.
    let mut batch = EventBatchBuf::new();
    batch.extend_from_validated(side.as_validated());
    batch.extend_from_validated(host.out.as_validated());
    let _ = host.surface.dispatch_events(batch.as_validated());
    host.apply_captures();
    host.reconcile();
}

fn browser_engine() -> GestureEngineState {
    let engine = GestureEngineState::new();
    engine.commands().publish(S);
    engine
}

struct Browser {
    fx: Fx,
    engine: GestureEngineState,
}

impl Browser {
    fn new(gesture: impl FnOnce(Node) -> Node + 'static) -> Self {
        Self { fx: Fx::new(Stage::Three, gesture), engine: browser_engine() }
    }

    fn send(&mut self, device: PointerType, kind: InteractionEvent, ms: u64, x: f32) {
        browse(&mut self.fx, &mut self.engine, device, kind, ms, x);
    }

    fn swipe(&mut self, device: PointerType, ms: u64) {
        for (step, (kind, x)) in (0..).zip([(Down, 300.0), (Move, 200.0), (Move, 100.0), (Up, 100.0)]) {
            self.send(device, kind, ms + step * 16, x);
        }
    }
}

#[test]
fn an_engine_that_cancels_no_contact_takes_it_all_the_same() {
    for device in [PointerType::Touch, PointerType::Pen, PointerType::Mouse] {
        let mut browser = Browser::new(swipe);
        // A mouse keeps its id, so what was said about one press must not reach the next.
        for ms in [0, 1_000] {
            browser.swipe(device, ms);
            assert_eq!(browser.fx.free(), ["PointerDown free"], "{device:?} at {ms}");
        }
        browser.send(device, Down, 2_000, 300.0);
        browser.send(device, Up, 2_016, 300.0);
        assert_eq!(browser.fx.free(), ["PointerDown free", "PointerUp free"], "{device:?}: a tap");
    }
}

#[test]
fn a_gesture_takes_only_the_contacts_that_it_follows() {
    let mut browser =
        Browser::new(|node| node.gesture(Gesture::pan_horizontal().pointer_kinds(PointerKinds::MOUSE).on_start(|_| ())));
    browser.send(PointerType::Touch, Down, 0, 50.0);
    assert_eq!(browser.fx.free(), ["PointerDown free"]);
    browser.swipe(PointerType::Mouse, 16);
    assert_eq!(browser.fx.free(), ["PointerDown free"], "the mouse drags the row");
    browser.send(PointerType::Touch, Up, 1_000, 50.0);
    assert_eq!(browser.fx.free(), ["PointerUp free"], "the finger only rests on it");
}

/// What a navigator does: it follows a contact and claims it when it drags.
#[derive(Clone, Default)]
struct Pager(Rc<Cell<Option<bool>>>);

impl ContactFollower for Pager {
    fn dragging(&self) -> Option<bool> {
        self.0.get()
    }

    fn cancel_contact(&self) {
        self.0.set(None);
    }
}

impl Pager {
    fn around(&self, started: Rc<Cell<bool>>, row: Node) -> Node {
        let contact = PointerContact::new(self.clone());
        let (pressed, moved) = (self.clone(), self.clone());
        let (press, motion) = (contact.clone(), contact.clone());
        let page = Node::new()
            .with(place(&id_slot(), 0.0, 0.0, 400.0, 400.0))
            .on_pointer(Down, move |cx| {
                if press.accepts(cx) {
                    pressed.0.set(Some(false));
                    press.follow(cx, NvGestureSettings::DEFAULT.touch_slop_dp);
                }
            })
            .on_pointer(Move, move |cx| {
                if motion.accepts_move(cx) && moved.0.replace(Some(true)) == Some(false) {
                    cx.set_pointer_capture(cx.current_target());
                    started.set(true);
                }
            });
        contact.watch(page).child(row)
    }
}

/// Drags slowly enough that every threshold is met on its own. Says whether the row swiped, and whether the page began to
/// and still does.
fn slow_drag(gesture: Gesture<PanEvent>, mut samples: impl FnMut(&mut Fx, InteractionEvent, u64, f32), stage: Stage) -> [bool; 3] {
    let (swiped, started, pager) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)), Pager::default());
    let (did_swipe, did_start, page) = (Rc::clone(&swiped), Rc::clone(&started), pager.clone());
    let id = id_slot();
    let slot = Rc::clone(&id);
    let host = ViewFx::new(stage, move || {
        let row = Node::new().with(place(&slot, 0.0, 100.0, 400.0, 100.0));
        page.around(did_start, row.gesture(gesture.on_start(move |_| did_swipe.set(true))))
    });
    let mut fx = Fx { host, log: log(), row: id.get() };
    samples(&mut fx, Down, 0, 300.0);
    for step in 1..=30 {
        samples(&mut fx, Move, step * 16, 300.0 - step as f32);
    }
    [swiped.get(), started.get(), pager.0.get() == Some(true)]
}

fn on_every_host(gesture: fn() -> Gesture<PanEvent>, expected: [bool; 3]) {
    for stage in BOTH {
        let did = slow_drag(gesture(), |fx, kind, ms, x| fx.host.touch(kind, 1, ms, x, 150.0), stage);
        assert_eq!(did, expected, "{stage:?}");
    }
    for device in [PointerType::Touch, PointerType::Mouse] {
        let mut engine = browser_engine();
        let did = slow_drag(gesture(), |fx, kind, ms, x| browse(fx, &mut engine, device, kind, ms, x), Stage::Three);
        assert_eq!(did, expected, "a browser, {device:?}");
    }
}

#[test]
fn a_slow_swipe_starts_before_the_page_around_it() {
    on_every_host(Gesture::pan_horizontal, [true, false, false]);
}

/// Its own threshold is larger, so the page moves first and then lets go.
#[test]
fn a_swipe_that_starts_late_takes_the_contact_from_the_page_around_it() {
    on_every_host(|| Gesture::pan().active_offset_x(-12.0..=12.0), [true, true, false]);
}
