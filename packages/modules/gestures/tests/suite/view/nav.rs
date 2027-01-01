//! A swipe from the edge belongs to the navigator that watches it, also when the finger goes down on a row that people can
//! swipe. Everywhere else, and where the navigator has nothing to do, it belongs to the row.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, LayoutEventInput, NodeId, TimestampUs};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_router::{
    DrawerController, DrawerNavigator, EdgeSwipeConfig, Navigator, Outlet, RouterProvider, define_routes, try_use_drawer,
    use_router,
};
use nativeview_style::TypedStyle;
use nativeview_view::{LazyChildren, Node};

use super::fixture::{BOTH, Cancel, Down, Move, S, Stage, Up, ViewFx};

define_routes! {
    enum Page {
        #[route("/")]
        Home,
        #[route("/detail")]
        Detail,
    }
}

const WIDTH: f32 = 800.0;
/// One sample per pixel, usual ones, and a flick of three samples.
const STEPS: [f32; 4] = [1.0, 5.0, 20.0, 290.0];

/// What a row heard.
#[derive(Clone, Default)]
struct Heard {
    swipes: Rc<Cell<u32>>,
    taps: Rc<Cell<u32>>,
    holds: Rc<Cell<u32>>,
}

impl Heard {
    fn row(&self) -> Node {
        let count = |cell: &Rc<Cell<u32>>| {
            let cell = Rc::clone(cell);
            move || cell.set(cell.get() + 1)
        };
        let (swipe, tap, hold) = (count(&self.swipes), count(&self.taps), count(&self.holds));
        Node::new()
            .style(TypedStyle::new().width_pct(100.0).height_px(300.0))
            .gesture(Gesture::pan_horizontal().on_start(move |_| swipe()))
            .gesture(Gesture::tap().on_end(move |_| tap()))
            .on_long_press(move |_| hold())
    }
}

fn full() -> TypedStyle {
    TypedStyle::new().width_pct(100.0).height_pct(100.0)
}

/// Tells the surface where its nodes are, as hosts do. What that changes is laid out again.
fn lay_out(host: &mut ViewFx) {
    for _ in 0..3 {
        let mut batch = EventBatchBuf::new();
        for (index, row) in host.surface.store().node_rows().iter().enumerate().skip(1).filter(|(_, row)| row.is_live()) {
            let node = NodeId::new(index as u32, row.generation);
            if let Some(at) = host.scene.layout_of(node) {
                let (timestamp, width, height) = (TimestampUs(1), at.width, at.height);
                batch.push_layout(LayoutEventInput { surface: S, node, timestamp, x: at.x, y: at.y, width, height });
                batch.push_resize(S, node, timestamp, width, height);
            }
        }
        let _ = host.surface.dispatch_events(batch.as_validated());
        host.reconcile();
    }
}

struct Fx {
    host: ViewFx,
    heard: Heard,
    rtl: bool,
    ms: u64,
}

impl Fx {
    fn new(stage: Stage, rtl: bool, app: impl FnOnce(Heard) -> Node + 'static) -> Self {
        let heard = Heard::default();
        let row = heard.clone();
        let mut host = ViewFx::new(stage, move || app(row));
        lay_out(&mut host);
        Self { host, heard, rtl, ms: 1_000 }
    }

    /// `x` from the side where things begin.
    fn touch(&mut self, kind: nativeview_abi::InteractionEvent, x: f32, y: f32) {
        self.ms += 8;
        let x = if self.rtl { WIDTH - x } else { x };
        self.host.touch(kind, 1, self.ms, x, y);
    }

    fn drag(&mut self, from: f32, to: f32, step: f32) {
        self.touch(Down, from, 100.0);
        let steps = ((to - from).abs() / step).ceil() as u32;
        for i in 1..=steps {
            self.touch(Move, from + (to - from) * i as f32 / steps as f32, 100.0);
        }
    }

    fn swipe(&mut self, from: f32, to: f32, step: f32) {
        self.drag(from, to, step);
        self.touch(Up, to, 100.0);
        self.settle();
    }

    fn settle(&mut self) {
        for _ in 0..80 {
            self.ms += 16;
            self.host.tick(self.ms);
        }
    }

    /// Since the last call.
    fn swipes(&self) -> u32 {
        self.heard.swipes.take()
    }
}

/// An app with pages. `is_pushed` shows the second one. Both have the row.
struct Pages {
    fx: Fx,
    router: Navigator<Page>,
}

impl Pages {
    fn new(stage: Stage, rtl: bool, is_pushed: bool) -> Self {
        let found = Rc::new(Cell::new(None));
        let slot = Rc::clone(&found);
        let mut fx = Fx::new(stage, rtl, move |heard| {
            let pages = RouterProvider::new(Page::Home, move |_| {
                slot.set(Some(use_router::<Page>()));
                Node::new().style(full()).child(heard.row())
            });
            Node::new().style(full()).child(
                pages
                    .with_edge_swipe_back(EdgeSwipeConfig::default().rtl(rtl))
                    .child(LazyChildren::new(|| Node::new().style(full()).child(Outlet::new()))),
            )
        });
        let router = found.get().expect("the page is mounted");
        if is_pushed {
            fx.host.surface.run_in_runtime(|| router.push(Page::Detail)).expect("a page");
            fx.host.reconcile();
            fx.settle();
            lay_out(&mut fx.host);
        }
        Self { fx, router }
    }

    fn is_back(&self) -> bool {
        self.fx.host.surface.run_in_runtime(|| !self.router.can_go_back())
    }
}

fn everywhere(mut check: impl FnMut(Stage, bool)) {
    for stage in BOTH {
        for rtl in [false, true] {
            check(stage, rtl);
        }
    }
}

#[test]
fn a_swipe_from_the_edge_goes_back_over_a_row_that_swipes() {
    everywhere(|stage, rtl| {
        for step in STEPS {
            let mut pages = Pages::new(stage, rtl, true);
            pages.fx.swipe(5.0, 600.0, step);
            assert_eq!((pages.fx.swipes(), pages.is_back()), (0, true), "{stage:?} rtl {rtl} step {step}");
        }
    });
}

#[test]
fn a_page_that_cannot_go_back_leaves_its_edge_to_the_row() {
    everywhere(|stage, rtl| {
        for step in STEPS {
            let mut pages = Pages::new(stage, rtl, false);
            pages.fx.swipe(5.0, 600.0, step);
            assert_eq!(pages.fx.swipes(), 1, "{stage:?} rtl {rtl} step {step}");
        }
    });
}

#[test]
fn a_swipe_that_starts_further_in_belongs_to_the_row() {
    everywhere(|stage, rtl| {
        for step in STEPS {
            let mut pages = Pages::new(stage, rtl, true);
            pages.fx.swipe(100.0, 700.0, step);
            assert_eq!((pages.fx.swipes(), pages.is_back()), (1, false), "{stage:?} rtl {rtl} step {step}");
        }
    });
}

#[test]
fn a_cancelled_swipe_from_the_edge_leaves_the_page_and_the_row_alone() {
    everywhere(|stage, rtl| {
        for to in [9.0, 300.0] {
            let mut pages = Pages::new(stage, rtl, true);
            pages.fx.drag(5.0, to, 2.0);
            pages.fx.touch(Cancel, to, 100.0);
            pages.fx.settle();
            let context = format!("{stage:?} rtl {rtl} to {to}");
            assert_eq!((pages.fx.swipes(), pages.is_back()), (0, false), "{context}");
            // The next ones are as good as the first.
            pages.fx.swipe(100.0, 400.0, 5.0);
            assert_eq!((pages.fx.swipes(), pages.is_back()), (1, false), "{context}");
            pages.fx.swipe(5.0, 600.0, 5.0);
            assert_eq!((pages.fx.swipes(), pages.is_back()), (0, true), "{context}");
        }
    });
}

#[test]
fn the_edge_takes_no_tap_and_no_hold_from_a_row() {
    for stage in BOTH {
        let mut pages = Pages::new(stage, false, true);
        pages.fx.touch(Down, 5.0, 100.0);
        pages.fx.touch(Up, 5.0, 100.0);
        pages.fx.settle();
        assert_eq!(pages.fx.heard.taps.take(), 1, "{stage:?}");
        pages.fx.touch(Down, 5.0, 100.0);
        pages.fx.settle();
        pages.fx.touch(Up, 5.0, 100.0);
        assert_eq!((pages.fx.heard.holds.take(), pages.fx.swipes(), pages.is_back()), (1, 0, false), "{stage:?}");
    }
}

/// An app with a drawer around the row, and one more in its panel.
struct Drawer {
    fx: Fx,
    panel: Heard,
    drawer: DrawerController,
}

impl Drawer {
    fn new(stage: Stage, rtl: bool) -> Self {
        let found = Rc::new(Cell::new(None));
        let slot = Rc::clone(&found);
        let panel = Heard::default();
        let in_panel = panel.clone();
        let fx = Fx::new(stage, rtl, move |heard| {
            let content = LazyChildren::new(move || {
                slot.set(try_use_drawer());
                heard.row()
            });
            let panel = LazyChildren::new(move || in_panel.row());
            Node::new().style(full()).child(
                DrawerNavigator::new(panel, content).drawer_width_px(250.0).permanent_breakpoint_px(5000.0).rtl(rtl),
            )
        });
        Self { fx, panel, drawer: found.get().expect("the page is mounted") }
    }

    fn is_open(&self) -> bool {
        self.fx.host.surface.run_in_runtime(|| self.drawer.is_open())
    }
}

#[test]
fn a_swipe_from_the_edge_opens_the_drawer_over_a_row_that_swipes() {
    everywhere(|stage, rtl| {
        for step in STEPS {
            let mut app = Drawer::new(stage, rtl);
            app.fx.swipe(5.0, 240.0, step);
            assert_eq!((app.fx.swipes(), app.is_open()), (0, true), "{stage:?} rtl {rtl} step {step}");
        }
    });
}

#[test]
fn a_closed_drawer_gives_up_what_goes_to_the_other_side() {
    everywhere(|stage, rtl| {
        let mut app = Drawer::new(stage, rtl);
        // It starts in the band of the drawer, and the row goes on with the same finger.
        app.fx.swipe(18.0, 0.0, 1.0);
        assert_eq!((app.fx.swipes(), app.is_open()), (1, false), "{stage:?} rtl {rtl}");
    });
}

#[test]
fn a_row_in_an_open_panel_swipes_and_the_panel_stays() {
    everywhere(|stage, rtl| {
        let mut app = Drawer::new(stage, rtl);
        app.fx.swipe(5.0, 240.0, 5.0);
        assert!(app.is_open(), "{stage:?} rtl {rtl}");
        lay_out(&mut app.fx.host);
        app.fx.swipe(200.0, 60.0, 5.0);
        assert_eq!((app.panel.swipes.take(), app.is_open()), (1, true), "{stage:?} rtl {rtl}");
    });
}

#[test]
fn a_finger_that_goes_down_from_the_edge_moves_neither() {
    for stage in BOTH {
        let mut pages = Pages::new(stage, false, true);
        pages.fx.touch(Down, 5.0, 100.0);
        for y in 101..250 {
            pages.fx.touch(Move, 5.0 + (y - 100) as f32 / 10.0, y as f32);
        }
        pages.fx.touch(Up, 20.0, 250.0);
        pages.fx.settle();
        assert_eq!((pages.fx.swipes(), pages.is_back()), (0, false), "{stage:?}");
    }
}
