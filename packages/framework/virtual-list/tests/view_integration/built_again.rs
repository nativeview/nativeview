//! A router takes the page of a list away and builds it again when people come back. It remembers where the list was
//! scrolled to in a [`ScrollMemory`], and mostly also the state of the page.

use super::*;
use nativeview_view::{AnyView, KeyedRemount, ScrollMemory, ScrollPosition, ScrollProps};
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
    /// No list, but a node that scrolls.
    Plain,
}

const KINDS: [Kind; 6] = [Kind::Down, Kind::Across, Kind::RightToLeft, Kind::Grid, Kind::Slivers, Kind::Plain];

/// How long an item is.
const ITEM: f32 = 40.0;
const VIEWPORT: (f32, f32) = (400.0, 300.0);

/// What a page shows.
#[derive(Clone, Copy)]
struct Content {
    count: usize,
    /// So many items are new above those that were there before, or so many are gone.
    above: i64,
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
        Kind::Down | Kind::Grid | Kind::Slivers | Kind::Plain => (Axis::Vertical, InlineDirection::Ltr),
        Kind::Across => (Axis::Horizontal, InlineDirection::Ltr),
        Kind::RightToLeft => (Axis::Horizontal, InlineDirection::Rtl),
    };
    let text = |at: usize| Text(at.to_string()).into_any_view();
    match kind {
        Kind::Plain => {
            place.take();
            let content = move || TypedStyle::new().flex_shrink(0.0).height_px(count.get() as f32 * ITEM);
            Node::new()
                .test_id("list")
                .style(TypedStyle::new().flex_col().width_pct(100.0).height_pct(100.0))
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .child(Node::new().style(content))
                .into_any_view()
        }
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
            VirtualList::builder()
                .controller(control)
                .item_count(move || Some(count.get()))
                .get_key(move |at: usize| ItemKey((1_000 + at as i64 - content.above) as u64))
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
            Kind::Down | Kind::Slivers | Kind::Plain => (0.0, by),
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
        let (x, y) = self.h.backend.scene().scroll_offset(self.h.find("list"));
        let sign = if self.kind == Kind::RightToLeft { -1.0 } else { 1.0 };
        let at = (f64::from(x) * sign, f64::from(y));
        if let Some(place) = self.place.borrow().as_ref() {
            assert_eq!(self.h.surface.in_root_scope(|| place()), at, "{:?}", self.kind);
        }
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

/// The same if there is less in the list than it takes to be as far from its start as before.
#[test]
fn people_see_the_same_items_when_most_others_are_gone() {
    let mut first = Visit::new(Kind::Down, 500.into(), None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    let content = Content { above: -40, ..50.into() };
    let second = Visit::new(Kind::Down, content, Some(&left), true);
    assert_eq!(second.at(), (0.0, 2_010.0 - f64::from(40.0 * ITEM)));
}

/// Without a router, a list has only its state.
#[test]
fn a_list_with_nothing_but_its_state_waits_as_well() {
    for kind in KINDS.into_iter().filter(|kind| *kind != Kind::Slivers) {
        let mut first = Visit::new(kind, 500.into(), None, false);
        first.scroll(2_010.0);
        let (place, left) = (first.at(), Left { positions: Vec::new(), ..first.leave() });
        let mut second = Visit::new(kind, 0.into(), Some(&left), true);
        // Once more before anything is there.
        let left = second.leave();
        second = Visit::new(kind, 0.into(), Some(&left), true);
        second.wait(60);
        second.add(500);
        assert_eq!(second.at(), place, "{kind:?}");
    }
}

/// A list below something else is there as soon as that is, but without its items.
#[test]
fn a_list_below_a_header_waits_for_its_items() {
    let page = |memory: ScrollMemory, count: usize| {
        let made = Rc::new(Cell::new(None));
        let out = Rc::clone(&made);
        let h = Harness::new(VIEWPORT.0, VIEWPORT.1, move || {
            nativeview_reactive::provide_context(memory);
            let count = LocalSignal::new(count);
            let control = SliverController::new(SliverControllerConfig::default());
            out.set(Some((count, control)));
            let list = move |count: &usize| {
                let head = Sliver::box_view(ItemKey(1), 200.0, || Text("Deals").into_any_view()).fixed_extent(true);
                let list = Sliver::list(ItemKey(2), *count).fixed_item_size(ITEM).render_item(|at| Text(at.to_string()).into_any_view());
                SliverScrollView::builder().controller(control).test_id("list").slivers(vec![head, list]).build()
            };
            let style = TypedStyle::new().width_px(VIEWPORT.0).height_px(VIEWPORT.1);
            Node::new().style(style).child(KeyedRemount::new(move || count.get(), list))
        });
        let (count, control) = made.take().expect("a page");
        (h, count, control)
    };
    let settle = |h: &mut Harness| {
        h.pump_layout(4);
        for _ in 0..30 {
            h.ts_us += 16_000;
            h.surface.tick(h.ts_us / 1_000);
            h.render();
            h.pump_layout(4);
        }
    };
    let memory = ScrollMemory::new();
    let (mut h, _, control) = page(memory.clone(), 500);
    settle(&mut h);
    let list = h.find("list");
    h.backend.scene_mut().set_scroll_offset_clamped(h.surface.store(), list, 0.0, 2_010.0);
    h.dispatch_scroll(list, 0.0, 2_010.0, 16);
    settle(&mut h);
    assert_eq!(h.surface.in_root_scope(|| control.scroll_offset().peek()), 2_010.0);
    let left = memory.capture();
    assert_eq!(left.iter().map(|place| (place.x, place.y)).collect::<Vec<_>>(), [(0.0, 2_010.0)]);

    for people_scroll in [false, true] {
        let memory = ScrollMemory::new();
        memory.restore(&left);
        let (mut h, count, control) = page(memory.clone(), 0);
        settle(&mut h);
        assert_eq!(memory.capture(), left, "it is still on its way");
        h.surface.in_root_scope(|| count.set(20));
        settle(&mut h);
        let mut expected = f64::from(200.0 + 20.0 * ITEM - VIEWPORT.1);
        if people_scroll {
            let list = h.find("list");
            h.backend.scene_mut().set_scroll_offset_clamped(h.surface.store(), list, 0.0, 120.0);
            h.dispatch_scroll(list, 0.0, 120.0, 16);
            expected = 120.0;
        }
        assert_eq!(h.surface.in_root_scope(|| control.scroll_offset().peek()), expected, "as far as it can go");
    }

    // All of its items come at once.
    let memory = ScrollMemory::new();
    memory.restore(&left);
    let (mut h, count, control) = page(memory, 0);
    settle(&mut h);
    h.surface.in_root_scope(|| count.set(500));
    settle(&mut h);
    assert_eq!(h.surface.in_root_scope(|| control.scroll_offset().peek()), 2_010.0);
}

/// People leave a chat before it knows how long it is. Nobody has been anywhere yet.
#[test]
fn a_list_that_people_leave_too_early_starts_where_it_starts() {
    let end = f64::from(500.0 * ITEM - VIEWPORT.1);
    for (starts, place) in [(InitialAnchor::End, end), (InitialAnchor::Index(100, ScrollAlign::Start), f64::from(100.0 * ITEM))] {
        let content = Content { starts, ..500.into() };
        let left = Visit::begin(Kind::Down, content, None, false).leave();
        assert_eq!(left.positions, []);
        for has_state in [false, true] {
            assert_eq!(Visit::new(Kind::Down, content, Some(&left), has_state).at(), (0.0, place), "{starts:?} {has_state}");
        }
    }
}

/// The view stays, and only shows another entry of the history.
#[test]
fn an_entry_without_a_place_does_not_get_that_of_another_one() {
    for kind in KINDS.into_iter().filter(|kind| *kind != Kind::Slivers) {
        let mut visit = Visit::new(kind, 500.into(), None, false);
        visit.scroll(2_010.0);
        let left = visit.memory.capture();
        visit.add(5);
        let place = visit.at();
        let memory = visit.memory.clone();
        visit.h.surface.in_root_scope(|| memory.restore(&left));
        visit.h.render();
        // Before the items are there, people go on to an entry that they have not been to.
        visit.h.surface.in_root_scope(|| memory.restore(&[]));
        visit.add(500);
        assert_eq!(visit.at(), place, "{kind:?}");
    }
}

/// Most items go while people look at the list, and come back. What it shows belongs to where it was moved to.
#[test]
fn a_list_knows_where_fewer_items_moved_it() {
    for kind in KINDS.into_iter().filter(|kind| *kind != Kind::Slivers) {
        for frames in [0, 60] {
            let mut visit = Visit::new(kind, 500.into(), None, false);
            visit.scroll(2_010.0);
            visit.wait(frames);
            for count in [5, 500, 5, 500] {
                visit.add(count);
                // This also compares the list with the host.
                let (x, y) = visit.at();
                let along = if matches!(kind, Kind::Across | Kind::RightToLeft) { x } else { y };
                assert_eq!(along, 0.0, "{kind:?} {frames} {count}");
                let kept = visit.memory.capture()[0];
                assert_eq!((f64::from(kept.x), f64::from(kept.y)), (x, y), "{kind:?} {frames} {count}");
            }
        }
    }
}

/// A chat shows another entry of the history, in which people had gone to the start.
#[test]
fn a_list_goes_to_the_start_although_it_starts_at_the_end() {
    let content = Content { starts: InitialAnchor::End, ..500.into() };
    let mut first = Visit::new(Kind::Down, content, None, false);
    first.scroll(0.0);
    let left = first.memory.capture();
    assert_eq!((left[0].x, left[0].y), (0.0, 0.0));
    let mut second = Visit::begin(Kind::Down, content, None, false);
    let memory = second.memory.clone();
    second.h.surface.in_root_scope(|| memory.restore(&left));
    second.h.render();
    second.h.pump_layout(4);
    second.wait(20);
    assert_eq!(second.at(), (0.0, 0.0));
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

/// A list that does not start at its start is there only after some frames. People can have it under their finger before.
#[test]
fn nothing_moves_a_list_that_people_scroll_before_it_is_there() {
    let mut first = Visit::new(Kind::Down, 500.into(), None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    let content = Content { starts: InitialAnchor::End, ..500.into() };
    for has_state in [false, true] {
        let mut second = Visit::begin(Kind::Down, content, Some(&left), has_state);
        second.h.pump_layout(1);
        let list = second.h.find("list");
        second.h.backend.scene_mut().set_scroll_offset_clamped(second.h.surface.store(), list, 0.0, 120.0);
        second.h.dispatch_scroll(list, 0.0, 120.0, 16);
        second.wait(20);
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
                second.h.render();
            }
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
