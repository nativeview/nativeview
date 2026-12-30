//! `Draggable` and `Droppable` on nodes that have a role and keys of their own, as the cards of a board.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, LayoutEventInput, NV_POINTER_TYPE_MOUSE, PointerEventInput,
    ScrollEvent, ScrollEventInput, SurfaceId, TimestampUs,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_primitives::dnd::{
    ContainerDescriptor, DndContainerId, DndEvent, DndItemId, DndRect, DragDropConfig, DragDropCoordinator, Draggable, Droppable,
    ItemDescriptor, Root, ScrollContainerState,
};
use nativeview_reactive::{Callback, LocalSignal, Signal};
use nativeview_store::NodeId;
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, Interaction, Overflow, Scroll, TouchAction};
use nativeview_view::{AnyView, IntoAnyView, Node, ReactiveSurface, Show};

/// Where a lane was asked to scroll to.
type Scrolled = Rc<RefCell<Vec<(f32, f32)>>>;

/// A screen with two lanes of 200 by 400 pixels next to each other, and a card in the first one.
struct Board {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    events: Rc<RefCell<Vec<DndEvent>>>,
    scrolled: Scrolled,
    coord: DragDropCoordinator,
    is_there: Signal<bool>,
    is_locked: Signal<bool>,
    action: LocalSignal<TouchAction>,
    frame: u64,
}

fn lane(id: &'static str, scrolled: Option<Scrolled>, cards: AnyView) -> AnyView {
    let place = DndContainerId::of(id);
    let drop = Droppable::new(move || ContainerDescriptor {
        scroll: Some(ScrollContainerState { allow_y: true, ..ScrollContainerState::new(place) }),
        ..ContainerDescriptor::new(place, id)
    });
    let drop = match scrolled {
        Some(scrolled) => drop.scroll_to(move |x, y| scrolled.borrow_mut().push((x, y))),
        None => drop,
    };
    Node::new().test_id(id).with(drop).child(cards).into_any_view()
}

impl Board {
    fn new() -> Self {
        Self::with_action(None)
    }

    fn with_action(before: Option<bool>) -> Self {
        let events = Rc::new(RefCell::new(Vec::new()));
        let scrolled = Rc::new(RefCell::new(Vec::new()));
        let found = Rc::new(RefCell::new(None));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, {
            let (events, scrolled, found) = (Rc::clone(&events), Rc::clone(&scrolled), Rc::clone(&found));
            move || {
                let hears = Callback::new(move |event| events.borrow_mut().push(event));
                let coord = DragDropCoordinator::new(DragDropConfig::default(), Some(hears));
                let (is_there, is_locked) = (Signal::new(true), Signal::new(false));
                let action = LocalSignal::new(TouchAction::PAN_X);
                *found.borrow_mut() = Some((coord, is_there, is_locked, action));
                let card = Show::new(move || is_there.get(), move || {
                    let grab = Draggable::new(move || ItemDescriptor {
                        disabled: is_locked.get(),
                        ..ItemDescriptor::new(DndItemId::of("card"), DndContainerId::of("lead"), 0, "Card")
                    });
                    let card = Node::new().test_id("card");
                    let app = nativeview_view::table_effect(move || action.get(), |tx, node, value: &TouchAction| {
                        tx.edit::<Interaction>(node).touch_action(*value);
                    });
                    match before {
                        Some(true) => card.with(app).with(grab),
                        Some(false) => card.with(grab).with(app),
                        None => card.with(grab),
                    }
                });
                let lanes = (lane("lead", Some(scrolled), card.into_any_view()), lane("won", None, ().into_any_view()));
                let page = TypedStyle::new().overflow_y(Overflow::Auto);
                Node::new().test_id("page").style(page).child(Root::builder().coordinator(coord).children(AnyView::new(lanes)).build())
            }
        });
        // The board is made with the first frame.
        let mut backend = HeadlessBackend::new();
        surface.commit_to(FrameId(1), &mut backend).expect("commit");
        let (coord, is_there, is_locked, action) = found.borrow().expect("a board");
        let mut board = Self { surface, backend, events, scrolled, coord, is_there, is_locked, action, frame: 1 };
        let mut batch = EventBatchBuf::new();
        for (id, x, height) in [("lead", 0.0, 400.0), ("won", 200.0, 400.0), ("card", 0.0, 60.0)] {
            batch.push_layout(LayoutEventInput {
                surface: SurfaceId::ROOT,
                node: board.node(id),
                timestamp: TimestampUs(1_000),
                x,
                y: 0.0,
                width: 200.0,
                height,
            });
        }
        batch.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node: board.node("won"),
            timestamp: TimestampUs(1_000),
            x: 0.0,
            y: 0.0,
            content_width: 200.0,
            content_height: 4_000.0,
        });
        board.surface.dispatch_events(batch.as_validated());
        // Whoever scrolls a lane says where it is.
        board.act(|board| board.coord.update_container_scroll(DndContainerId::of("lead"), 0.0, 0.0, 200.0, 4_000.0));
        board
    }

    fn commit(&mut self) {
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.backend).expect("commit");
    }

    fn node(&self, id: &str) -> NodeId {
        self.surface.store().find_by_test_id(id).expect("a node")
    }

    /// What a mouse does on a node.
    fn mouse(&mut self, event: InteractionEvent, on: &str, x: f32, y: f32, ms: u64) {
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            event,
            surface: SurfaceId::ROOT,
            node: self.node(on),
            timestamp: TimestampUs(ms * 1_000),
            x,
            y,
            pointer_id: 7,
            buttons: u32::from(event != InteractionEvent::PointerUp) as _,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            primary: true,
            flags: EventFlags::EMPTY,
            norm: None,
        });
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn wait(&mut self, from_ms: u64, to_ms: u64) {
        for ms in (from_ms..to_ms).step_by(16) {
            self.surface.tick(ms);
            self.commit();
        }
    }

    fn scroll_page(&mut self, y: f32) {
        let mut batch = EventBatchBuf::new();
        let (surface, node, timestamp) = (SurfaceId::ROOT, self.node("page"), TimestampUs(1_000));
        batch.push_scroll(ScrollEventInput { surface, node, timestamp, x: 0.0, y, content_width: 0.0, content_height: 0.0 });
        self.surface.dispatch_events(batch.as_validated());
        self.commit();
    }

    fn act(&mut self, act: impl FnOnce(&Self)) {
        self.surface.runtime().run(|| act(self));
        self.commit();
    }
}

#[test]
fn a_node_with_the_modifiers_has_no_role_and_no_stop_of_its_own() {
    let board = Board::new();
    let store = board.surface.store();
    for id in ["card", "lead"] {
        let node = board.node(id);
        assert!(store.try_row::<Accessibility>(node).is_none_or(|row| row.role().is_none()), "{id}");
        assert!(store.try_row::<Interaction>(node).is_none_or(|row| !row.focusable() && row.tab_index().is_none()), "{id}");
    }
    let row = store.try_row::<Interaction>(board.node("card")).expect("it hears of the pointer");
    assert_eq!(row.touch_action(), TouchAction::AUTO);
}

#[test]
fn a_card_goes_to_the_lane_that_people_drop_it_on() {
    let mut board = Board::new();
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 100);
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 200.0, 116);
    let touch = board.surface.store().try_row::<Interaction>(board.node("card")).expect("a row").touch_action();
    assert_eq!(touch, TouchAction::NONE);
    board.mouse(InteractionEvent::PointerUp, "won", 300.0, 200.0, 132);
    let ends = board.events.borrow().iter().find_map(|event| match event {
        DndEvent::DragEnd { item, from_container, to_container, target_item, .. } => {
            Some((*item, *from_container, *to_container, *target_item))
        }
        _ => None,
    });
    let place = DndContainerId::of;
    assert_eq!(ends, Some((DndItemId::of("card"), place("lead"), place("won"), None)));
}

#[test]
fn nobody_picks_up_a_card_that_is_locked() {
    let mut board = Board::new();
    board.act(|board| board.is_locked.set(true));
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 100);
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 200.0, 116);
    board.mouse(InteractionEvent::PointerUp, "won", 300.0, 200.0, 132);
    assert!(board.events.borrow().is_empty(), "{:?}", board.events.borrow());
    // Without the lock, it goes on as before.
    board.act(|board| board.is_locked.set(false));
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 200);
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 200.0, 216);
    assert!(matches!(board.events.borrow().first(), Some(DndEvent::DragStart { .. })));
}

#[test]
fn a_card_that_goes_away_is_not_in_the_hand_any_more() {
    let mut board = Board::new();
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 100);
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 200.0, 116);
    board.act(|board| board.is_there.set(false));
    board.act(|board| assert_eq!(board.coord.active_item(), None));
    assert!(matches!(board.events.borrow().last(), Some(DndEvent::DragCancel { .. })), "{:?}", board.events.borrow());
}

/// A virtual list counts the requests to scroll itself. Another one who counts them too could give one the number of the
/// last one, and then nothing would happen.
#[test]
fn a_lane_that_scrolls_itself_is_told_where_to_and_its_node_is_not_asked() {
    let mut board = Board::new();
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 100);
    board.mouse(InteractionEvent::PointerMove, "lead", 100.0, 395.0, 116);
    board.wait(132, 500);
    let scrolled = board.scrolled.borrow().clone();
    assert!(scrolled.len() > 2 && scrolled.iter().all(|(x, y)| *x == 0.0 && *y > 0.0), "{scrolled:?}");
    let asked = |board: &Board, id: &str| {
        board.surface.store().try_row::<Scroll>(board.node(id)).map_or(0, |row| row.requested_scroll_seq())
    };
    assert_eq!((asked(&board, "lead"), asked(&board, "won")), (0, 0));
    // The other one has nobody who scrolls it, so its node is asked.
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 395.0, 516);
    let before = board.scrolled.borrow().len();
    board.wait(532, 900);
    assert!(asked(&board, "won") > 0);
    assert!(board.scrolled.borrow().len() <= before + 1, "{before} {}", board.scrolled.borrow().len());
}

/// The layout has the card at 0, and people see it 20 pixels above that.
#[test]
fn a_board_in_a_page_that_is_scrolled_has_its_cards_where_people_see_them() {
    let mut board = Board::new();
    let is_heard = |board: &Board| {
        let row = board.surface.store().try_row::<Scroll>(board.node("page"));
        row.is_some_and(|row| row.listeners().contains(ScrollEvent::Scroll))
    };
    let hand = |board: &Board| board.surface.runtime().run(|| board.coord.overlay_pose());
    assert!(!is_heard(&board));
    board.mouse(InteractionEvent::PointerDown, "card", 30.0, 30.0, 100);
    assert!(is_heard(&board), "while somebody holds a card, it matters");
    board.scroll_page(20.0);
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 200.0, 116);
    assert_eq!(hand(&board).rect, DndRect::new(270.0, 150.0, 200.0, 60.0));
    // The lane ends at 380 now.
    board.mouse(InteractionEvent::PointerMove, "won", 300.0, 370.0, 132);
    let lane = |board: &Board| board.surface.runtime().run(|| board.coord.active_target()).map(|hit| hit.rect);
    assert_eq!(lane(&board), Some(DndRect::new(200.0, -20.0, 200.0, 400.0)));
    board.scroll_page(50.0);
    assert_eq!(lane(&board), Some(DndRect::new(200.0, -50.0, 200.0, 400.0)));
    board.mouse(InteractionEvent::PointerCancel, "won", 300.0, 370.0, 148);
    assert!(is_heard(&board), "it still flies back");
    board.wait(164, 5_000);
    assert!(!hand(&board).visible && !is_heard(&board));
}

#[test]
fn dragging_borrows_the_apps_touch_action_only_while_active() {
    for before in [false, true] {
        let mut board = Board::with_action(Some(before));
        let action = |b: &Board| b.surface.store().try_row::<Interaction>(b.node("card")).expect("card").touch_action();
        assert_eq!(action(&board), TouchAction::PAN_X);
        board.act(|b| b.is_locked.set(true));
        assert_eq!(action(&board), TouchAction::PAN_X);
        board.act(|b| b.is_locked.set(false));
        board.act(|b| b.action.set(TouchAction::PAN_Y));
        board.act(|b| b.is_locked.set(true));
        assert_eq!(action(&board), TouchAction::PAN_Y);
        board.act(|b| b.is_locked.set(false));
        for change in [false, true] {
            board.mouse(InteractionEvent::PointerDown, "card", 30., 30., 100);
            board.mouse(InteractionEvent::PointerMove, "card", 50., 30., 116);
            assert_eq!(action(&board), TouchAction::NONE);
            if change {
                board.act(|b| b.action.set(TouchAction::PAN_X));
                board.act(|b| b.is_locked.set(true));
            }
            board.mouse(InteractionEvent::PointerUp, "card", 50., 30., 132);
            assert_eq!(action(&board), if change { TouchAction::PAN_X } else { TouchAction::PAN_Y });
        }
    }
}

#[test]
fn app_writes_during_drag_survive_release_and_cancellation() {
    for before in [false, true] {
        for end in [InteractionEvent::PointerUp, InteractionEvent::PointerCancel] {
            for new in [TouchAction::PAN_X, TouchAction::PAN_Y, TouchAction::NONE, TouchAction::AUTO] {
                let mut board = Board::with_action(Some(before));
                let action = |b: &Board| b.surface.store().row::<Interaction>(b.node("card")).touch_action();
                assert_eq!(action(&board), TouchAction::PAN_X);
                board.mouse(InteractionEvent::PointerDown, "card", 30., 30., 100);
                board.mouse(InteractionEvent::PointerMove, "card", 50., 30., 116);
                assert_eq!(action(&board), TouchAction::NONE);
                board.act(|b| b.action.set(new));
                assert_eq!(action(&board), TouchAction::NONE, "drag remains in control until release");
                board.mouse(end, "card", 50., 30., 132);
                assert_eq!(action(&board), new, "app before drag modifier {before}, {end:?}");
            }
        }
    }
}
