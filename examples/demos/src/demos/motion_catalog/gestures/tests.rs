//! The travel cards under a finger. The surface has no host engine here and recognizes pans itself,
//! so these tests feed pointer samples and see the events a device produces. Only the edge swipe
//! needs a viewport to recognize, so its events are fed as they are.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent::{
    PointerCancel as Cancel, PointerDown as Down, PointerMove as Move, PointerUp as Up,
};
use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, NV_POINTER_TYPE_TOUCH, NodeId,
    NvGesturePhase as P, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_gestures::{CustomEvent, CustomGesturePayload, GestureCommon, GestureEvent, GestureTarget, ScreenEdge};
use nativeview_motion::MotionChannel::{self, Opacity, TranslateX, TranslateY};
use nativeview_motion::value::{MotionValueId, provide_motion_values};
use nativeview_motion::{MotionPreference, MotionValues};
use nativeview_style::StyleEnv;
use nativeview_tables::tables::{Accessibility, AriaTriState, DebugId, FocusRequestToken, Interaction, Visual, register_core_tables};
use nativeview_view::{Node, ReactiveSurface, ScopedTheme};

/// How far an open inbox row is moved aside.
const OPEN: f32 = -56.0;
/// Where the sheet rests by detent.
const CLOSED: f32 = 152.0;
const SUMMARY: f32 = 68.0;
const DETAILS: f32 = 0.0;
const S: SurfaceId = SurfaceId::ROOT;

struct Card {
    surface: ReactiveSurface,
    values: MotionValues,
    frame: u64,
    /// `Escape` presses the card left to what it lies in.
    escapes: Rc<Cell<u32>>,
}

fn card(make: fn() -> Node) -> Card {
    card_in(make, StyleEnv::default())
}

fn card_in(make: fn() -> Node, env: StyleEnv) -> Card {
    register_core_tables();
    let values = MotionValues::new();
    let escapes = Rc::new(Cell::new(0));
    let bubbled = Rc::clone(&escapes);
    let surface = ReactiveSurface::new(S, move || {
        provide_motion_values(values);
        let page = Node::new().on_key(InteractionEvent::KeyDown, move |cx| {
            bubbled.set(bubbled.get() + u32::from(cx.event().key() == "Escape"));
        });
        page.child(ScopedTheme::with_env(env).child(make()))
    });
    let mut card = Card { surface, values, frame: 0, escapes };
    card.reconcile();
    card
}

impl Card {
    fn reconcile(&mut self) {
        self.frame += 1;
        self.surface.reconcile(FrameId(self.frame));
    }

    fn node(&self, id: &str) -> NodeId {
        let store = self.surface.store();
        let mut stack = vec![NodeId::ROOT];
        while let Some(node) = stack.pop() {
            if store.try_row::<DebugId>(node).is_some_and(|d| d.test_id() == id) {
                return node;
            }
            stack.extend(store.children(node));
        }
        panic!("no {id}")
    }

    fn dispatch(&mut self, fill: impl FnOnce(&mut EventBatchBuf)) {
        let mut batch = EventBatchBuf::new();
        fill(&mut batch);
        self.surface.dispatch_events(batch.as_validated());
        self.reconcile();
    }

    /// One touch sample over `id`, `[x, y]` dp from where the finger went down.
    fn touch(&mut self, id: &str, event: InteractionEvent, ms: u64, [x, y]: [f32; 2]) {
        self.finger(1, id, event, ms, [x, y]);
    }

    fn finger(&mut self, finger: u32, id: &str, event: InteractionEvent, ms: u64, [x, y]: [f32; 2]) {
        let at = PointerEventInput::at(S, self.node(id), TimestampUs(ms * 1_000), event, 200.0 + x, 100.0 + y);
        self.dispatch(|batch| {
            batch.push_pointer(PointerEventInput {
                pointer_id: finger,
                buttons: u16::from(!matches!(event, Up | Cancel)),
                pointer_type: NV_POINTER_TYPE_TOUCH,
                primary: finger == 1,
                ..at
            });
        });
    }

    /// One event of the photo's edge swipe, `inward` dp in and `velocity` dp/s fast.
    fn edge(&mut self, phase: P, inward: f32, velocity: f32) {
        let mut payload = CustomGesturePayload::from_f32([0.0, inward, velocity]);
        payload.0[0] = u32::from(ScreenEdge::LEFT.bits());
        let common = GestureCommon {
            phase,
            x: inward,
            y: 50.0,
            pointer_count: 1,
            modifiers: EventFlags::EMPTY,
            timestamp: TimestampUs(self.frame * 16_000),
        };
        let target = GestureTarget { surface: S, node: self.node("photo-edge"), slot: 0 };
        self.dispatch(|batch| {
            GestureEvent::Custom(CustomEvent { common, payload }).push(target, batch).expect("edge swipe event");
        });
    }

    /// A finger goes down on `id` at `ms` and moves by `by` in four steps.
    fn drag(&mut self, id: &str, ms: u64, by: [f32; 2]) {
        self.touch(id, Down, ms, [0.0; 2]);
        for i in 1..=4u8 {
            let t = f32::from(i) / 4.0;
            self.touch(id, Move, ms + u64::from(i) * 16, by.map(|d| d * t));
        }
    }

    fn key(&mut self, id: &str, key: &str) {
        let (node, timestamp) = (self.node(id), TimestampUs(self.frame * 16_000));
        self.dispatch(|batch| {
            batch.push_key_down(KeyEventInput { surface: S, node, timestamp, key, code: key, flags: EventFlags::EMPTY, key_code: 0 });
        });
    }

    /// What a tap, a click and the activation by a screen reader all end in.
    fn press(&mut self, id: &str) {
        let (node, timestamp) = (self.node(id), TimestampUs(self.frame * 16_000));
        self.dispatch(|batch| batch.push_press(S, node, timestamp, 10.0, 10.0));
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.values.tick(1.0 / 60.0);
        }
        self.reconcile();
    }

    fn settle(&mut self) {
        assert!((0..4_000).any(|_| !self.values.tick(1.0 / 120.0)), "never settled");
        self.reconcile();
    }

    fn at(&self, id: &str, channel: MotionChannel) -> f32 {
        let node = self.node(id);
        self.values.with_arena_ref(|a| {
            let binding = a.bindings_of(node).iter().find(|b| b.channel == channel).expect("binding");
            a.value(MotionValueId(binding.value))
        })
    }

    #[track_caller]
    fn assert_at(&self, id: &str, channel: MotionChannel, want: f32, what: &str) {
        let at = self.at(id, channel);
        assert!((at - want).abs() < 0.01, "{what}: {id} at {at}, not {want}");
    }

    fn expanded(&self, id: &str) -> bool {
        self.surface.store().row::<Accessibility>(self.node(id)).expanded() == Some(AriaTriState::True)
    }

    fn label(&self, id: &str) -> String {
        self.surface.store().row::<Accessibility>(self.node(id)).label().to_owned()
    }

    /// The dot of message `i` shows.
    fn unread(&self, i: usize) -> bool {
        self.surface.store().row::<Visual>(self.node(&format!("inbox-unread-{i}"))).opacity() > 0.0
    }

    fn value_text(&self) -> String {
        self.surface.store().row::<Accessibility>(self.node("mc-sheet")).value_text().to_owned()
    }

    fn hidden(&self, id: &str) -> bool {
        self.surface.store().row::<Accessibility>(self.node(id)).hidden()
    }

    fn focusable(&self, id: &str) -> bool {
        let row = self.surface.store().row::<Interaction>(self.node(id));
        assert_eq!(row.focusable(), row.tab_index() == Some(0), "{id}");
        row.focusable()
    }

    /// Changes whenever the row asks for the focus.
    fn focus_request(&self) -> FocusRequestToken {
        self.surface.store().row::<Interaction>(self.node(ROW)).focus_request()
    }

    /// The position and everything assistive technology is told about a row agree.
    #[track_caller]
    fn assert_row(&self, i: usize, open: bool, what: &str) {
        let (row, action) = (format!("inbox-row-{i}"), format!("inbox-action-{i}"));
        self.assert_at(&row, TranslateX, if open { OPEN } else { 0.0 }, what);
        assert_eq!(self.expanded(&row), open, "{what}");
        assert_eq!((self.focusable(&action), self.hidden(&action)), (open, !open), "{what}");
        let next = if open { ". Hide action" } else { ". Show action" };
        assert!(self.label(&row).ends_with(next), "{what}: {}", self.label(&row));
    }

    #[track_caller]
    fn assert_sheet(&self, rest: f32, name: &str, what: &str) {
        self.assert_at("sheet-panel", TranslateY, rest, what);
        assert_eq!(self.value_text(), name, "{what}");
        assert_eq!((self.hidden("sheet-panel"), self.hidden("sheet-view-stay")), (rest == CLOSED, rest != CLOSED), "{what}");
    }
}

const ROW: &str = "inbox-row-0";
const ACTION: &str = "inbox-action-0";
const HANDLE: &str = "sheet-handle";

fn reduced() -> StyleEnv {
    StyleEnv { reduced_motion: true, ..StyleEnv::default() }
}

#[test]
fn inbox_row_follows_the_finger_and_keeps_only_the_revealing_direction() {
    let mut c = card(super::inbox);
    c.drag(ROW, 0, [50.0, 0.0]);
    let at = c.at(ROW, TranslateX);
    assert!(at > 0.0 && at < 50.0, "resists the wrong direction: {at}");
    assert!(!c.expanded(ROW) && !c.focusable(ACTION));
    c.touch(ROW, Up, 400, [50.0, 0.0]);
    c.settle();
    c.assert_row(0, false, "wrong direction");
    c.drag(ROW, 1_000, [-48.0, 0.0]);
    c.assert_at(ROW, TranslateX, -48.0, "1:1 with the finger");
    assert!(c.expanded(ROW));
    c.touch(ROW, Up, 1_400, [-48.0, 0.0]);
    c.settle();
    c.assert_row(0, true, "revealed");
}

/// A key takes the row out of the finger's hands; the finger gets it back when it goes down again.
#[test]
fn inbox_keys_outrank_the_finger_that_is_swiping() {
    for (focus, key, open) in [
        (ROW, "Escape", false),
        (ACTION, "Escape", false),
        (ROW, "ArrowRight", false),
        (ROW, "Enter", false),
        (ROW, " ", false),
        (ROW, "ArrowLeft", true),
    ] {
        let mut c = card(super::inbox);
        c.drag(ROW, 0, [-48.0, 0.0]);
        c.key(focus, key);
        c.frames(6);
        assert_eq!(c.expanded(ROW), open, "{key:?} on {focus}");
        let settling = c.at(ROW, TranslateX);
        c.touch(ROW, Move, 180, [-49.0, 0.0]);
        c.assert_at(ROW, TranslateX, settling, "the finger moves nothing any more");
        c.touch(ROW, Up, 400, [-90.0, 0.0]);
        c.settle();
        c.assert_row(0, open, key);
        assert_eq!(c.escapes.get(), 0, "the row used the key");
        assert_eq!(c.focus_request().is_some(), focus == ACTION);
        c.drag(ROW, 1_000, [-20.0, 0.0]);
        c.assert_at(ROW, TranslateX, if open { OPEN } else { 0.0 } - 20.0, "the next contact swipes");
    }
}

#[test]
fn inbox_escape_belongs_to_the_row_only_while_there_is_something_to_close() {
    let mut c = card(super::inbox);
    c.key(ROW, "Escape");
    assert_eq!(c.escapes.get(), 1, "a closed row leaves it to the page");
    // Pulled the wrong way the row is not open, but under way.
    c.drag(ROW, 0, [40.0, 0.0]);
    c.key(ROW, "Escape");
    c.touch(ROW, Move, 90, [44.0, 0.0]);
    c.touch(ROW, Up, 300, [44.0, 0.0]);
    c.settle();
    assert_eq!(c.escapes.get(), 1);
    c.assert_row(0, false, "pulled the wrong way");
}

/// A screen reader announces the label and activates with a press, a keyboard with Enter or Space:
/// all of them do what the label says, and only the action marks the message.
#[test]
fn inbox_row_does_what_its_label_says() {
    let activate: [fn(&mut Card, &str); 3] =
        [|c, id| c.press(id), |c, id| c.key(id, "Enter"), |c, id| c.key(id, " ")];
    for activate in activate {
        let mut c = card(super::inbox);
        assert_eq!(c.label(ROW), "Amira, Boarding passes, unread. Show action");
        activate(&mut c, ROW);
        c.settle();
        c.assert_row(0, true, "activated");
        assert_eq!(c.label(ROW), "Amira, Boarding passes, unread. Hide action");
        assert_eq!(c.label(ACTION), "Mark Amira as read");
        activate(&mut c, ROW);
        c.settle();
        c.assert_row(0, false, "activated again");
        assert!(c.unread(0), "hiding the action does not apply it");
        assert_eq!(c.focus_request(), FocusRequestToken::None, "the focus never left the row");
        for (marked, next) in [("read", "unread"), ("unread", "read")] {
            activate(&mut c, ROW);
            let before = c.focus_request();
            activate(&mut c, ACTION);
            assert_ne!(c.focus_request(), before, "the action hides, so the row takes the focus");
            c.settle();
            c.assert_row(0, false, "the action closes the row");
            assert_eq!(c.label(ROW), format!("Amira, Boarding passes, {marked}. Show action"));
            assert_eq!(c.label(ACTION), format!("Mark Amira as {next}"));
            assert_eq!(c.unread(0), marked == "unread");
        }
    }
}

/// The list scrolls when a finger lands on a moving row and goes up or down: the row then still
/// has to arrive where it was sent.
#[test]
fn inbox_row_touched_on_its_way_still_arrives() {
    for frames in 1..=24 {
        let mut c = card(super::inbox);
        for open in [true, false] {
            c.press(ROW);
            c.frames(frames);
            c.touch(ROW, Down, 0, [0.0; 2]);
            c.touch(ROW, Cancel, 30, [0.0, 6.0]);
            c.settle();
            c.assert_row(0, open, &format!("touched after {frames} frames"));
        }
    }
}

#[test]
fn inbox_reduced_motion_of_the_page_moves_rows_at_once() {
    // The arena keeps full motion: only the style environment of the page asks for less.
    for (by, end, at) in [(-20.0, Up, 0.0), (-48.0, Up, OPEN), (-48.0, Cancel, 0.0), (40.0, Up, 0.0)] {
        let mut c = card_in(super::inbox, reduced());
        c.drag(ROW, 0, [by, 0.0]);
        c.touch(ROW, end, 500, [by, 0.0]);
        c.assert_at(ROW, TranslateX, at, &format!("{end:?} at {by}"));
        c.frames(1);
        c.assert_row(0, at != 0.0, &format!("{end:?} at {by}"));
    }
}

#[test]
fn inbox_second_finger_on_another_row_takes_over() {
    let mut c = card(super::inbox);
    c.drag(ROW, 0, [-40.0, 0.0]);
    let (other, start) = ("inbox-row-1", 80);
    c.finger(2, other, Down, start, [0.0; 2]);
    for i in 1..=4u8 {
        c.finger(2, other, Move, start + u64::from(i) * 16, [-12.0 * f32::from(i), 0.0]);
        c.touch(ROW, Move, start + u64::from(i) * 16 + 8, [-40.0 - f32::from(i), 0.0]);
    }
    assert_eq!((c.expanded(ROW), c.expanded(other)), (false, true));
    c.touch(ROW, Up, 300, [-44.0, 0.0]);
    c.finger(2, other, Up, 400, [-48.0, 0.0]);
    c.settle();
    c.assert_row(0, false, "the first row");
    c.assert_row(1, true, "the second row");
}

#[test]
fn sheet_keys_and_backdrop_outrank_the_finger_that_is_dragging() {
    let mut c = card(super::sheet);
    c.assert_sheet(SUMMARY, "Summary", "at first");
    let close: [fn(&mut Card); 2] = [|c| c.key("mc-sheet", "Escape"), |c| c.press("sheet-backdrop")];
    for (i, close) in close.into_iter().enumerate() {
        c.drag(HANDLE, 0, [0.0, -50.0]);
        c.assert_at("sheet-panel", TranslateY, SUMMARY - 50.0, "1:1 with the finger");
        close(&mut c);
        c.touch(HANDLE, Move, 90, [0.0, -68.0]);
        c.touch(HANDLE, Up, 100, [0.0, -90.0]);
        c.settle();
        c.assert_sheet(CLOSED, "Closed", &format!("closed by {i}"));
        assert_eq!(c.escapes.get(), i as u32, "the sheet used the key");
        c.key("mc-sheet", "Escape");
        assert_eq!(c.escapes.get(), i as u32 + 1, "a closed sheet leaves it to the page");
        c.press("sheet-backdrop");
        c.settle();
        c.assert_sheet(SUMMARY, "Summary", "opened again");
    }
}

#[test]
fn sheet_touched_on_its_way_still_arrives() {
    // (from, key, to)
    for (before, key, rest, name) in
        [("Home", "End", DETAILS, "Details"), ("End", "Escape", CLOSED, "Closed"), ("End", "ArrowDown", SUMMARY, "Summary")]
    {
        for frames in 1..=24 {
            for sideways in [false, true] {
                let mut c = card(super::sheet);
                c.key("mc-sheet", before);
                c.settle();
                c.key("mc-sheet", key);
                c.frames(frames);
                c.touch(HANDLE, Down, 0, [0.0; 2]);
                if sideways {
                    c.touch(HANDLE, Move, 20, [30.0, 0.0]);
                    c.touch(HANDLE, Up, 40, [30.0, 0.0]);
                } else {
                    c.touch(HANDLE, Cancel, 30, [0.0; 2]);
                }
                c.settle();
                c.assert_sheet(rest, name, &format!("{before} {key}, touched after {frames} frames, sideways {sideways}"));
            }
        }
    }
}

/// The photo's card is as wide as it is high until it is laid out.
const PHOTO: f32 = 204.0;

/// Opacity of the photo's backdrop at `progress` of its dismissal.
fn dim(progress: f32) -> f32 {
    0.84 * (1.0 - progress)
}

#[test]
fn photo_keys_outrank_the_finger_that_is_scrubbing() {
    for (key, open) in [("Escape", false), ("ArrowRight", false), ("Enter", false), ("ArrowLeft", true)] {
        let mut c = card(super::photo);
        c.edge(P::Began, 0.0, 0.0);
        c.edge(P::Active, 0.3 * PHOTO, 0.0);
        c.assert_at("photo-dim", Opacity, dim(0.3), "scrubbed");
        c.key("mc-photo", key);
        c.frames(3);
        let settling = c.at("photo-dim", Opacity);
        c.edge(P::Update, 0.35 * PHOTO, 0.0);
        c.assert_at("photo-dim", Opacity, settling, "the finger moves nothing any more");
        // A fling the other way would undo what the key did.
        c.edge(P::End, 0.35 * PHOTO, if open { 2_000.0 } else { -2_000.0 });
        c.settle();
        c.assert_at("photo-dim", Opacity, if open { dim(0.0) } else { 0.0 }, key);
        assert_eq!((c.expanded("mc-photo"), c.hidden("photo-image"), c.hidden("photo-hint")), (open, !open, !open), "{key}");
    }
}

#[test]
fn photo_reopened_during_a_scrub_waits_for_the_next_contact() {
    let mut c = card(super::photo);
    c.edge(P::Began, 0.0, 0.0);
    c.edge(P::Active, 0.3 * PHOTO, 0.0);
    c.key("mc-photo", "Escape");
    c.key("mc-photo", "Enter");
    c.edge(P::Update, 0.9 * PHOTO, 0.0);
    c.edge(P::End, 0.9 * PHOTO, 0.0);
    c.settle();
    assert!(c.expanded("mc-photo"));
    c.edge(P::Began, 0.0, 0.0);
    c.edge(P::Active, 0.6 * PHOTO, 0.0);
    c.assert_at("photo-dim", Opacity, dim(0.6), "the next contact scrubs");
    c.edge(P::End, 0.6 * PHOTO, 0.0);
    c.settle();
    assert!(!c.expanded("mc-photo"));
    c.key("mc-photo", "Escape");
    assert_eq!(c.escapes.get(), 1, "a closed photo leaves it to the page");
}

/// Caught on its way back, the photo goes on from there: outwards to fully open, or inwards to a
/// dismissal that counts from where it was caught.
#[test]
fn photo_caught_on_its_way_scrubs_both_ways_from_there() {
    let mut c = card(super::photo);
    c.edge(P::Began, 0.0, 0.0);
    c.edge(P::Active, 0.4 * PHOTO, 0.0);
    c.edge(P::End, 0.4 * PHOTO, 0.0);
    c.edge(P::Began, 0.0, 0.0);
    c.edge(P::Active, 0.05 * PHOTO, 0.0);
    c.assert_at("photo-dim", Opacity, dim(0.45), "caught");
    c.edge(P::Update, -0.4 * PHOTO, 0.0);
    c.assert_at("photo-dim", Opacity, dim(0.0), "back out");
    c.edge(P::Update, 0.3 * PHOTO, 0.0);
    c.edge(P::End, 0.3 * PHOTO, 0.0);
    c.settle();
    assert!(!c.expanded("mc-photo"), "0.4 + 0.3 is a dismissal");
}

#[test]
fn photo_toggled_on_its_way_turns_around_without_a_stop() {
    let mut c = card(super::photo);
    c.press("mc-photo");
    c.settle();
    c.press("mc-photo");
    c.frames(2);
    let before = c.at("photo-image", TranslateX);
    assert!(before > 10.0 && before < PHOTO - 10.0, "on its way: {before}");
    c.press("mc-photo");
    c.values.tick(1.0 / 240.0);
    let after = c.at("photo-image", TranslateX);
    assert!(after < before, "keeps its momentum through the turn: {before} -> {after}");
}

#[test]
fn cards_follow_the_arena_preference_too() {
    let mut c = card(super::inbox);
    c.values.set_preference(MotionPreference::Reduce);
    c.press(ROW);
    c.assert_row(0, true, "at once");
    let mut c = card(super::sheet);
    c.values.set_preference(MotionPreference::Reduce);
    c.drag(HANDLE, 0, [0.0, -50.0]);
    c.touch(HANDLE, Up, 400, [0.0, -50.0]);
    c.assert_sheet(DETAILS, "Details", "at once");
}
