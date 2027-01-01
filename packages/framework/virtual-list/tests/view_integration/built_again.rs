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
    /// It stays at its end when items come there.
    sticks: bool,
    /// The list knows how long its items are only when they are there.
    measures: bool,
}

impl From<usize> for Content {
    fn from(count: usize) -> Self {
        Self { count, above: 0, starts: InitialAnchor::Start, sticks: false, measures: false }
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
                anchor: AnchorConfig {
                    initial_anchor: content.starts,
                    stick_to_end: StickToEndConfig { enabled: content.sticks, ..StickToEndConfig::default() },
                    ..AnchorConfig::default()
                },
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
                .fixed_item_size(move || (!content.measures).then_some(ITEM))
                .test_id("list")
                .render_item(move |at: usize| match content.measures {
                    true => Node::new().style(TypedStyle::new().height_px(ITEM)).child(Text(at.to_string())).into_any_view(),
                    false => text(at),
                })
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
            let positions = Visit::new(kind, 0.into(), Some(&left), has_state).leave().positions;
            assert_eq!(positions, left.positions, "{kind:?} without an item");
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

/// A page with lists below a header.
struct Headed {
    h: Harness,
    memory: ScrollMemory,
    counts: LocalSignal<[usize; 2]>,
    control: SliverController,
}

impl Headed {
    /// The header is so high, and the lists have so many items.
    fn new(head: f32, counts: [usize; 2], left: &[ScrollPosition], state: Option<&[u8]>) -> Self {
        let memory = ScrollMemory::new();
        memory.restore(left);
        let (context, made) = (memory.clone(), Rc::new(Cell::new(None)));
        let out = Rc::clone(&made);
        let page = move || {
            nativeview_reactive::provide_context(context);
            let counts = LocalSignal::new(counts);
            let control = SliverController::new(SliverControllerConfig::default());
            out.set(Some((counts, control)));
            let view = move |counts: &[usize; 2]| {
                let list = |key: u64, count: usize| {
                    let text = |at: usize| Text(at.to_string()).into_any_view();
                    Sliver::list(ItemKey(key), count).fixed_item_size(ITEM).render_item(text)
                };
                let head = Sliver::box_view(ItemKey(1), head, || Text("Deals").into_any_view()).fixed_extent(true);
                let slivers = vec![head, list(2, counts[0]), list(3, counts[1])];
                SliverScrollView::builder().controller(control).test_id("list").slivers(slivers).build()
            };
            let style = TypedStyle::new().width_px(VIEWPORT.0).height_px(VIEWPORT.1);
            Node::new().style(style).child(KeyedRemount::new(move || counts.get(), view))
        };
        let surface = match state {
            Some(state) => ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, state, page).expect("the state"),
            None => ReactiveSurface::new(SurfaceId::ROOT, page),
        };
        let h = Harness::of(VIEWPORT.0, VIEWPORT.1, surface);
        let (counts, control) = made.take().expect("a page");
        let mut page = Self { h, memory, counts, control };
        page.settle();
        page
    }

    fn settle(&mut self) {
        self.h.pump_layout(4);
        for _ in 0..30 {
            self.h.ts_us += 16_000;
            self.h.surface.tick(self.h.ts_us / 1_000);
            self.h.render();
            self.h.pump_layout(4);
        }
    }

    fn fill(&mut self, counts: [usize; 2]) {
        let signal = self.counts;
        self.h.surface.in_root_scope(|| signal.set(counts));
        self.settle();
    }

    fn scroll(&mut self, y: f32) {
        let list = self.h.find("list");
        self.h.backend.scene_mut().set_scroll_offset_clamped(self.h.surface.store(), list, 0.0, y);
        self.h.dispatch_scroll(list, 0.0, y, 16);
        self.settle();
    }

    fn at(&self) -> f64 {
        self.h.surface.in_root_scope(|| self.control.scroll_offset().peek())
    }

    fn leave(self) -> Left {
        let state = self.h.surface.in_root_scope(|| self.h.surface.runtime().dump_all_state());
        Left { positions: self.memory.capture(), state }
    }
}

/// A list below something else is there as soon as that is, but without its items.
#[test]
fn a_list_below_a_header_waits_for_its_items() {
    for head in [200.0, 600.0] {
        let mut first = Headed::new(head, [500, 3], &[], None);
        first.scroll(2_010.0);
        assert_eq!(first.at(), 2_010.0);
        let left = first.leave();
        let near = f64::from(head - VIEWPORT.1).max(0.0);
        for state in [None, Some(&left.state[..])] {
            let mut second = Headed::new(head, [0, 0], &left.positions, state);
            assert_eq!(second.at(), near, "as near as it can");
            assert_eq!(second.memory.capture(), left.positions, "it is still on its way");
            // A part of the items is there. The other list still loads, or has nothing in it.
            second.fill([20, 0]);
            assert_eq!(second.at(), f64::from(head + 20.0 * ITEM - VIEWPORT.1), "as near as it can");
            assert_eq!(second.memory.capture(), left.positions, "it is still on its way");
            second.fill([500, 3]);
            assert_eq!(second.at(), 2_010.0);
            assert_eq!(second.memory.capture(), left.positions);

            // All of them are there, but fewer than before. It does not go on when there are more some time later.
            let mut shorter = Headed::new(head, [0, 0], &left.positions, state);
            shorter.fill([20, 1]);
            let end = f64::from(head + 21.0 * ITEM - VIEWPORT.1);
            assert_eq!(shorter.at(), end);
            shorter.fill([500, 3]);
            assert_eq!(shorter.at(), end);

            // People scroll while it waits.
            let mut taken = Headed::new(head, [20, 0], &left.positions, state);
            taken.scroll(120.0);
            taken.fill([500, 3]);
            assert_eq!(taken.at(), 120.0);
        }
    }
}

/// Without a router there is only the state. People leave twice before the items are there.
#[test]
fn the_state_of_lists_below_a_header_waits_as_well() {
    for head in [200.0, 600.0] {
        let mut first = Headed::new(head, [500, 3], &[], None);
        first.scroll(2_010.0);
        let mut left = first.leave();
        for _ in 0..2 {
            left = Headed::new(head, [0, 0], &[], Some(&left.state)).leave();
        }
        let mut last = Headed::new(head, [0, 0], &[], Some(&left.state));
        last.fill([500, 3]);
        assert_eq!(last.at(), 2_010.0);
        // At the end of what is there, while one list never gets an item.
        last.fill([20, 0]);
        last.scroll(40.0);
        let left = last.leave();
        assert_eq!(Headed::new(head, [500, 3], &[], Some(&left.state)).at(), 40.0);
    }
}

/// A chat stays at its end while messages come. Its way back to what people read is not over with that.
#[test]
fn a_list_that_sticks_to_its_end_still_goes_back() {
    let content = Content { starts: InitialAnchor::End, sticks: true, ..500.into() };
    let mut first = Visit::new(Kind::Down, content, None, false);
    first.scroll(2_010.0);
    let left = first.leave();
    for count in [10, 30, 45] {
        let mut second = Visit::begin(Kind::Down, Content { count, ..content }, Some(&left), false);
        second.h.pump_layout(1);
        let signal = second.count;
        for count in [count + 2, 500] {
            second.h.surface.in_root_scope(|| signal.set(count));
            second.h.render();
            second.h.pump_layout(1);
        }
        second.wait(20);
        assert_eq!(second.at(), (0.0, 2_010.0), "{count}");
    }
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
    let content = Content { starts: InitialAnchor::End, measures: true, ..500.into() };
    for has_state in [false, true] {
        let mut second = Visit::begin(Kind::Down, content, Some(&left), has_state);
        second.h.pump_layout(1);
        assert_eq!(second.memory.capture(), left.positions, "it is not there yet");
        let list = second.h.find("list");
        // No host tells of this commit only after it has told of the next scroll.
        second.h.backend.drain_events(&mut EventBatchBuf::new());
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
