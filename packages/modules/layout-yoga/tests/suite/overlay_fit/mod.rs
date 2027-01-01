//! An overlay grows to its anchor and is held in the room there is on Yoga as on Taffy, and so are its contents. A box that
//! matches one side of its anchor keeps its own size on the other one.

mod pass2;
mod pass3;
mod pass4;
mod pass5;
mod ratio_and_rounding;
mod ratio_in_containers;
mod width_share;

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, BoxSizing, DebugId, FlexDirection, Layout, Overflow, Overlay, OverlayFlags,
    OverlayLayer, OverlayPlacement, Position, Responsive, Scroll, ScrollAxes, TextContent, Visual,
};

use crate::require::require_yoga_or_skip;

const WINDOW: Viewport = Viewport { width: 300.0, height: 400.0, scale_factor: 1.0 };

fn px(length: f32) -> Length {
    Length::points(length)
}

/// The same menu on both engines: `root > [anchor, menu > [text, list > rows]]`.
struct Both {
    store: NodeStore,
    changes: ChangeSet,
    taffy: LaidOutScene<TaffyStoreLayout>,
    yoga: LaidOutScene<YogaLayoutEngine>,
    anchor: NodeId,
    menu: NodeId,
    list: NodeId,
    rows: Vec<NodeId>,
}

impl Both {
    fn open() -> Self {
        let mut store = NodeStore::new();
        let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
        let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
        taffy.set_viewport(WINDOW);
        yoga.set_viewport(WINDOW);
        let mut tx = store.tx();
        let [anchor, menu, text, list] = core::array::from_fn(|_| tx.create());
        let rows: Vec<_> = (0..6).map(|_| tx.create()).collect();
        tx.edit::<DebugId>(anchor).id("anchor");
        tx.edit::<Layout>(anchor)
            .position(Position::Absolute)
            .inset_left(px(20.0))
            .inset_top(px(40.0))
            .width(px(252.0))
            .height(px(36.0));
        tx.edit::<Layout>(menu)
            .flex_direction(FlexDirection::Column)
            .width(px(132.0))
            .padding_top(px(4.0))
            .padding_right(px(4.0))
            .padding_bottom(px(4.0))
            .padding_left(px(4.0));
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .options(OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE);
        tx.edit::<TextContent>(text).text("What a member of this group may see and change in it.");
        tx.edit::<Layout>(text).flex_shrink(0.0);
        tx.edit::<Layout>(list).flex_direction(FlexDirection::Column).flex_shrink(1.0).min_height(px(0.0));
        tx.edit::<Visual>(list).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical);
        for &row in &rows {
            tx.edit::<Layout>(row).height(px(30.0)).flex_shrink(0.0);
        }
        tx.set_children(list, &rows);
        tx.set_children(menu, &[text, list]);
        tx.set_children(NodeId::ROOT, &[anchor, menu]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        let mut both = Self { store, changes, taffy, yoga, anchor, menu, list, rows };
        both.follow();
        both
    }

    fn follow(&mut self) {
        self.taffy.commit_frame(&self.store, &self.changes);
        self.yoga.commit_frame(&self.store, &self.changes);
    }

    #[track_caller]
    fn change(&mut self, what: &str, edit: impl FnOnce(&mut Transaction<'_>)) {
        let mut tx = self.store.tx();
        edit(&mut tx);
        tx.commit_into(&mut self.changes);
        self.follow();
        self.check(what);
    }

    #[track_caller]
    fn check(&self, what: &str) {
        for id in (0..self.store.capacity()).filter_map(|index| self.store.id_at(index)) {
            if self.store.is_inline(id) || !self.store.is_connected(id) {
                continue;
            }
            assert_eq!(self.yoga.layout_of(id), self.taffy.layout_of(id), "{what}: the box of {id:?}");
        }
        assert_eq!(self.yoga.open_overlays(), self.taffy.open_overlays(), "{what}");
    }
}

#[test]
fn a_menu_and_its_contents_follow_the_anchor_and_the_room() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut both = Both::open();
    both.check("wider than itself");
    let width = |both: &Both| both.yoga.layout_of(both.rows[5]).expect("a row").width;
    assert_eq!(width(&both), 244.0);
    let (anchor, menu) = (both.anchor, both.menu);
    for (at, wide) in [(40.0, 100.0), (40.0, 200.0), (200.0, 200.0), (300.0, 252.0), (190.0, 252.0), (40.0, 252.0)] {
        both.change(&format!("an anchor of {wide} at {at}"), |tx| {
            tx.edit::<Layout>(anchor).inset_top(px(at)).width(px(wide));
        });
        assert_eq!(width(&both), wide.max(132.0) - 8.0);
    }
    both.change("little room", |tx| {
        tx.edit::<Layout>(anchor).inset_top(px(190.0));
    });
    let list = both.yoga.layout_of(both.list).expect("the list");
    assert!(list.height < 180.0, "the list scrolls in {}", list.height);
    both.change("a min height", |tx| {
        tx.edit::<Layout>(menu).min_height(px(210.0));
    });
    both.change("a share of the window", |tx| {
        tx.edit::<Layout>(menu).min_height(Length::AUTO).min_width(Length::percent(90.0)).max_height(Length::percent(30.0));
    });
    both.change("a set height", |tx| {
        tx.edit::<Layout>(menu).min_width(Length::AUTO).max_height(Length::AUTO).height(px(150.0));
    });
    both.change("a content box", |tx| {
        tx.edit::<Layout>(menu).height(Length::AUTO).box_sizing(BoxSizing::ContentBox).max_width(px(220.0));
    });
    for matched in [AnchorSizeMatch::Width, AnchorSizeMatch::Height, AnchorSizeMatch::Both, AnchorSizeMatch::None] {
        both.change(&format!("matching {matched:?}"), |tx| {
            tx.edit::<Overlay>(menu).size_match(matched);
        });
    }
    both.change("closed", |tx| {
        tx.edit::<Overlay>(menu).options(OverlayFlags::empty());
    });
    both.change("a dialog", |tx| {
        tx.edit::<Layout>(menu).box_sizing(BoxSizing::BorderBox).width(px(500.0));
        tx.edit::<Overlay>(menu).layer(OverlayLayer::Modal).anchor_id("").options(OverlayFlags::OPEN);
    });
}

#[test]
fn a_box_in_the_tree_that_matches_one_side_of_its_anchor_keeps_the_other() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut both = Both::open();
    let anchor = both.anchor;
    let mut label = NodeId::NULL;
    for (matched, sizing) in [
        (AnchorSizeMatch::Width, BoxSizing::BorderBox),
        (AnchorSizeMatch::Height, BoxSizing::BorderBox),
        (AnchorSizeMatch::Width, BoxSizing::ContentBox),
        (AnchorSizeMatch::Both, BoxSizing::ContentBox),
    ] {
        both.change(&format!("matching {matched:?} with {sizing:?}"), |tx| {
            if label.is_null() {
                label = tx.create();
                tx.append_child(NodeId::ROOT, label);
            }
            tx.edit::<TextContent>(label).text("A text that wraps in the width of its anchor, and is as high as its lines.");
            tx.edit::<Layout>(label)
                .position(Position::Absolute)
                .width(px(100.0))
                .padding_left(px(10.0))
                .padding_top(px(6.0))
                .box_sizing(sizing);
            tx.edit::<Responsive>(label)
                .anchor_target("anchor")
                .anchor_placement(AnchorPlacement::Bottom)
                .anchor_size_match(matched);
            tx.edit::<DebugId>(anchor).id("anchor");
            tx.edit::<Responsive>(anchor).anchor_name("anchor");
        });
    }
}

#[test]
fn a_frame_in_which_nothing_changes_leaves_a_menu_in_little_room_alone() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut both = Both::open();
    let anchor = both.anchor;
    both.change("little room", |tx| {
        tx.edit::<Layout>(anchor).inset_top(px(190.0));
    });
    let nothing = ChangeSet::default();
    for _ in 0..2 {
        assert!(!both.yoga.commit_frame(&both.store, &nothing).layout_ran);
        assert!(!both.yoga.reconcile_overlays_with_transform(&both.store, |_, base| base), "laid out as it is");
    }
    assert!(!both.yoga.layout_engine_mut().compute_layout(&both.store, NodeId::ROOT, WINDOW));
    both.check("after frames without a change");
}
