//! A listener says which requests for a context menu it takes.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, MenuSource, SurfaceId, TimestampUs};
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Interaction;
use nativeview_view::{MenuInput, MenuInputs, Node, ReactiveSurface, TypedEventModifier, WhenModifier};

type Log = Rc<RefCell<Vec<(&'static str, MenuInput)>>>;

fn tell(log: &Log, who: &'static str) -> impl Fn(&mut nativeview_view::EventCx<'_, nativeview_abi::ValidatedEvent<'_>>) + 'static {
    let log = Rc::clone(log);
    move |cx| log.borrow_mut().push((who, cx.event().menu_input()))
}

/// Asks for the menu of `menu` with each input, and returns who heard of it.
fn ask(surface: &mut ReactiveSurface, log: &Log) -> Vec<(&'static str, MenuInput)> {
    let node = surface.store().find_by_test_id("menu").expect("the node");
    for input in MenuInput::ALL {
        let mut events = EventBatchBuf::new();
        let source = MenuSource { input, ..MenuSource::default() };
        events.push_context_menu_from(SurfaceId::ROOT, node, TimestampUs(1), 1.0, 2.0, source);
        let _ = surface.dispatch_events(events.as_validated());
    }
    log.take()
}

fn taken(surface: &ReactiveSurface) -> MenuInputs {
    let node = surface.store().find_by_test_id("menu").expect("the node");
    surface.store().try_row::<Interaction>(node).expect("a row").menu_inputs()
}

#[test]
fn a_listener_hears_the_requests_it_takes() {
    use MenuInput::{Keyboard, Pointer, Touch};
    for (inputs, expected) in [
        (MenuInputs::of(Touch), vec![("own", Touch)]),
        (MenuInputs::of(Pointer), vec![("own", Pointer), ("own", Keyboard)]),
        (MenuInputs::of(Keyboard), vec![("own", Pointer), ("own", Keyboard)]),
        (MenuInputs::ALL, vec![("own", Pointer), ("own", Touch), ("own", Keyboard)]),
    ] {
        let log = Log::default();
        let own = tell(&log, "own");
        let own = RefCell::new(Some(own));
        let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            Node::new().test_id("menu").on_context_menu_for(inputs, own.take().expect("once"))
        });
        surface.reconcile(FrameId(1));
        assert_eq!(taken(&surface), inputs);
        assert_eq!(ask(&mut surface, &log), expected);
    }
}

#[test]
fn a_node_takes_what_any_of_its_listeners_takes_while_it_is_there() {
    use MenuInput::{Keyboard, Pointer, Touch};
    let log = Log::default();
    let shown = Rc::new(RefCell::new(None));
    let (out, toggle) = (Rc::clone(&log), Rc::clone(&shown));
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (on, out) = (Signal::new(false), Rc::clone(&out));
        *toggle.borrow_mut() = Some(on);
        Node::new().test_id("menu").on_context_menu_for(Touch, tell(&out, "finger")).with(WhenModifier::new(on, move || {
            TypedEventModifier::<Interaction> {
                event: nativeview_abi::InteractionEvent::ContextMenu,
                listener: Rc::new(tell(&out, "any")),
            }
        }))
    });
    surface.reconcile(FrameId(1));
    let on = shown.borrow().expect("mounted");
    for frame in [2, 4] {
        assert_eq!(taken(&surface), MenuInputs::TOUCH);
        assert_eq!(ask(&mut surface, &log), [("finger", Touch)]);
        surface.run_in_runtime(|| on.set(true));
        surface.reconcile(FrameId(frame));
        assert_eq!(taken(&surface), MenuInputs::ALL);
        assert_eq!(ask(&mut surface, &log), [("any", Pointer), ("finger", Touch), ("any", Touch), ("any", Keyboard)]);
        surface.run_in_runtime(|| on.set(false));
        surface.reconcile(FrameId(frame + 1));
    }
}

#[test]
fn a_request_says_how_with_which_pointer_and_with_which_modifiers() {
    use nativeview_abi::{EventFlags, NV_POINTER_TYPE_PEN};
    let mut events = EventBatchBuf::new();
    let node = nativeview_store::NodeId::new(3, 1);
    events.push_context_menu(SurfaceId::ROOT, node, TimestampUs(1), 1.0, 2.0);
    let input_flags = EventFlags::MOD_SHIFT | EventFlags::MOD_REPEAT | EventFlags::IN_TEXT_INPUT;
    let source = MenuSource { input: MenuInput::Touch, pointer_type: NV_POINTER_TYPE_PEN, input_flags };
    events.push_context_menu_from(SurfaceId::ROOT, node, TimestampUs(2), 3.0, 4.0, source);
    events.set_target_local_norm(1, 0.25, 0.75);
    let told: Vec<_> = events
        .as_validated()
        .iter()
        .map(|ev| (ev.x(), ev.y(), ev.menu_input(), ev.pointer_type(), ev.flags().modifiers(), ev.target_norm_y()))
        .collect();
    assert_eq!(
        told,
        [
            (1.0, 2.0, MenuInput::Pointer, 0, EventFlags::EMPTY, None),
            (3.0, 4.0, MenuInput::Touch, NV_POINTER_TYPE_PEN, EventFlags::MOD_SHIFT, Some(0.75)),
        ]
    );
}
