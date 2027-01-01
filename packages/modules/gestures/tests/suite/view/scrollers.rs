//! A scroller follows the finger that may scroll it. A swipe or a hold on one of its rows takes that finger, and the
//! scroller then hears nothing more of it: it has to let go by itself, or it would never follow its end again.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, ScrollEventInput, TimestampUs};
use nativeview_gestures::view::{Gesture, NodeGestureExt};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, IntoAnyView, Node};
use nativeview_virtual_list::{
    AnchorConfig, CellCoord, CellPin, Grid2DControllerConfig, ItemKey, RowContent, Sliver, SliverController,
    SliverControllerConfig, SliverScrollView, StickToEndConfig, UserScrollState, VirtualGrid2D, VirtualGrid2DController,
    VirtualList, VirtualListController, VirtualListControllerConfig,
};

use super::fixture::{BOTH, Cancel, Down, Move, S, Stage, Up, ViewFx};

const SIZE: f32 = 400.0;
const ROW: f32 = 40.0;
const COUNT: usize = 100;

#[derive(Clone, Copy, Debug)]
enum Kind {
    List,
    Grid,
    Sliver,
}

const KINDS: [Kind; 3] = [Kind::List, Kind::Grid, Kind::Sliver];

#[derive(Clone, Copy)]
enum Ctrl {
    List(VirtualListController),
    Grid(VirtualGrid2DController),
    Sliver(SliverController),
}

/// A row that people swipe aside or hold.
fn row() -> AnyView {
    Node::new()
        .style(|| TypedStyle::new().width_px(SIZE).height_px(ROW))
        .gesture(Gesture::pan_horizontal().on_start(|_| ()))
        .on_long_press(|_| ())
        .into_any_view()
}

thread_local! {
    /// How many older messages came after the list was made.
    static OLDER: Cell<usize> = const { Cell::new(0) };
}

fn list(stick_to_end: bool) -> (Ctrl, AnyView) {
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: COUNT,
        fixed_item_size: Some(ROW),
        row_content: RowContent::Exact,
        anchor: AnchorConfig {
            stick_to_end: StickToEndConfig { enabled: stick_to_end, ..Default::default() },
            ..Default::default()
        },
        ..Default::default()
    });
    let view = VirtualList::builder()
        .controller(ctrl)
        .viewport_override(SIZE)
        .test_id("scroller")
        .get_key(|index: usize| ItemKey::from_u64((1_000 + index - OLDER.get()) as u64))
        .render_item(|_: usize| row())
        .build()
        .into_any_view();
    (Ctrl::List(ctrl), view)
}

fn grid() -> (Ctrl, AnyView) {
    let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
        row_count: COUNT,
        col_count: 3,
        default_row_height: ROW,
        default_col_width: SIZE,
        row_content: RowContent::Exact,
        ..Default::default()
    });
    let view = VirtualGrid2D::builder()
        .controller(ctrl)
        .viewport_width_override(SIZE)
        .viewport_height_override(SIZE)
        .test_id("scroller")
        .render_cell(|_: (CellCoord, CellPin)| row())
        .build()
        .into_any_view();
    (Ctrl::Grid(ctrl), view)
}

fn sliver() -> (Ctrl, AnyView) {
    let ctrl = SliverController::new(SliverControllerConfig::default());
    let view = SliverScrollView::builder()
        .controller(ctrl)
        .viewport_override(SIZE)
        .test_id("scroller")
        .slivers(vec![Sliver::list("rows", COUNT).fixed_item_size(ROW).render_item(|_| row())])
        .build()
        .into_any_view();
    (Ctrl::Sliver(ctrl), view)
}

struct Fx {
    host: ViewFx,
    ctrl: Ctrl,
}

impl Fx {
    fn new(stage: Stage, made: impl FnOnce() -> (Ctrl, AnyView) + 'static) -> Self {
        let slot = Rc::new(Cell::new(None));
        let out = Rc::clone(&slot);
        let mut host = ViewFx::new(stage, move || {
            let (ctrl, view) = made();
            out.set(Some(ctrl));
            Node::new().style(|| TypedStyle::new().width_px(SIZE).height_px(SIZE)).child(view)
        });
        host.reconcile();
        Self { host, ctrl: slot.get().expect("a controller") }
    }

    fn of(kind: Kind, stage: Stage) -> Self {
        Self::new(stage, move || match kind {
            Kind::List => list(false),
            Kind::Grid => grid(),
            Kind::Sliver => sliver(),
        })
    }

    fn state(&self) -> UserScrollState {
        let ctrl = self.ctrl;
        self.host.surface.in_root_scope(|| match ctrl {
            Ctrl::List(ctrl) => ctrl.user_scroll_state(),
            Ctrl::Grid(ctrl) => ctrl.user_scroll_state(),
            Ctrl::Sliver(ctrl) => ctrl.user_scroll_state(),
        })
    }

    /// Swipes the row at `y` aside, with the finger still down. Returns when.
    fn swipe(&mut self, id: u32, ms: u64, y: f32) -> u64 {
        self.host.touch(Down, id, ms, 300.0, y);
        self.host.drag(id, ms, [300.0, y], [100.0, y], 5)
    }

    fn rest(&mut self, from: u64) {
        for frame in 1..60 {
            self.host.tick(from + frame * 16);
        }
    }
}

fn everywhere(test: impl Fn(&mut Fx, &str)) {
    for stage in BOTH {
        for kind in KINDS {
            test(&mut Fx::of(kind, stage), &format!("{kind:?} {stage:?}"));
        }
    }
}

use UserScrollState::{Dragging, Idle};

#[test]
fn a_finger_holds_the_scroller_until_it_lifts() {
    everywhere(|f, at| {
        assert_eq!(f.state(), Idle, "{at}");
        f.host.touch(Down, 1, 0, 300.0, 60.0);
        assert_eq!(f.state(), Dragging, "{at}");
        f.host.touch(Up, 1, 16, 300.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}");
    });
}

#[test]
fn a_swipe_on_a_row_ends_the_touch_of_the_scroller() {
    everywhere(|f, at| {
        let end = f.swipe(1, 0, 60.0);
        assert_eq!(f.state(), Idle, "{at}: the row has the finger");
        f.host.touch(Up, 1, end + 16, 100.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}");
        // The next finger is its own again.
        f.host.touch(Down, 2, end + 1_000, 300.0, 60.0);
        assert_eq!(f.state(), Dragging, "{at}");
        f.host.touch(Up, 2, end + 1_016, 300.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}");
    });
}

#[test]
fn a_hold_on_a_row_ends_the_touch_of_the_scroller() {
    everywhere(|f, at| {
        f.host.touch(Down, 1, 0, 300.0, 60.0);
        for ms in [16, 200, 400, 600, 800] {
            f.host.tick(ms);
        }
        f.host.touch(Move, 1, 816, 301.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}: the row has the finger");
        f.host.touch(Up, 1, 832, 301.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}");
    });
}

#[test]
fn a_cancelled_touch_ends_before_and_after_a_swipe() {
    everywhere(|f, at| {
        f.host.touch(Down, 1, 0, 300.0, 60.0);
        f.host.touch(Cancel, 1, 16, 300.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}: before");
        let end = f.swipe(2, 1_000, 60.0);
        f.host.touch(Cancel, 2, end + 16, 100.0, 60.0);
        assert_eq!(f.state(), Idle, "{at}: after");
    });
}

#[test]
fn another_finger_that_swipes_leaves_the_first_one_alone() {
    everywhere(|f, at| {
        f.host.touch(Down, 1, 0, 300.0, 20.0);
        let end = f.swipe(2, 16, 140.0);
        assert_eq!(f.state(), Dragging, "{at}: the first finger is still on the scroller");
        f.host.touch(Up, 2, end + 16, 100.0, 140.0);
        assert_eq!(f.state(), Dragging, "{at}: the first finger is still on the scroller");
        f.host.touch(Up, 1, end + 32, 300.0, 20.0);
        assert_eq!(f.state(), Idle, "{at}");
    });
}

#[test]
fn a_finger_that_comes_during_a_swipe_holds_the_scroller_by_itself() {
    everywhere(|f, at| {
        let end = f.swipe(1, 0, 60.0);
        f.host.touch(Down, 2, end + 16, 300.0, 140.0);
        f.host.touch(Up, 1, end + 32, 100.0, 60.0);
        f.host.touch(Up, 2, end + 48, 300.0, 140.0);
        assert_eq!(f.state(), Idle, "{at}");
    });
}

/// How far a chat that stays at its end, or at the message people read, moves when messages come after a swipe.
fn chat_moves(stage: Stage, at_end: bool, swipes: bool) -> f64 {
    OLDER.set(0);
    let mut f = Fx::new(stage, || list(true));
    let Ctrl::List(ctrl) = f.ctrl else { unreachable!("a list") };
    f.host.surface.in_root_scope(|| if at_end { ctrl.scroll_to_end() } else { ctrl.scroll_to_offset(2_000.0) });
    f.host.reconcile();
    let offset = |f: &Fx| f.host.surface.in_root_scope(|| ctrl.scroll_offset().get());
    let scroller = f.host.surface.store().find_by_test_id("scroller").expect("a scroller");
    let y = offset(&f) as f32;
    f.host.scene.set_scroll_offset_clamped(f.host.surface.store(), scroller, 0.0, y);
    let mut scrolled = EventBatchBuf::new();
    scrolled.push_scroll(ScrollEventInput {
        surface: S,
        node: scroller,
        timestamp: TimestampUs(16_000),
        x: 0.0,
        y,
        content_width: SIZE,
        content_height: ROW * COUNT as f32,
    });
    let _ = f.host.surface.dispatch_events(scrolled.as_validated());
    f.rest(16);
    let mut end = 2_000;
    if swipes {
        end = f.swipe(1, end, 60.0);
        f.host.touch(Up, 1, end + 16, 100.0, 60.0);
        f.rest(end + 16);
    }
    let before = offset(&f);
    f.host.surface.in_root_scope(|| if at_end {
        ctrl.append(1);
    } else {
        OLDER.set(10);
        ctrl.prepend(10);
    });
    f.host.reconcile();
    f.rest(end + 1_000);
    offset(&f) - before
}

#[test]
fn a_chat_follows_its_messages_after_a_swipe() {
    for stage in BOTH {
        for swipes in [false, true] {
            let at = format!("{stage:?}, swipes {swipes}");
            assert_eq!(chat_moves(stage, true, swipes), f64::from(ROW), "{at}: one more message at the end");
            assert_eq!(chat_moves(stage, false, swipes), f64::from(ROW) * 10.0, "{at}: ten older ones above");
        }
    }
}
