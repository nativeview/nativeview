//! Who has the pointer during a drag, what a cancelled one leaves behind, and names that people drop something on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, KeyEventInput, LayoutEventInput, NV_POINTER_TYPE_MOUSE,
    NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH, PointerEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::dnd::{
    ContainerDescriptor, DndContainerId, DndItemId, DragDropConfig, DragDropCoordinator, Draggable, Droppable,
    ItemDescriptor, Overlay, Root,
};
use nativeview_store::NodeId;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Transform;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface};

use InteractionEvent::{LostPointerCapture as Lost, PointerCancel, PointerDown, PointerMove, PointerUp, Press};

const CLOSED: DndContainerId = DndContainerId::of("closed");
const OPEN: DndContainerId = DndContainerId::of("open");
const CARD: DndItemId = DndItemId::of("card");

/// A card with a title and a slider in it, a lane with room for it, and the name of a closed lane.
struct Desk {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    coord: DragDropCoordinator,
    pressed: Rc<Cell<u32>>,
    frame: u64,
}

fn lane(id: DndContainerId, name: &'static str, is_label: bool) -> Node {
    let place = Droppable::new(move || ContainerDescriptor { is_label, ..ContainerDescriptor::new(id, name) });
    Node::new().test_id(name).with(place)
}

impl Desk {
    fn new() -> Self {
        let (found, pressed) = (Rc::new(RefCell::new(None)), Rc::new(Cell::new(0)));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
            let (found, pressed) = (Rc::clone(&found), Rc::clone(&pressed));
            move || {
                let coord = DragDropCoordinator::new(DragDropConfig::default(), None);
                *found.borrow_mut() = Some(coord);
                let slider = Node::new().test_id("slider").on_pointer(PointerMove, |cx| {
                    cx.set_pointer_capture(cx.current_target());
                });
                let card = Node::new()
                    .test_id("card")
                    .with(Draggable::new(|| ItemDescriptor::new(CARD, OPEN, 0, "Card")))
                    .on_press(move |_| pressed.set(pressed.get() + 1))
                    .child((Node::new().test_id("title"), slider));
                let hand = Overlay::builder().test_id("hand").children(ChildrenFn::new(Node::new)).build();
                let all = (lane(OPEN, "open", false).child(card), lane(CLOSED, "closed", true), hand);
                Root::builder().coordinator(coord).children(AnyView::new(all)).build()
            }
        });
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");
        let coord = found.borrow().expect("a coordinator");
        let mut desk = Self { surface, backend, coord, pressed, frame: 1 };
        let mut batch = EventBatchBuf::new();
        for (id, y, height) in [("open", 0.0, 400.0), ("card", 10.0, 60.0), ("closed", 400.0, 30.0)] {
            batch.push_layout(LayoutEventInput {
                surface: SurfaceId::ROOT,
                node: desk.node(id),
                timestamp: TimestampUs(1_000),
                x: 0.0,
                y,
                width: 200.0,
                height,
            });
        }
        desk.surface.dispatch_events(batch.as_validated());
        desk.commit();
        desk
    }

    fn node(&self, id: &str) -> NodeId {
        self.surface.store().find_by_test_id(id).expect("a node")
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.backend).expect("commit");
    }

    /// What a pointer does, as a host says it: a finger and a pen are kept where they came down, until a node takes
    /// them. Returns the nodes that take it.
    fn point(&mut self, event: InteractionEvent, on: &str, pointer_type: u8, y: f32, ms: u64) -> Vec<NodeId> {
        let is_told = matches!(event, PointerDown | PointerMove | PointerUp | PointerCancel);
        let flags = match (on, pointer_type) {
            ("card" | "slider", _) if is_told && event != PointerDown => {
                EventFlags::CAPTURE.union(EventFlags::NO_BUBBLE)
            }
            (_, NV_POINTER_TYPE_MOUSE) => EventFlags::EMPTY,
            _ if is_told => EventFlags::CAPTURE,
            _ => EventFlags::EMPTY,
        };
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id: 3,
            pointer_type,
            primary: true,
            buttons: u16::from(event != PointerUp),
            flags,
            ..PointerEventInput::at(SurfaceId::ROOT, self.node(on), TimestampUs(ms * 1_000), event, 20.0, y)
        });
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
        self.taken()
    }

    fn taken(&mut self) -> Vec<NodeId> {
        let mut taken = Vec::new();
        self.surface.drain_pointer_capture_requests(&mut |request| taken.push(request.node));
        taken
    }

    fn wait(&mut self, from_ms: u64, to_ms: u64) {
        for ms in (from_ms..=to_ms).step_by(16) {
            self.surface.tick(ms);
            self.commit();
        }
    }

    fn key(&mut self, key: &str, ms: u64) {
        let mut batch = EventBatchBuf::new();
        batch.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node: self.node("card"),
            timestamp: TimestampUs(ms * 1_000),
            key,
            code: key,
            key_code: 0,
            flags: EventFlags::EMPTY,
        });
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn see<T>(&self, see: impl FnOnce(DragDropCoordinator) -> T) -> T {
        self.surface.runtime().run(|| see(self.coord))
    }

    fn is_dragging(&self) -> bool {
        self.see(|coord| coord.is_dragging())
    }

    /// How large the preview is, if there is one.
    fn preview(&self) -> Option<f32> {
        let store = self.surface.store();
        let hand = store.find_by_test_id("hand")?;
        Some(store.try_row::<Transform>(store.children(hand)[0]).map_or(1.0, |row| row.scale_x()))
    }
}

/// People hold a card by what is in it: its title. That can go away while they drag it. A pen takes the card when it
/// comes down, and a finger when it has held still: with the next frame, or with a move that comes first.
#[test]
fn a_drag_gives_the_pointer_to_the_card_and_goes_on_when_the_title_loses_it() {
    const CASES: [(u8, bool); 3] =
        [(NV_POINTER_TYPE_TOUCH, true), (NV_POINTER_TYPE_TOUCH, false), (NV_POINTER_TYPE_PEN, true)];
    for (pointer, has_frames) in CASES {
        let case = format!("{pointer} {has_frames}");
        let mut desk = Desk::new();
        let card = desk.node("card");
        let mut taken = desk.point(PointerDown, "title", pointer, 20.0, 100);
        assert_eq!(taken.is_empty(), pointer == NV_POINTER_TYPE_TOUCH, "{case}: a finger may still scroll");
        if has_frames {
            desk.wait(116, 700);
            taken.extend(desk.taken());
        } else {
            taken.extend(desk.point(PointerMove, "title", pointer, 21.0, 700));
        }
        assert_eq!(taken, [card], "{case}: once, and to the card");
        assert_eq!(desk.is_dragging(), pointer == NV_POINTER_TYPE_TOUCH, "{case}");
        desk.point(Lost, "title", pointer, 20.0, 716);
        let activated = desk.point(PointerMove, "card", pointer, 40.0, 716);
        let expected = if pointer == NV_POINTER_TYPE_PEN { vec![card] } else { vec![] };
        assert_eq!(activated, expected, "{case}: the pen promotes its press capture to a drag");
        assert!(desk.is_dragging(), "{case}");
        assert!(desk.point(PointerMove, "card", pointer, 200.0, 732).is_empty(), "{case}");
        assert_eq!(desk.see(|coord| coord.overlay_pose().rect.y), 190.0, "{case}");
        desk.point(PointerUp, "card", pointer, 200.0, 748);
        assert!(!desk.is_dragging(), "{case}");
    }
}

#[test]
fn a_drag_ends_when_the_card_loses_the_pointer() {
    for (event, on) in [(Lost, "card"), (PointerCancel, "card")] {
        let mut desk = Desk::new();
        desk.point(PointerDown, "title", NV_POINTER_TYPE_PEN, 20.0, 100);
        desk.point(PointerMove, "card", NV_POINTER_TYPE_PEN, 60.0, 116);
        assert!(desk.is_dragging());
        desk.point(event, on, NV_POINTER_TYPE_PEN, 60.0, 132);
        assert!(!desk.is_dragging(), "{event:?}");
    }
}

/// A finger that moves a slider does not lift the card that it is in.
#[test]
fn a_card_stays_where_it_is_when_something_in_it_takes_the_pointer() {
    let mut desk = Desk::new();
    desk.point(PointerDown, "title", NV_POINTER_TYPE_TOUCH, 20.0, 100);
    let slider = desk.node("slider");
    assert_eq!(desk.point(PointerMove, "slider", NV_POINTER_TYPE_TOUCH, 21.0, 116), [slider]);
    desk.point(Lost, "title", NV_POINTER_TYPE_TOUCH, 21.0, 120);
    desk.wait(132, 900);
    assert!(!desk.is_dragging());
}

/// People press Escape and look at what they did before they let go of the button.
#[test]
fn letting_go_after_a_cancelled_drag_is_no_click() {
    for key in ["Escape", "GoBack"] {
        let mut desk = Desk::new();
        desk.point(PointerDown, "title", NV_POINTER_TYPE_MOUSE, 20.0, 100);
        desk.point(PointerMove, "card", NV_POINTER_TYPE_MOUSE, 60.0, 116);
        assert!(desk.is_dragging());
        desk.key(key, 200);
        assert!(!desk.is_dragging(), "{key}");
        desk.point(PointerMove, "card", NV_POINTER_TYPE_MOUSE, 90.0, 4_000);
        assert!(!desk.is_dragging(), "{key}: it does not start again");
        desk.point(PointerUp, "card", NV_POINTER_TYPE_MOUSE, 20.0, 5_000);
        desk.point(Press, "card", NV_POINTER_TYPE_MOUSE, 20.0, 5_001);
        assert_eq!(desk.pressed.get(), 0, "{key}");
        // The next click is one.
        desk.point(PointerDown, "card", NV_POINTER_TYPE_MOUSE, 20.0, 9_000);
        desk.point(PointerUp, "card", NV_POINTER_TYPE_MOUSE, 20.0, 9_010);
        desk.point(Press, "card", NV_POINTER_TYPE_MOUSE, 20.0, 9_011);
        assert_eq!(desk.pressed.get(), 1, "{key}");
    }
}

#[test]
fn a_card_makes_room_for_a_name_and_goes_into_it() {
    let mut desk = Desk::new();
    desk.point(PointerDown, "title", NV_POINTER_TYPE_MOUSE, 20.0, 100);
    desk.point(PointerMove, "card", NV_POINTER_TYPE_MOUSE, 200.0, 116);
    assert_eq!(desk.preview(), Some(1.0));
    desk.point(PointerMove, "card", NV_POINTER_TYPE_MOUSE, 415.0, 132);
    assert_eq!(desk.see(|coord| coord.active_target().map(|hit| hit.container)), Some(CLOSED));
    assert!(desk.preview().is_some_and(|size| size < 0.6));
    let held = desk.see(|coord| coord.overlay_pose());
    assert_eq!(held.aside().1 + held.rect.y, 415.0 + 28.0, "it hangs below the pointer");
    desk.point(PointerUp, "card", NV_POINTER_TYPE_MOUSE, 415.0, 148);
    desk.wait(164, 196);
    let pose = desk.see(|coord| coord.overlay_pose());
    assert_eq!((pose.rect, pose.aside()), (held.rect, held.aside()), "it stays where people let go of it");
    assert!(pose.opacity < 1.0 && desk.preview().is_some_and(|size| size < 0.6), "and is gone soon");
    desk.wait(212, 900);
    assert_eq!(desk.preview(), None);
}

#[test]
fn a_card_grows_again_when_it_goes_back_from_a_name() {
    let mut desk = Desk::new();
    desk.point(PointerDown, "title", NV_POINTER_TYPE_MOUSE, 20.0, 100);
    desk.point(PointerMove, "card", NV_POINTER_TYPE_MOUSE, 415.0, 116);
    assert!(desk.preview().is_some_and(|size| size < 0.6));
    desk.key("Escape", 132);
    assert_eq!(desk.preview(), Some(1.0));
    let pose = desk.see(|coord| coord.overlay_pose());
    assert!(pose.cancelled && pose.opacity == 1.0);
}

/// Raw samples go through the scene before reaching the view, including capture changes,
/// gesture deadlines, layout and any subtree replacement caused by the drag.
mod raw;
