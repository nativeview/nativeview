//! What is hidden keeps its place. A page that people come back to is where they left it, as in a browser.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};

use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, Overflow, Scroll, ScrollAxes, Visual, register_core_tables,
};

/// A page with a list that is larger than the page in both directions.
struct Page {
    store: NodeStore,
    scene: LaidOutScene<TaffyStoreLayout>,
    page: NodeId,
    list: NodeId,
    content: NodeId,
    scrolled: usize,
}

impl Page {
    fn new(is_rtl: bool) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (page, list, content) = {
            let mut tx = store.tx();
            let (page, list, content) = (tx.create(), tx.create(), tx.create());
            tx.edit::<Layout>(page).width(Length::points(200.0)).height(Length::points(100.0));
            if is_rtl {
                tx.edit::<Layout>(page).direction(Direction::Rtl);
            }
            tx.edit::<Layout>(list)
                .flex_direction(FlexDirection::Column)
                .width(Length::percent(100.0))
                .height(Length::percent(100.0));
            tx.edit::<Visual>(list).overflow_x(Overflow::Scroll).overflow_y(Overflow::Scroll);
            tx.edit::<Scroll>(list).axes(ScrollAxes::Both);
            tx.edit::<Layout>(content)
                .flex_shrink(0.0)
                .width(Length::points(500.0))
                .height(Length::points(900.0));
            tx.set_children(list, &[content]);
            tx.set_children(page, &[list]);
            tx.set_children(NodeId::ROOT, &[page]);
            tx.commit_into(&mut changes);
            (page, list, content)
        };
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self { store, scene, page, list, content, scrolled: 0 }
    }

    fn change(&mut self, change: impl FnOnce(&mut nativeview_store::Transaction<'_>, &Nodes)) {
        let nodes = Nodes { page: self.page, list: self.list, content: self.content };
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        change(&mut tx, &nodes);
        tx.commit_into(&mut changes);
        self.scene.commit_frame(&self.store, &changes);
        self.scrolled = self.scene.last_reconciled_scroll_nodes().len();
    }

    fn show(&mut self, is_shown: bool) {
        let display = if is_shown { Display::Flex } else { Display::None };
        self.change(|tx, nodes| {
            tx.edit::<Layout>(nodes.page).display(display);
        });
    }

    fn at(&self) -> (f32, f32) {
        self.scene.scroll_offset(self.list)
    }
}

/// The nodes of a [`Page`].
struct Nodes {
    page: NodeId,
    list: NodeId,
    content: NodeId,
}

#[test]
fn a_list_is_where_it_was_after_its_page_was_hidden() {
    for (is_rtl, place) in [(false, (120.0, 340.0)), (true, (-120.0, 340.0))] {
        let mut page = Page::new(is_rtl);
        page.scene.set_scroll_offset_clamped(&page.store, page.list, place.0, place.1);
        assert_eq!(page.at(), place);
        for _ in 0..2 {
            page.show(false);
            // Nobody scrolled, so nothing says that it did.
            assert_eq!((page.at(), page.scrolled), (place, 0), "{is_rtl}");
            page.show(true);
            assert_eq!((page.at(), page.scrolled), (place, 0), "{is_rtl}");
        }
    }
}

#[test]
fn a_list_is_where_it_was_after_it_moved_and_after_it_was_nowhere() {
    let mut page = Page::new(false);
    let place = (120.0, 340.0);
    page.scene.set_scroll_offset_clamped(&page.store, page.list, place.0, place.1);
    page.change(|tx, nodes| {
        let other = tx.create();
        tx.edit::<Layout>(other).width(Length::points(200.0)).height(Length::points(100.0));
        tx.set_children(other, &[nodes.list]);
        tx.set_children(NodeId::ROOT, &[other, nodes.page]);
    });
    assert_eq!((page.at(), page.scrolled), (place, 0), "in another parent");
    page.change(|tx, nodes| tx.detach_child(nodes.list));
    assert_eq!((page.at(), page.scrolled), (place, 0), "nowhere");
    page.change(|tx, nodes| tx.set_children(nodes.page, &[nodes.list]));
    assert_eq!((page.at(), page.scrolled), (place, 0), "back again");
}

#[test]
fn a_list_that_got_shorter_meanwhile_goes_to_its_end() {
    let mut page = Page::new(false);
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 120.0, 700.0);
    page.show(false);
    page.change(|tx, nodes| {
        tx.edit::<Layout>(nodes.content).height(Length::points(400.0));
    });
    assert_eq!((page.at(), page.scrolled), ((120.0, 700.0), 0), "it cannot know yet how far it can go");
    page.show(true);
    assert_eq!((page.at(), page.scrolled), ((120.0, 300.0), 1));
}

/// An app can ask for a place while nobody sees the list, for example for the one where people left it.
#[test]
fn a_request_waits_until_the_list_is_there() {
    let mut page = Page::new(false);
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 0.0, 700.0);
    page.show(false);
    page.change(|tx, nodes| {
        tx.edit::<Scroll>(nodes.list).requested_scroll_y(Some(250.0)).requested_scroll_seq(1);
    });
    assert_eq!(page.at(), (0.0, 700.0));
    page.show(true);
    assert_eq!((page.at(), page.scrolled), ((0.0, 250.0), 1));
    // It was one request. People can go on from there.
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 0.0, 400.0);
    page.show(false);
    page.show(true);
    assert_eq!(page.at(), (0.0, 400.0));
}

/// The list itself can be what is hidden, too.
#[test]
fn a_hidden_list_keeps_its_place() {
    let mut page = Page::new(false);
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 60.0, 340.0);
    for display in [Display::None, Display::Flex] {
        page.change(|tx, nodes| {
            tx.edit::<Layout>(nodes.list).display(display);
        });
        assert_eq!((page.at(), page.scrolled), ((60.0, 340.0), 0));
    }
}

/// UIKit resets a list without a size to its start and says that it scrolled. In a browser, scrolling something hidden
/// does nothing.
#[test]
fn nothing_scrolls_what_is_hidden() {
    for (is_rtl, place) in [(false, (120.0, 340.0)), (true, (-120.0, 340.0))] {
        let mut page = Page::new(is_rtl);
        page.scene.set_scroll_offset_clamped(&page.store, page.list, place.0, place.1);
        page.show(false);
        let stays = (place.0, place.1, false);
        let Page { store, scene, list, .. } = &mut page;
        assert_eq!(scene.set_scroll_offset_clamped(store, *list, 0.0, 0.0), stays);
        assert_eq!(scene.set_scroll_offset_clamped_with_bounds(store, *list, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0), stays);
        assert_eq!(scene.apply_scroll_delta(store, *list, -place.0, -place.1), stays);
        assert_eq!(page.at(), place);
        page.show(true);
        assert_eq!(page.at(), place);
        page.scene.apply_scroll_delta(&page.store, page.list, 0.0, 10.0);
        assert_eq!(page.at(), (place.0, 350.0), "people can go on from there");
    }
}

/// A list that has no size but is not hidden, such as one in a closed panel, still scrolls.
#[test]
fn a_list_without_a_size_scrolls() {
    let mut page = Page::new(false);
    page.change(|tx, nodes| {
        tx.edit::<Layout>(nodes.page).width(Length::points(0.0)).height(Length::points(0.0));
    });
    assert!(!page.scene.is_hidden(&page.store, page.list));
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 0.0, 340.0);
    assert_eq!(page.at(), (0.0, 340.0));
}

/// Nor does a wheel, for example with an event that was on its way when the page went away.
#[test]
fn a_wheel_does_not_scroll_what_is_hidden() {
    use nativeview_layout::ScrollInputKind;
    let mut page = Page::new(false);
    page.scene.set_scroll_offset_clamped(&page.store, page.list, 120.0, 340.0);
    page.show(false);
    for node in [page.list, page.content] {
        let _ = page.scene.apply_scroll_chain(&page.store, node, 10.0, -50.0, ScrollInputKind::DiscreteLines);
        assert_eq!(page.at(), (120.0, 340.0));
    }
    page.show(true);
    assert_eq!(page.at(), (120.0, 340.0));
    let _ = page.scene.apply_scroll_chain(&page.store, page.list, 0.0, -50.0, ScrollInputKind::DiscreteLines);
    assert_eq!(page.at(), (120.0, 290.0));
}

/// A page that was hidden from its first frame on has no layout at all.
#[test]
fn a_list_without_a_layout_is_hidden_if_its_page_is() {
    let mut page = Page::new(false);
    let mut made = None;
    page.change(|tx, nodes| {
        let (hidden, list) = (tx.create(), tx.create());
        tx.edit::<Layout>(hidden).display(Display::None);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Both);
        tx.set_children(hidden, &[list]);
        tx.set_children(NodeId::ROOT, &[nodes.page, hidden]);
        made = Some((hidden, list));
    });
    let (hidden, list) = made.expect("two nodes");
    assert!(page.scene.is_hidden(&page.store, hidden) && page.scene.is_hidden(&page.store, list));
    assert!(!page.scene.is_hidden(&page.store, page.page) && !page.scene.is_hidden(&page.store, page.list));
}
