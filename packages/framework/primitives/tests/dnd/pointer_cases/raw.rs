use super::*;
use nativeview_abi::RawPointerInput;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_primitives::dnd::{Container, DndEvent, Handle, Sortable};
use nativeview_reactive::{Callback, Signal};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::ScrollAxes;
use nativeview_view::{ScrollProps, Show};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Action {
    Start(DndItemId),
    End(DndItemId),
    Cancel(DndItemId),
    Menu,
    Click,
    Popover,
}
use Action::*;

#[derive(Clone, Copy)]
enum Cards {
    Handles,
    Disabled,
    PopoverMenu(bool),
    List { locked: bool, ancestor_menu: bool },
}

struct Board {
    view: ReactiveSurface,
    host: HeadlessBackend,
    actions: Rc<RefCell<Vec<Action>>>,
    lock: Rc<Cell<Option<Signal<bool>>>>,
    ms: u64,
}

const A: DndItemId = DndItemId::of("a");
const B: DndItemId = DndItemId::of("b");

fn fill() -> TypedStyle {
    TypedStyle::new().width_pct(100.).height_pct(100.)
}

fn handles(coord: DragDropCoordinator) -> AnyView {
    let card = |index: usize| {
        let handle = Show::new(move || index != 0 || !coord.is_item_dragging(A), move || {
            Handle::builder().test_id(if index == 0 { "first grip" } else { "second grip" })
                .nv_style(TypedStyle::new().width_px(60.).height_px(60.))
                .children(AnyView::new(Node::new().style(fill()).on_press(|_| {}))).build()
        });
        Sortable::builder().item_id(["a", "b"][index]).index(index).label("Card").handle_only(true)
            .nv_style(TypedStyle::new().width_px(200.).height_px(60.))
            .children(AnyView::new(handle)).build()
    };
    AnyView::new(Container::builder().container_id("lane").label("Lane")
        .nv_style(TypedStyle::new().width_px(200.).height_px(300.))
        .children(AnyView::new((card(0), card(1)))).build())
}

fn list(actions: Rc<RefCell<Vec<Action>>>, locked: Signal<bool>, ancestor_menu: bool) -> AnyView {
    let cards = (0..8).map(|i| {
        let id = DndItemId::of(&format!("card{i}"));
        let (press, menu) = (Rc::clone(&actions), Rc::clone(&actions));
        let hit = Node::new().style(fill()).on_press(move |_| press.borrow_mut().push(Click));
        let mut card = Node::new().style(TypedStyle::new().width_pct(100.).height_px(100.).flex_shrink(0.))
            .with(Draggable::new(move || ItemDescriptor {
                disabled: locked.get(), ..ItemDescriptor::new(id, OPEN, i, "Card")
            }));
        if !ancestor_menu {
            card = card.on_context_menu(move |_| menu.borrow_mut().push(Menu));
        }
        AnyView::new(card.child(hit))
    }).collect::<Vec<_>>();
    let mut lane = lane(OPEN, "list", false).style(fill().flex_col())
        .with(ScrollProps::new().axes(ScrollAxes::Vertical));
    if ancestor_menu {
        lane = lane.on_context_menu(move |_| actions.borrow_mut().push(Menu));
    }
    AnyView::new(lane.children(cards))
}

impl Board {
    fn new(runtime_engine: bool, cards: Cards) -> Self {
        Self::configured(runtime_engine, cards, DragDropConfig::default())
    }

    fn configured(runtime_engine: bool, cards: Cards, config: DragDropConfig) -> Self {
        let mut host = HeadlessBackend::new();
        host.set_viewport(SurfaceId::ROOT, Viewport { width: 400., height: 600., scale_factor: 1. });
        if runtime_engine {
            host.set_gesture_engine(Box::new(nativeview_gestures::RuntimeGestureEngine::new()));
        }
        let actions = Rc::new(RefCell::new(Vec::new()));
        let lock = Rc::new(Cell::new(None));
        let (out, found) = (Rc::clone(&actions), Rc::clone(&lock));
        let view = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let log = Rc::clone(&out);
            let callback = Callback::new(move |event| {
                let action = match event {
                    DndEvent::DragStart { item, .. } => Start(item),
                    DndEvent::DragEnd { item, .. } => End(item),
                    DndEvent::DragCancel { item, .. } => Cancel(item),
                    _ => return,
                };
                log.borrow_mut().push(action);
            });
            let coord = DragDropCoordinator::new(config, Some(callback));
            let children = match cards {
                Cards::Handles => handles(coord),
                Cards::Disabled => {
                    let child = Node::new().style(fill()).on_press(move |_| out.borrow_mut().push(Click));
                    AnyView::new(Sortable::builder().item_id("a").container_id("lane").index(0usize)
                        .label("Card").disabled(true).nv_style(fill()).children(AnyView::new(child)).build())
                }
                Cards::PopoverMenu(own) => {
                    use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
                    use nativeview_view::table_fn;
                    let mut pop = Node::new().test_id("popover").style(fill())
                        .with(table_fn(|tx, node| {
                            tx.edit::<Overlay>(node).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
                        }));
                    if own {
                        let log = Rc::clone(&out);
                        pop = pop.on_context_menu(move |_| log.borrow_mut().push(Popover));
                    }
                    let row = Node::new().style(fill()).on_context_menu(move |_| out.borrow_mut().push(Menu));
                    AnyView::new(row.child(pop.child(Node::new().style(fill()).on_press(|_| {}))))
                }
                Cards::List { locked, ancestor_menu } => {
                    let signal = Signal::new(locked);
                    found.set(Some(signal));
                    list(out, signal, ancestor_menu)
                }
            };
            Root::builder().coordinator(coord).nv_style(fill()).children(children).build()
        });
        let mut board = Self { view, host, actions, lock, ms: 100 };
        board.wait(32);
        board
    }

    fn wait(&mut self, delay: u64) {
        let end = self.ms + delay;
        while self.ms < end {
            self.frame(end.min(self.ms + 16));
        }
    }

    fn frame(&mut self, now: u64) {
        self.ms = now;
        self.view.tick(self.ms);
        self.view.commit_to(FrameId(self.ms), &mut self.host).expect("commit");
        let mut events = EventBatchBuf::new();
        self.host.drain_events(&mut events);
        self.view.dispatch_events(events.as_validated());
        let requests = nativeview_engine::tracker::PointerCaptureRequests::collect(|sink| {
            self.view.drain_pointer_capture_requests(sink);
        });
        for &req in requests.as_slice() {
            let _ = self.host.request_pointer_capture(self.view.store(), req);
        }
        events.clear();
        self.host.tick_gestures(self.view.store(), self.ms, &mut events);
        self.view.dispatch_events(events.as_validated());
    }

    fn send(&mut self, pointer_type: u8, pointer_id: u32, event: InteractionEvent, y: f32) {
        self.sample(pointer_type, pointer_id, event, y, 0);
        self.wait(16);
    }

    fn sample(&mut self, pointer_type: u8, pointer_id: u32, event: InteractionEvent, y: f32, button: u8) {
        let mut raw = EventBatchBuf::new();
        raw.push_pointer_raw(RawPointerInput {
            pointer_type, pointer_id, buttons: u16::from(event != PointerUp) << button,
            flags: EventFlags::EMPTY.with_pointer_button(button),
            ..RawPointerInput::at(SurfaceId::ROOT, TimestampUs((self.ms + 16) * 1000), event, 30., y)
        });
        let ev = raw.as_validated().get(0).expect("raw sample");
        let mut events = EventBatchBuf::new();
        self.host.dispatch_pointer(self.view.store(), &ev, &mut events).expect("pointer");
        self.view.dispatch_events(events.as_validated());
    }

    fn touch(&mut self, event: InteractionEvent, y: f32) {
        self.send(NV_POINTER_TYPE_TOUCH, 9, event, y);
    }

    fn take(&self) -> Vec<Action> {
        std::mem::take(&mut *self.actions.borrow_mut())
    }

    fn set_locked(&mut self, locked: bool) {
        self.view.runtime().run(|| self.lock.get().expect("list").set(locked));
        self.wait(32);
    }
}

#[test]
fn swapping_a_handle_for_a_placeholder_keeps_this_and_the_next_drag_working() {
    for runtime in [false, true] {
        for device in [NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH] {
            let mut board = Board::new(runtime, Cards::Handles);
            let mut results = Vec::new();
            for (id, y) in [(9, 30.), (10, 90.)] {
                board.send(device, id, PointerDown, y);
                if device == NV_POINTER_TYPE_TOUCH {
                    board.wait(320);
                } else {
                    board.send(device, id, PointerMove, y + 20.);
                }
                if id == 9 {
                    assert!(board.view.store().find_by_test_id("first grip").is_none());
                }
                board.send(device, id, PointerMove, 240.);
                board.send(device, id, PointerUp, 260.);
                board.wait(800);
                results.push(board.take());
            }
            assert_eq!(results, [vec![Start(A), End(A)], vec![Start(B), End(B)]], "{runtime} {device}");
        }
    }
}

#[test]
fn a_second_finger_on_a_different_card_cannot_take_the_first_drag() {
    for runtime in [false, true] {
        let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu: false });
        board.touch(PointerDown, 150.);
        board.wait(320);
        let held = DndItemId::of("card1");
        assert_eq!(board.take(), [Start(held)]);
        board.send(NV_POINTER_TYPE_TOUCH, 10, PointerDown, 350.);
        board.touch(PointerMove, 190.);
        board.touch(PointerUp, 270.);
        assert_eq!(board.take(), [End(held)], "runtime {runtime}");
        board.send(NV_POINTER_TYPE_TOUCH, 10, PointerUp, 350.);
    }
}

#[test]
fn holding_an_active_drag_past_the_menu_deadline_never_opens_a_menu() {
    for runtime in [false, true] {
        for ancestor_menu in [false, true] {
            for moved in [false, true] {
                let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu });
                board.touch(PointerDown, 150.);
                board.wait(320);
                let held = DndItemId::of("card1");
                assert_eq!(board.take(), [Start(held)]);
                if moved {
                    board.touch(PointerMove, 151.);
                }
                board.wait(320);
                board.touch(PointerMove, 240.);
                board.touch(PointerUp, 270.);
                assert_eq!(board.take(), [End(held)], "runtime {runtime}, ancestor {ancestor_menu}, moved {moved}");
            }
        }
    }
}

#[test]
fn a_pen_resting_on_a_card_still_opens_its_menu() {
    for runtime in [false, true] {
        let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu: false });
        board.send(NV_POINTER_TYPE_PEN, 9, PointerDown, 150.);
        board.wait(600);
        board.send(NV_POINTER_TYPE_PEN, 9, PointerUp, 150.);
        assert_eq!(board.take(), [Menu]);
    }
}

#[test]
fn a_disabled_drag_preserves_a_slow_tap_and_a_long_press_then_can_be_enabled_again() {
    let mut board = Board::new(true, Cards::List { locked: true, ancestor_menu: false });
    board.touch(PointerDown, 150.);
    board.wait(320);
    board.touch(PointerUp, 150.);
    assert_eq!(board.take(), [Click]);
    board.set_locked(false);
    board.touch(PointerDown, 150.);
    board.wait(320);
    board.touch(PointerMove, 260.);
    board.touch(PointerUp, 270.);
    let held = DndItemId::of("card1");
    assert_eq!(board.take(), [Start(held), End(held)]);
    board.set_locked(true);
    board.touch(PointerDown, 150.);
    board.wait(600);
    board.touch(PointerUp, 150.);
    assert_eq!(board.take(), [Menu]);
}

#[test]
fn locking_during_pickup_clears_the_contact_and_allows_a_fresh_drag() {
    for runtime in [false, true] {
        for active in [false, true] {
            let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu: false });
            let held = DndItemId::of("card1");
            board.touch(PointerDown, 150.);
            board.wait(if active { 320 } else { 100 });
            board.set_locked(true);
            board.wait(320);
            board.touch(PointerUp, 240.);
            let expected = if active { vec![Start(held), Cancel(held)] } else { vec![] };
            assert_eq!(board.take(), expected);
            board.set_locked(false);
            board.touch(PointerDown, 150.);
            board.wait(320);
            board.touch(PointerMove, 260.);
            board.touch(PointerUp, 270.);
            assert_eq!(board.take(), [Start(held), End(held)]);
        }
    }
}

#[test]
fn disabling_a_drag_preserves_hold_then_swipe_scrolling() {
    let mut board = Board::new(true, Cards::List { locked: false, ancestor_menu: true });
    board.set_locked(true);
    board.touch(PointerDown, 350.);
    board.wait(320);
    board.touch(PointerMove, 330.);
    board.touch(PointerMove, 150.);
    board.touch(PointerUp, 150.);
    let list = board.view.store().find_by_test_id("list").expect("scrollable list");
    assert!(board.host.scroll_offset(list).1 > 0.);
    assert_eq!(board.take(), []);
}

#[test]
fn resting_just_after_pen_pickup_never_turns_a_drag_into_a_menu() {
    for runtime in [false, true] {
        let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu: true });
        board.send(NV_POINTER_TYPE_PEN, 9, PointerDown, 150.);
        board.send(NV_POINTER_TYPE_PEN, 9, PointerMove, 156.5);
        board.wait(640);
        board.send(NV_POINTER_TYPE_PEN, 9, PointerUp, 156.5);
        let held = DndItemId::of("card1");
        assert_eq!(board.take(), [Start(held), End(held)], "runtime {runtime}");
    }
}

#[test]
fn pickup_on_the_first_frame_preempts_the_pending_hold() {
    for (hold, delay) in [(250, 260), (1, 16), (16, 16)] {
        let mut config = DragDropConfig::default();
        config.activation.touch_long_press_ms = hold;
        let mut board = Board::configured(false, Cards::List { locked: false, ancestor_menu: true }, config);
        board.sample(NV_POINTER_TYPE_TOUCH, 9, PointerDown, 150., 0);
        board.frame(board.ms + 16 + delay);
        let held = DndItemId::of("card1");
        assert_eq!(board.take(), [Start(held)], "hold {hold}");
        board.wait(640);
        board.touch(PointerUp, 150.);
        assert_eq!(board.take(), [End(held)], "hold {hold}");
    }
}

#[test]
fn a_second_finger_on_the_same_card_during_pickup_keeps_the_first_drag() {
    for runtime in [false, true] {
        let mut board = Board::new(runtime, Cards::List { locked: false, ancestor_menu: true });
        board.touch(PointerDown, 150.);
        board.wait(100);
        board.send(NV_POINTER_TYPE_TOUCH, 10, PointerDown, 154.);
        board.wait(320);
        board.touch(PointerMove, 220.);
        board.touch(PointerUp, 240.);
        board.send(NV_POINTER_TYPE_TOUCH, 10, PointerUp, 154.);
        let held = DndItemId::of("card1");
        assert_eq!(board.take(), [Start(held), End(held)], "runtime {runtime}");
    }
}

#[test]
fn disabling_sorting_keeps_child_buttons_clickable() {
    for device in [NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH] {
        let mut board = Board::new(true, Cards::Disabled);
        board.send(device, 9, PointerDown, 150.);
        board.send(device, 9, PointerUp, 150.);
        assert_eq!(board.take(), [Click], "device {device}");
    }
}

#[test]
fn a_popover_owns_its_context_menu_even_if_it_has_no_listener() {
    for own in [false, true] {
        for on_down in [false, true] {
            for device in [NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH] {
                let mut board = Board::new(false, Cards::PopoverMenu(own));
                board.host.scene_mut().set_context_menu_on_secondary_down(on_down);
                let button = if device == NV_POINTER_TYPE_MOUSE { 2 } else { 0 };
                board.sample(device, 9, PointerDown, 150., button);
                board.wait(640);
                board.sample(device, 9, PointerUp, 150., button);
                let expected = if own { vec![Popover] } else { vec![] };
                assert_eq!(board.take(), expected, "own {own}, down {on_down}, device {device}");
            }
        }
    }
}

#[test]
fn a_zero_hold_delay_does_not_consume_a_short_tap() {
    for runtime in [false, true] {
        let mut config = DragDropConfig::default();
        config.activation.touch_long_press_ms = 0;
        let mut board = Board::configured(runtime, Cards::List { locked: false, ancestor_menu: true }, config);
        board.touch(PointerDown, 150.);
        board.wait(32);
        board.touch(PointerUp, 150.);
        assert_eq!(board.take(), [Click], "runtime {runtime}");
    }
}

fn zero_delay_drag(runtime: bool) {
    let mut config = DragDropConfig::default();
    config.activation.touch_long_press_ms = 0;
    for step in 3..=24 {
        let mut board = Board::configured(runtime, Cards::List { locked: false, ancestor_menu: true }, config);
        let list = board.view.store().find_by_test_id("list").expect("scrollable list");
        let held = DndItemId::of("card3");
        board.touch(PointerDown, 350.);
        board.wait(100);
        assert_eq!(board.take(), [], "a rest is not a drag");
        let mut y = 350.;
        for _ in 0..4 {
            y -= step as f32;
            board.touch(PointerMove, y);
        }
        board.touch(PointerUp, y);
        assert_eq!(board.take(), [Start(held), End(held)], "step {step} px, offset {:?}", board.host.scroll_offset(list));
        assert_eq!(board.host.scroll_offset(list).1, 0., "step {step} px");
    }
}

#[test]
fn zero_hold_delay_drags_before_the_default_engine_can_scroll() {
    zero_delay_drag(false);
}

#[test]
fn zero_hold_delay_drags_before_the_runtime_engine_can_scroll() {
    zero_delay_drag(true);
}

#[test]
fn zero_hold_delay_releases_panning_when_the_grip_is_disabled() {
    for runtime in [false, true] {
        let mut config = DragDropConfig::default();
        config.activation.touch_long_press_ms = 0;
        let mut board = Board::configured(runtime, Cards::List { locked: false, ancestor_menu: true }, config);
        let list = board.view.store().find_by_test_id("list").expect("scrollable list");
        board.set_locked(true);
        board.touch(PointerDown, 350.);
        board.touch(PointerMove, 326.);
        board.touch(PointerMove, 302.);
        board.touch(PointerUp, 302.);
        assert!(board.host.scroll_offset(list).1 > 0.);
        assert_eq!(board.take(), []);
    }
}
