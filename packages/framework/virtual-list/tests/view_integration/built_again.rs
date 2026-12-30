//! A router takes the page of a list away and builds it again when people come back. It remembers where the list was
//! scrolled to in a [`ScrollMemory`], and mostly also the state of the page.

use super::*;
use nativeview_view::{AnyView, KeyedRemount, ScrollMemory, ScrollPosition};
use nativeview_virtual_list::{
    CellCoord, CellPin, Sliver, SliverController, SliverControllerConfig, SliverScrollView, VirtualGrid2D,
    VirtualGrid2DController,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Down,
    Across,
    RightToLeft,
    Grid,
    Slivers,
}

const KINDS: [Kind; 5] = [Kind::Down, Kind::Across, Kind::RightToLeft, Kind::Grid, Kind::Slivers];

/// How long an item is.
const ITEM: f32 = 40.0;
const VIEWPORT: (f32, f32) = (400.0, 300.0);

/// What a page shows.
#[derive(Clone, Copy)]
struct Content {
    count: usize,
    /// So many items are new above those that were there before.
    above: usize,
    starts: InitialAnchor,
}

impl From<usize> for Content {
    fn from(count: usize) -> Self {
        Self { count, above: 0, starts: InitialAnchor::Start }
    }
}

type Place = Rc<dyn Fn() -> (f64, f64)>;

fn list(kind: Kind, content: Content, count: LocalSignal<usize>, place: &RefCell<Option<Place>>) -> AnyView {
    let (axis, direction) = match kind {
        Kind::Down | Kind::Grid | Kind::Slivers => (Axis::Vertical, InlineDirection::Ltr),
        Kind::Across => (Axis::Horizontal, InlineDirection::Ltr),
        Kind::RightToLeft => (Axis::Horizontal, InlineDirection::Rtl),
    };
    let text = |at: usize| Text(at.to_string()).into_any_view();
    match kind {
        Kind::Grid => {
            let control = VirtualGrid2DController::with_counts(content.count, 50);
            place.replace(Some(Rc::new(move || (control.scroll_x().peek(), control.scroll_y().peek()))));
            VirtualGrid2D::builder()
                .controller(control)
                .row_count(move || Some(count.get()))
                .test_id("list")
                .render_cell(|(cell, _): (CellCoord, CellPin)| Text(format!("{cell:?}")).into_any_view())
                .build()
                .into_any_view()
        }
        Kind::Slivers => {
            let control = SliverController::new(SliverControllerConfig { axis, direction, ..SliverControllerConfig::default() });
            place.replace(Some(Rc::new(move || (0.0, control.scroll_offset().peek()))));
            let sliver = Sliver::list(ItemKey(1), content.count).fixed_item_size(ITEM).render_item(text);
            SliverScrollView::builder().controller(control).test_id("list").slivers(vec![sliver]).build().into_any_view()
        }
        _ => {
            let control = VirtualListController::new(VirtualListControllerConfig {
                item_count: content.count,
                axis,
                direction,
                anchor: AnchorConfig { initial_anchor: content.starts, ..AnchorConfig::default() },
                ..VirtualListControllerConfig::default()
            });
            place.replace(Some(Rc::new(move || {
                let offset = control.scroll_offset().peek();
                if axis == Axis::Vertical { (0.0, offset) } else { (offset, 0.0) }
            })));
            let above = content.above as u64;
            VirtualList::builder()
                .controller(control)
                .item_count(move || Some(count.get()))
                .get_key(move |at: usize| ItemKey((1_000 + at as u64) - above))
                .fixed_item_size(ITEM)
                .test_id("list")
                .render_item(text)
                .build()
                .into_any_view()
        }
    }
}

/// People on a page with a list.
struct Visit {
    h: Harness,
    kind: Kind,
    memory: ScrollMemory,
    count: LocalSignal<usize>,
    /// Another number, another list at the same place of the page.
    version: LocalSignal<u32>,
    place: Rc<RefCell<Option<Place>>>,
}

/// What a router keeps of a page.
struct Left {
    positions: Vec<ScrollPosition>,
    state: Vec<u8>,
}

impl Visit {
    /// Builds the page as it is before anything has a size.
    fn begin(kind: Kind, content: Content, left: Option<&Left>, has_state: bool) -> Self {
        let memory = ScrollMemory::new();
        if let Some(left) = left {
            memory.restore(&left.positions);
        }
        let (context, made, place) = (memory.clone(), Rc::new(Cell::new(None)), Rc::default());
        let (out, here) = (Rc::clone(&made), Rc::clone(&place));
        let page = move || {
            nativeview_reactive::provide_context(context);
            let (count, version) = (LocalSignal::new(content.count), LocalSignal::new(0));
            out.set(Some((count, version)));
            let list = KeyedRemount::new(move || version.get(), move |_: &u32| list(kind, content, count, &here));
            let style = TypedStyle::new().width_px(VIEWPORT.0).height_px(VIEWPORT.1);
            Node::new().style(style).child(list)
        };
        let surface = match left.filter(|_| has_state) {
            Some(left) => ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, &left.state, page).expect("the state"),
            None => ReactiveSurface::new(SurfaceId::ROOT, page),
        };
        let h = Harness::of(VIEWPORT.0, VIEWPORT.1, surface);
        let (count, version) = made.take().expect("a page");
        Self { h, kind, memory, count, version, place }
    }

    fn new(kind: Kind, content: Content, left: Option<&Left>, has_state: bool) -> Self {
        let mut visit = Self::begin(kind, content, left, has_state);
        visit.h.pump_layout(4);
        visit.wait(20);
        visit
    }

    /// Lets some frames pass.
    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.h.ts_us += 16_000;
            self.h.surface.tick(self.h.ts_us / 1_000);
            self.h.render();
            self.h.pump_layout(4);
        }
    }

    /// Scrolls so far from the start.
    fn scroll(&mut self, by: f32) {
        let node = self.h.find("list");
        let (x, y) = match self.kind {
            Kind::Down | Kind::Slivers => (0.0, by),
            Kind::Across => (by, 0.0),
            Kind::RightToLeft => (-by, 0.0),
            Kind::Grid => (by / 2.0, by),
        };
        let (store, scene) = (self.h.surface.store(), self.h.backend.scene_mut());
        let (x, y, _) = scene.set_scroll_offset_clamped(store, node, x, y);
        self.h.dispatch_scroll(node, x, y, 16);
        self.wait(20);
    }

    fn add(&mut self, count: usize) {
        let signal = self.count;
        self.h.surface.in_root_scope(|| signal.set(count));
        self.wait(20);
    }

    /// Replaces the list by another one.
    fn build_again(&mut self) {
        let version = self.version;
        self.h.surface.in_root_scope(|| version.set(version.peek() + 1));
    }

    /// Where the list thinks it is. What people see has to be the same.
    fn at(&self) -> (f64, f64) {
        let at = self.h.surface.in_root_scope(|| self.place.borrow().as_ref().expect("a list")());
        let list = self.h.find("list");
        let (x, y) = self.h.backend.scene().scroll_offset(list);
        let sign = if self.kind == Kind::RightToLeft { -1.0 } else { 1.0 };
        assert_eq!((f64::from(x) * sign, f64::from(y)), at, "{:?}", self.kind);
        at
    }

    fn leave(self) -> Left {
        let state = self.h.surface.in_root_scope(|| self.h.surface.runtime().dump_all_state());
        Left { positions: self.memory.capture(), state }
    }
}

#[test]
fn a_list_is_where_people_left_it() {
    for kind in KINDS {
        for has_state in [false, true] {
            let mut first = Visit::new(kind, 500.into(), None, false);
            first.scroll(2_010.0);
            let place = first.at();
            assert!(place.0.max(place.1) == 2_010.0, "{kind:?} {place:?}");
            let left = first.leave();
            // As often as they like.
            let second = Visit::new(kind, 500.into(), Some(&left), has_state);
            assert_eq!(second.at(), place, "{kind:?} {has_state}");
            let left = second.leave();
            let mut third = Visit::new(kind, 500.into(), Some(&left), has_state);
            assert_eq!(third.at(), place, "{kind:?} {has_state}");
            // And they go on from there.
            third.scroll(2_400.0);
            assert_ne!(third.at(), place, "{kind:?} {has_state}");
        }
    }
}

#[test]
fn a_list_at_its_start_stays_there() {
    for kind in KINDS {
        let left = Visit::new(kind, 500.into(), None, false).leave();
        for has_state in [false, true] {
            assert_eq!(Visit::new(kind, 500.into(), Some(&left), has_state).at(), (0.0, 0.0), "{kind:?}");
        }
    }
}

/// People go on before the page has a size, or before anything is in the list.
#[test]
fn a_place_is_not_lost_on_the_way() {
    for kind in KINDS {
        let mut first = Visit::new(kind, 500.into(), None, false);
        first.scroll(2_010.0);
        let left = first.leave();
        for has_state in [false, true] {
            let positions = Visit::begin(kind, 500.into(), Some(&left), has_state).leave().positions;
            assert_eq!(positions, left.positions, "{kind:?} without a size");
            if kind != Kind::Slivers {
                let positions = Visit::new(kind, 0.into(), Some(&left), has_state).leave().positions;
                assert_eq!(positions, left.positions, "{kind:?} without an item");
            }
        }
    }
}

#[test]
fn a_list_waits_for_items_that_load_later() {
    for kind in KINDS.into_iter().filter(|kind| *kind != Kind::Slivers) {
        let mut first = Visit::new(kind, 500.into(), None, false);
        first.scroll(2_010.0);
        let (place, left) = (first.at(), first.leave());
        for has_state in [false, true] {
            let mut second = Visit::new(kind, 0.into(), Some(&left), has_state);
            second.wait(60);
            second.add(500);
            assert_eq!(second.at(), place, "{kind:?} {has_state}");
        }
    }
}

#[test]
fn a_list_that_got_shorter_goes_to_its_end() {
    let mut first = Visit::new(Kind::Down, 500.into(), None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    for has_state in [false, true] {
        let second = Visit::new(Kind::Down, 30.into(), Some(&left), has_state);
        assert_eq!(second.at(), (0.0, f64::from(30.0 * ITEM - VIEWPORT.1)), "{has_state}");
    }
}

/// With the state of the page, the list knows which items people saw.
#[test]
fn people_see_the_same_items_when_others_came_above() {
    let mut first = Visit::new(Kind::Down, 500.into(), None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    let content = Content { above: 10, ..510.into() };
    let second = Visit::new(Kind::Down, content, Some(&left), true);
    assert_eq!(second.at(), (0.0, 2_010.0 + f64::from(10.0 * ITEM)));
}

/// A list that starts somewhere else, such as a chat, starts there only the first time.
#[test]
fn where_people_were_comes_before_where_a_list_starts() {
    let content = Content { starts: InitialAnchor::End, ..500.into() };
    let mut first = Visit::new(Kind::Down, content, None, false);
    let end = f64::from(500.0 * ITEM - VIEWPORT.1);
    assert_eq!(first.at(), (0.0, end));
    first.scroll(2_010.0);
    let left = first.leave();
    for has_state in [false, true] {
        assert_eq!(Visit::new(Kind::Down, content, Some(&left), has_state).at(), (0.0, 2_010.0), "{has_state}");
    }
}

#[test]
fn nothing_moves_a_list_that_people_scroll_already() {
    let mut first = Visit::new(Kind::Down, 500.into(), None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    for has_state in [false, true] {
        // A page of the items came, and people look at those.
        let mut second = Visit::begin(Kind::Down, 20.into(), Some(&left), has_state);
        second.h.pump_layout(4);
        second.scroll(120.0);
        second.add(500);
        assert_eq!(second.at(), (0.0, 120.0), "{has_state}");
    }
}

/// A page that has another list for another width knows only later which one it is. The first one takes nothing away.
#[test]
fn a_list_that_is_replaced_on_the_way_leaves_its_place_to_the_next() {
    for kind in KINDS {
        let mut first = Visit::new(kind, 500.into(), None, false);
        first.scroll(2_010.0);
        let (place, left) = (first.at(), first.leave());
        for has_state in [false, true] {
            let mut second = Visit::begin(kind, 500.into(), Some(&left), has_state);
            for _ in 0..2 {
                second.build_again();
            }
            second.h.render();
            assert_eq!(second.memory.capture(), left.positions, "{kind:?} {has_state}");
            second.h.pump_layout(4);
            second.wait(20);
            assert_eq!(second.at(), place, "{kind:?} {has_state}");
        }
    }
}

/// Where people were and have been again is not kept for whatever comes to the same place of the page.
#[test]
fn a_list_that_is_replaced_later_starts_anew() {
    for kind in KINDS {
        let mut first = Visit::new(kind, 500.into(), None, false);
        first.scroll(2_010.0);
        let left = first.leave();
        let mut second = Visit::new(kind, 500.into(), Some(&left), false);
        second.build_again();
        second.wait(20);
        assert_eq!(second.at(), (0.0, 0.0), "{kind:?}");
    }
}
