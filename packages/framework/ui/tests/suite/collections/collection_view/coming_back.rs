//! People leave a page with a collection and come back to it. A router takes the page away meanwhile, and keeps where it was
//! scrolled to.

use nativeview_abi::ScrollEventInput;
use nativeview_interop::traits::{ContainerSize, TraitOverrides};
use nativeview_reactive::provide_context;
use nativeview_view::{ScrollMemory, Show, TraitScope};

use super::*;

/// A page of a phone with 205 deals.
struct Page {
    sheet: Sheet,
    memory: ScrollMemory,
    is_here: LocalSignal<bool>,
}

impl Page {
    fn new(kind: &str, mut spec: ViewSpec) -> Self {
        spec.layout.kind = kind.to_owned();
        let (memory, made) = (ScrollMemory::new(), Rc::new(Cell::new(None)));
        let (context, slot) = (memory.clone(), Rc::clone(&made));
        let sheet = Sheet::on(Some(screen(390.0, 640.0)), deals(), spec, move |table| {
            provide_context(context.clone());
            let is_here = LocalSignal::new(false);
            slot.set(Some(is_here));
            let view = move || CollectionView::builder().table(table).test_id("deals").build();
            Show::new(move || is_here.get(), view).into_any_view()
        });
        let is_here = made.get().expect("a page");
        let mut page = Self { sheet, memory, is_here };
        let more = (0..200).map(|at| {
            let stage = if at % 2 == 0 { "lead" } else { "won" };
            let fields = [("title", text(&format!("Deal {at}"))), ("stage", text(stage))];
            EntityRow::new(format!("z{at:03}"), FieldMap::from(fields.map(|(id, value)| (id.to_owned(), value))), 1)
        });
        page.sheet.store.apply_table_snapshot("deals", records().into_iter().chain(more), SnapshotStamp::new(2, 2), true);
        // The deals are there before the page, so a stage is called after the line that it begins in.
        page.sheet.act(|_| is_here.set(true));
        page.sheet.wait(10);
        page
    }

    /// Scrolls as a finger does it.
    fn scroll(&mut self, id: &str, x: f32, y: f32) {
        let node = self.sheet.node(id);
        let (x, y) = self.sheet.screen.as_mut().expect("a screen").set_scroll_offset(self.sheet.surface.store(), node, x, y);
        self.sheet.send(|batch, timestamp| {
            batch.push_scroll(ScrollEventInput {
                surface: SurfaceId::ROOT, node, timestamp, x, y, content_width: 1.0e4, content_height: 1.0e5,
            });
        });
        self.sheet.wait(30);
    }

    fn at(&self, id: &str) -> (f32, f32) {
        self.sheet.skia().scroll_offset(self.sheet.node(id))
    }

    /// Goes to another page and back.
    fn leave_and_come_back(&mut self) {
        let (memory, is_here) = (self.memory.clone(), self.is_here);
        let kept = memory.capture();
        self.sheet.act(|_| is_here.set(false));
        self.sheet.wait(4);
        assert!(!self.sheet.has("deals-root"));
        self.sheet.act(|_| {
            memory.restore(&kept);
            is_here.set(true);
        });
        self.sheet.wait(60);
    }
}

/// Nothing is built that a computer shows, only to be replaced as soon as the size is known.
#[test]
fn what_a_phone_shows_is_there_from_the_first_frame() {
    let first = |window: f32, kind: &'static str| {
        let mut spec = by_stage();
        spec.layout.kind = kind.to_owned();
        Sheet::on(None, deals(), spec, move |table| {
            let traits = TraitOverrides::new().with::<ContainerSize>(ContainerSize::new(window, 700.0));
            let view = move || CollectionView::builder().table(table).test_id("deals").build();
            TraitScope::new(traits, view()).into_any_view()
        })
    };
    let (phone, desk) = (first(390.0, ""), first(1_200.0, ""));
    assert!(phone.has("deals-list") && !phone.has("deals-table"));
    assert!(desk.has("deals-table") && !desk.has("deals-list"));
    let (phone, mut desk) = (first(390.0, "board"), first(1_200.0, "board"));
    assert!(phone.has("deals-names") && !desk.has("deals-names"));
    // The collection can have less room than its window.
    desk.resize("deals-root", 400.0, 600.0);
    let board = desk.surface.store().parent(desk.node("deals-board")).expect("what is around the board");
    let around = desk.surface.store().parent(board).expect("what is around the board");
    desk.send(|batch, at| batch.push_resize(SurfaceId::ROOT, around, at, 400.0, 600.0));
    assert!(desk.has("deals-names"));
}

#[test]
fn a_collection_is_where_people_left_it() {
    let grouped = || ViewSpec { groups: vec![Group::new("stage")], ..seeing(&["title", "stage"]) };
    for (kind, spec, scroller, place) in [
        ("list", seeing(&["title"]), "deals-grid", (0.0, 2_000.0)),
        ("list", grouped(), "deals-grid", (0.0, 2_000.0)),
        ("gallery", seeing(&["title"]), "deals-grid", (0.0, 2_000.0)),
        ("table", seeing(&["title"]), "deals-body", (0.0, 2_000.0)),
        ("table", grouped(), "deals-body", (0.0, 2_000.0)),
        ("board", grouped(), "deals-lanes", (390.0, 0.0)),
        ("board", grouped(), "deals-grid-0", (0.0, 2_000.0)),
    ] {
        let mut page = Page::new(kind, spec);
        page.scroll(scroller, place.0, place.1);
        assert_eq!(page.at(scroller), place, "{kind} {scroller}");
        for _ in 0..2 {
            page.leave_and_come_back();
            assert_eq!(page.at(scroller), place, "{kind} {scroller}");
        }
    }
}

/// The board has gone to a stage, and people have scrolled in it. Each of the two keeps its own place.
#[test]
fn a_board_and_its_stage_are_both_where_people_left_them() {
    let spec = ViewSpec { groups: vec![Group::new("stage")], ..seeing(&["title", "stage"]) };
    let mut page = Page::new("board", spec);
    page.scroll("deals-grid-0", 0.0, 2_000.0);
    page.scroll("deals-lanes", 390.0, 0.0);
    // The second stage begins in the line after the heading and the 103 cards of the first one.
    let won = "deals-grid-104";
    page.scroll(won, 0.0, 640.0);
    for _ in 0..2 {
        page.leave_and_come_back();
        assert_eq!(page.at("deals-lanes"), (390.0, 0.0));
        assert_eq!(page.at(won), (0.0, 640.0));
    }
}

/// A view that is built again begins with the width that it had, unless the window has got another one meanwhile.
#[test]
fn a_width_is_that_of_the_view_or_of_its_window() {
    use nativeview_reactive::untrack;
    use nativeview_ui::components::collection::Width;
    use nativeview_view::{Node, ReactiveSurface};
    let visit = |window: f32, state: Option<&[u8]>| {
        let (made, traits) = (Rc::new(Cell::new(None)), TraitOverrides::new().with::<ContainerSize>(ContainerSize::new(window, 700.0)));
        let out = Rc::clone(&made);
        let page = move || {
            let view = Show::new(|| true, move || {
                out.set(Some(Width::new()));
                Node::new()
            });
            TraitScope::new(traits, view.into_any_view())
        };
        let mut surface = match state {
            Some(state) => ReactiveSurface::with_state_snapshot(SurfaceId::ROOT, state, page).expect("the state"),
            None => ReactiveSurface::new(SurfaceId::ROOT, page),
        };
        let _ = surface.reconcile(nativeview_abi::FrameId(1));
        let width: Width = made.get().expect("a width");
        (surface, width)
    };
    let (first, width) = visit(1_200.0, None);
    let of = |surface: &ReactiveSurface, width: Width| surface.in_root_scope(|| untrack(|| width.get()));
    assert_eq!(of(&first, width), 1_200.0, "nobody knows better yet");
    first.in_root_scope(|| width.set(350.0));
    // While it is hidden, a view has no width. It is no other view then.
    for hidden in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        first.in_root_scope(|| width.set(hidden));
        assert_eq!(of(&first, width), 350.0);
    }
    let state = first.in_root_scope(|| first.runtime().dump_all_state());
    let (same, width) = visit(1_200.0, Some(&state));
    assert_eq!(of(&same, width), 350.0);
    let (turned, width) = visit(844.0, Some(&state));
    assert_eq!(of(&turned, width), 844.0);
    let (unknown, width) = visit(0.0, Some(&state));
    assert_eq!(of(&unknown, width), 350.0);
}
