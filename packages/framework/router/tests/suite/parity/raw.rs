//! Hit-tested input sent through the host's raw-pointer resolution and real layout.
mod back;
mod contacts;
mod standalone;

use InteractionEvent::*;
use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN,
    NV_POINTER_TYPE_TOUCH, RawPointerInput, SurfaceId, TimestampUs,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::Viewport;
use nativeview_reactive::create_effect;
use nativeview_router::prelude::*;
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, PointerCaptureMode};
use nativeview_view::{AnyView, LazyChildren, Node, ReactiveSurface, Text, table_fn};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};
use std::cell::Cell;
use std::rc::Rc;

define_routes! {
    enum Route {
        #[route("/books")] Books,
        #[route("/notes")] Notes,
    }
}

#[derive(Default)]
struct Observations {
    page: Cell<f32>,
    selection: Cell<u32>,
    reveal: Cell<f32>,
    open: Cell<bool>,
    child_capture: Cell<bool>,
    moves: Cell<usize>,
    taps: Cell<usize>,
    downs: Cell<usize>,
}

#[derive(Clone, Copy, Debug)]
enum Child {
    Static,
    Card,
    PressListener,
    Link,
    BackRoot,
    Explicit,
    Declarative,
}

/// The page of `child`, filling the pager.
fn child_page(child: Child, route: &Route, out: &Rc<Observations>) -> AnyView {
    let full = || TypedStyle::new().width_pct(100.).height_pct(100.);
    let (cap, taps) = (out.clone(), out.clone());
    let card = Node::new()
        .style(full())
        .on_pointer(GotPointerCapture, move |cx| {
            cap.child_capture.set(cx.current_target() == cx.target());
        })
        .on_press(move |_| taps.taps.set(taps.taps.get() + 1))
        .child(Text(route.to_path()));
    let (moves, downs) = (out.clone(), out.clone());
    AnyView::new(match child {
        Child::Link => {
            return AnyView::new(
                Link::new(Route::Notes, Text("Read notes"))
                    .prefetch_strategy(PrefetchStrategy::PointerDown)
                    .style(full()),
            );
        }
        Child::PressListener => {
            card.on_pointer(PointerDown, move |_| downs.downs.set(downs.downs.get() + 1))
        }
        Child::Static | Child::BackRoot => {
            Node::new().style(full()).child(Text("Plain content"))
        }
        Child::Card => card,
        Child::Explicit | Child::Declarative => {
            let control = if matches!(child, Child::Explicit) {
                card.on_pointer(PointerDown, |cx| {
                    cx.set_pointer_capture(cx.current_target());
                })
            } else {
                card.with(table_fn(|tx, id| {
                    tx.edit::<Interaction>(id)
                        .capture_mode(PointerCaptureMode::OnPrimaryDown);
                }))
            };
            control.on_pointer(PointerMove, move |cx| {
                if cx.has_pointer_capture(cx.current_target()) {
                    moves.moves.set(moves.moves.get() + 1);
                }
            })
        }
    })
}

fn setup(child: Child) -> (SurfaceRuntime, Rc<Observations>) {
    let back = matches!(child, Child::BackRoot);
    mount(back, true, move |route, out| child_page(child, route, out))
}

/// A drawer around two tabs whose pages `page` builds.
fn mount(
    back: bool,
    reduced: bool,
    page: impl Fn(&Route, &Rc<Observations>) -> AnyView + 'static,
) -> (SurfaceRuntime, Rc<Observations>) {
    let log = Rc::new(Observations::default());
    let out = log.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let tabs = Tabs::new(
            vec![
                TabSpec::new(0, "books", Route::Books),
                TabSpec::new(1, "notes", Route::Notes),
            ],
            0,
            move |route| {
                let drawer = try_use_drawer().expect("drawer");
                let pager = try_use_tab_bar().expect("pager");
                let selection = use_tab_navigator::<i32, Route>().active_tab_index_signal();
                let state = out.clone();
                create_effect(move || {
                    state.reveal.set(drawer.progress());
                    state.open.set(drawer.is_open());
                    state.page.set(pager.progress());
                    state.selection.set(selection.get());
                });
                page(route, &out)
            },
        );
        let tabs = if back {
            tabs.with_edge_swipe_back(EdgeSwipeConfig::default())
        } else {
            tabs
        };
        DrawerNavigator::new(
            Text("Library"),
            tabs.child(
                TopTabNavigator::<i32, Route>::new()
                    .swipe(EdgeSwipeConfig::new().reduced_motion(reduced)),
            ),
        )
        .drawer_width_px(250.)
        .reduced_motion(reduced)
    });
    (runtime(surface), log)
}

fn runtime(surface: ReactiveSurface) -> SurfaceRuntime {
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.,
            height: 640.,
            scale_factor: 1.,
        })
        .app(Box::new(ReactiveRuntimeApp::new(surface)))
        .build();
    rt.tick(0.).expect("initial layout");
    rt
}

fn send(rt: &mut SurfaceRuntime, device: u8, kind: InteractionEvent, x: f32, time: u64) {
    deliver(rt, (device, 3), 0, kind, (x, 200.), time);
    rt.tick(0.).expect("render result");
}

/// One raw sample of the pointer `(device, id)` and its W3C `button`, as hosts report it.
fn deliver(
    rt: &mut SurfaceRuntime,
    (pointer_type, pointer_id): (u8, u32),
    button: u8,
    event: InteractionEvent,
    (x, y): (f32, f32),
    us: u64,
) {
    let mut batch = EventBatchBuf::new();
    batch.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(us),
        event,
        x,
        y,
        pointer_id,
        buttons: if event == PointerUp { 0 } else { 1 << button },
        pointer_type,
        flags: EventFlags::EMPTY.with_pointer_button(button),
    });
    rt.dispatch_events(batch.as_validated())
        .expect("resolve and deliver raw pointer");
}

/// A hand on one surface. Every contact of a finger or pen gets a new id, like on a phone or
/// tablet, so an end the app missed is never repaired by the next press reusing the id.
struct Hand {
    rt: SurfaceRuntime,
    device: u8,
    id: u32,
    ms: u64,
}

impl Hand {
    fn new(rt: SurfaceRuntime, device: u8) -> Self {
        let id = if device == NV_POINTER_TYPE_MOUSE { 1 } else { 9 };
        Self { rt, device, id, ms: 100 }
    }

    fn send(&mut self, id: u32, event: InteractionEvent, at: (f32, f32)) {
        self.press(id, 0, event, at);
    }

    /// A press or release of the right mouse button.
    fn secondary(&mut self, event: InteractionEvent, at: (f32, f32)) {
        self.press(self.id, 2, event, at);
    }

    fn press(&mut self, id: u32, button: u8, event: InteractionEvent, at: (f32, f32)) {
        self.ms += 16;
        let us = self.ms * 1000;
        deliver(&mut self.rt, (self.device, id), button, event, at, us);
        self.rt.tick_ex(0., self.ms).expect("render result");
    }

    fn down(&mut self, at: (f32, f32)) {
        self.id += u32::from(self.device != NV_POINTER_TYPE_MOUSE);
        self.send(self.id, PointerDown, at);
    }

    fn drag(&mut self, at: (f32, f32)) {
        self.send(self.id, PointerMove, at);
    }

    fn up(&mut self, at: (f32, f32)) {
        self.send(self.id, PointerUp, at);
    }

    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.ms += 16;
            self.rt.tick_ex(0.016, self.ms).expect("frame");
        }
    }

    /// A whole horizontal swipe through `xs` at height `y`, then rest.
    fn swipe(&mut self, xs: [f32; 3], y: f32) {
        self.down((xs[0], y));
        self.drag((xs[1], y));
        self.drag((xs[2], y));
        self.up((xs[2], y));
        self.frames(60);
    }
}

#[test]
fn raw_touch_and_pen_over_a_card_drag_and_commit_the_pager() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        let (mut rt, log) = setup(Child::Card);
        send(&mut rt, device, PointerDown, 300., 100);
        assert!(
            log.child_capture.get(),
            "the card received implicit capture"
        );
        send(&mut rt, device, PointerMove, 100., 300_100);
        assert_eq!(log.page.get(), 0.5, "device {device}");
        assert_eq!(log.selection.get(), 0);
        send(&mut rt, device, PointerUp, 100., 310_100);
        assert_eq!(log.selection.get(), 1);
        assert_eq!(log.page.get(), 1.);
        assert!(!log.open.get());
        assert_eq!(log.taps.get(), 0);
    }
}

#[test]
fn raw_touch_and_pen_over_a_card_open_the_enclosing_drawer() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        let (mut rt, log) = setup(Child::Card);
        send(&mut rt, device, PointerDown, 10., 100);
        assert!(log.child_capture.get());
        send(&mut rt, device, PointerMove, 135., 300_100);
        assert_eq!(log.reveal.get(), 0.5, "device {device}");
        send(&mut rt, device, PointerUp, 165., 320_100);
        assert!(log.open.get());
        assert_eq!(log.reveal.get(), 1.);
        assert_eq!(log.selection.get(), 0);
        assert_eq!(log.taps.get(), 0);
    }
}

#[test]
fn raw_touch_and_pen_leave_explicit_child_capture_alone() {
    for child in [Child::Explicit, Child::Declarative] {
        for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
            for (start, end) in [(300., 100.), (10., 160.)] {
                let (mut rt, log) = setup(child);
                send(&mut rt, device, PointerDown, start, 100);
                send(&mut rt, device, PointerMove, end, 300_100);
                assert!(log.child_capture.get());
                assert_eq!(log.moves.get(), 1, "{child:?}, device {device}");
                assert_eq!((log.page.get(), log.reveal.get()), (0., 0.));
                send(&mut rt, device, PointerUp, end, 315_100);
                assert!(!log.open.get());
                assert_eq!(log.selection.get(), 0);
            }
        }
    }
}

#[test]
fn raw_taps_still_reach_the_card() {
    for x in [9., 240.] {
        let (mut rt, log) = setup(Child::Card);
        send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerDown, x, 100);
        send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerUp, x, 25_100);
        assert_eq!(log.taps.get(), 1);
        assert!(!log.open.get());
        assert_eq!(log.selection.get(), 0);
    }
}

#[test]
fn right_docked_controls_report_their_physical_hit_zone() {
    for (edge, rtl) in [(DrawerEdge::Trailing, false), (DrawerEdge::Leading, true)] {
        let x = Rc::new(Cell::new(None));
        let out = x.clone();
        let pressed = Rc::new(Cell::new(false));
        let hit = pressed.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let item = Node::new()
                .style(TypedStyle::new().width_pct(100.).height_pct(100.))
                .on_layout(move |cx| out.set(Some(cx.event().x())))
                .on_press(move |_| hit.set(true))
                .child(Text("Open"));
            DrawerNavigator::new(item, Text("Content"))
                .drawer_type(DrawerType::Permanent)
                .edge(edge)
                .rtl(rtl)
                .drawer_width_px(250.)
        });
        let mut rt = RuntimeBuilder::new()
            .viewport(Viewport {
                width: 900.,
                height: 640.,
                scale_factor: 1.,
            })
            .app(Box::new(ReactiveRuntimeApp::new(surface)))
            .build();
        rt.tick(0.).unwrap();
        assert_eq!(x.get(), Some(650.));
        send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerDown, 750., 1000);
        send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerUp, 750., 50000);
        assert!(pressed.get());
    }
}

#[test]
fn single_raw_batch_processes_capture_requests_between_samples() {
    let (mut rt, log) = setup(Child::Card);
    let mut batch = EventBatchBuf::new();
    for (event, x, us) in [
        (PointerDown, 300., 100),
        (PointerMove, 130., 250_100),
        (PointerUp, 130., 260_100),
    ] {
        batch.push_pointer_raw(RawPointerInput {
            surface: SurfaceId::ROOT,
            timestamp: TimestampUs(us),
            event,
            x,
            y: 200.,
            pointer_id: 1,
            buttons: u16::from(event != PointerUp),
            pointer_type: NV_POINTER_TYPE_TOUCH,
            flags: EventFlags::EMPTY,
        });
    }
    rt.dispatch_events(batch.as_validated()).unwrap();
    rt.tick(0.).unwrap();
    assert_eq!(log.selection.get(), 1);
    assert_eq!(log.taps.get(), 0);
}

#[test]
fn an_empty_pager_hit_yields_to_the_drawer_band() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        let (mut rt, log) = setup(Child::Static);
        send(&mut rt, device, PointerDown, 12., 100);
        send(&mut rt, device, PointerMove, 137., 300_100);
        assert_eq!(log.reveal.get(), 0.5);
        send(&mut rt, device, PointerUp, 150., 310_100);
        assert!(log.open.get());
        assert_eq!(log.selection.get(), 0);
    }
}

fn swipe_over(child: Child) {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        for (start, end, drawer) in [(300., 100., false), (10., 135., true)] {
            let (mut rt, log) = setup(child);
            send(&mut rt, device, PointerDown, start, 100);
            if matches!(child, Child::PressListener) {
                assert_eq!(log.downs.get(), 1, "the child must see the actual down");
                assert!(log.child_capture.get());
            }
            send(&mut rt, device, PointerMove, end, 300_100);
            let progress = if drawer {
                log.reveal.get()
            } else {
                log.page.get()
            };
            assert_eq!(progress, 0.5, "{child:?}, device {device}, drawer={drawer}");
            send(&mut rt, device, PointerUp, end, 315_100);
            assert_eq!(log.selection.get(), u32::from(!drawer));
            assert_eq!(log.open.get(), drawer);
            assert_eq!(log.taps.get(), 0);
        }
    }
}

#[test]
fn raw_touch_and_pen_over_links_reach_pager_and_drawer() {
    swipe_over(Child::Link);
}

#[test]
fn raw_touch_and_pen_over_passive_down_listeners_reach_pager_and_drawer() {
    swipe_over(Child::PressListener);
}

#[test]
fn raw_touch_and_pen_at_stack_root_yield_to_pager_and_drawer() {
    swipe_over(Child::BackRoot);
}

#[test]
fn nested_drawers_yield_implicit_capture_to_the_correct_edge() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
        for (start, end, leading) in [(10., 135., true), (390., 265., false)] {
            let seen = Rc::new(Cell::new((0., 0.)));
            let state = seen.clone();
            let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                DrawerNavigator::new(
                    Text("Left"),
                    LazyChildren::new(move || {
                        let outer = try_use_drawer().expect("leading drawer");
                        let state = state.clone();
                        DrawerNavigator::new(
                            Text("Right"),
                            LazyChildren::new(move || {
                                let inner = try_use_drawer().expect("trailing drawer");
                                let state = state.clone();
                                create_effect(move || {
                                    state.set((outer.progress(), inner.progress()))
                                });
                                Text("Plain content")
                            }),
                        )
                        .drawer_width_px(250.)
                        .edge(DrawerEdge::Trailing)
                        .reduced_motion(true)
                    }),
                )
                .drawer_width_px(250.)
                .reduced_motion(true)
            });
            let mut rt = runtime(surface);
            send(&mut rt, device, PointerDown, start, 100);
            send(&mut rt, device, PointerMove, end, 300_100);
            assert_eq!(seen.get(), if leading { (0.5, 0.) } else { (0., 0.5) });
            send(&mut rt, device, PointerUp, end, 315_100);
            assert_eq!(seen.get(), if leading { (1., 0.) } else { (0., 1.) });
        }
    }
}
