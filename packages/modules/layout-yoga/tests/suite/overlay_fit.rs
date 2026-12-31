//! An overlay grows to its anchor and is held in the room there is on Yoga as on Taffy, and so are its contents. A box that
//! matches one side of its anchor keeps its own size on the other one.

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

#[test]
fn share_of_width_in_content_sized_box_matches_chrome_on_taffy_and_yoga() {
    if !require_yoga_or_skip() {
        return;
    }
    use nativeview_tables::tables::AlignItems;
    let vp = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

    fn pad(tx: &mut Transaction<'_>, id: NodeId, v: f32) {
        tx.edit::<Layout>(id)
            .padding_top(px(v))
            .padding_right(px(v))
            .padding_bottom(px(v))
            .padding_left(px(v));
    }
    fn fixed_col(tx: &mut Transaction<'_>) -> (NodeId, NodeId) {
        let (b, sib, cover) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(b)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .flex_direction(FlexDirection::Column);
        pad(tx, b, 4.0);
        tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.set_children(b, &[sib, cover]);
        tx.set_children(NodeId::ROOT, &[b]);
        (b, cover)
    }

    type Build = fn(&mut Transaction<'_>) -> (NodeId, NodeId);
    type ParityCase = (&'static str, Build, (f32, f32), (f32, f32));
    let cases: &[ParityCase] = &[
        (
            "fixed_col_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_col_pct50_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).width(Length::percent(50.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 63.0),
            (50.0, 25.0),
        ),
        (
            "fixed_col_auto_stretch_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_col_container_child_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                let inner = tx.create();
                tx.edit::<Layout>(c).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.edit::<Layout>(inner).width(px(20.0)).height(px(10.0)).flex_shrink(0.0);
                tx.set_children(c, &[inner]);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_col_nested_pct100_then_pct100_ar2",
            |tx| {
                let (b, wrap) = fixed_col(tx);
                let c = tx.create();
                tx.edit::<Layout>(wrap).flex_direction(FlexDirection::Column).width(Length::percent(100.0)).flex_shrink(0.0);
                pad(tx, wrap, 5.0);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(wrap, &[c]);
                (b, c)
            },
            (108.0, 93.0),
            (90.0, 45.0),
        ),
        (
            "inflow_col_flexstart_col_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column).align_items(AlignItems::FlexStart);
                tx.edit::<Layout>(b).position(Position::Static);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "inflow_row_flexstart_col_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Row).align_items(AlignItems::FlexStart);
                tx.edit::<Layout>(b).position(Position::Static);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "absolute_col_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(b).position(Position::Absolute);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_col_box_min_width_160_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(b).min_width(px(160.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (160.0, 114.0),
            (152.0, 76.0),
        ),
        (
            "fixed_col_box_max_width_80_pct100_ar2",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(b).max_width(px(80.0));
                tx.edit::<Layout>(c).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (80.0, 74.0),
            (72.0, 36.0),
        ),
        (
            "fixed_col_cover_min_width_140",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).min_width(px(140.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                (b, c)
            },
            (148.0, 108.0),
            (140.0, 70.0),
        ),
        (
            "fixed_col_cover_border_box",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).box_sizing(BoxSizing::BorderBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                pad(tx, c, 6.0);
                tx.edit::<Visual>(c).border_width(2.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_col_pct_padding_top_50",
            |tx| {
                let (b, c) = fixed_col(tx);
                tx.edit::<Layout>(c).width(Length::percent(100.0)).padding_top(Length::percent(50.0)).flex_shrink(0.0);
                (b, c)
            },
            (108.0, 88.0),
            (100.0, 50.0),
        ),
        (
            "fixed_row_auto_h_pct100_ar2",
            |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            },
            (38.0, 108.0),
            (0.0, 0.0),
        ),
        (
            "fixed_row_auto_h_stretch_ar2",
            |tx| {
                let (b, sib, c) = (tx.create(), tx.create(), tx.create());
                tx.edit::<Layout>(b).position(Position::Fixed).inset_left(px(0.0)).inset_top(px(0.0)).flex_direction(FlexDirection::Row);
                pad(tx, b, 4.0);
                tx.edit::<Layout>(sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
                tx.edit::<Layout>(c).aspect_ratio(Some(2.0)).flex_shrink(0.0);
                tx.set_children(b, &[sib, c]);
                tx.set_children(NodeId::ROOT, &[b]);
                (b, c)
            },
            (38.0, 108.0),
            (0.0, 100.0),
        ),
    ];

    let mut failures = Vec::new();
    for &(name, build, exp_box, exp_cover) in cases {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let (b, cover) = build(&mut tx);
        tx.commit_into(&mut changes);

        let mut taffy = TaffyStoreLayout::new();
        taffy.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
        let tb = taffy.layout_of(b).expect("taffy box");
        let tc = taffy.layout_of(cover).expect("taffy cover");

        let mut yoga = YogaLayoutEngine::new().expect("yoga");
        yoga.sync_changes(&store, &changes);
        assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
        let yb = yoga.layout_of(b).expect("yoga box");
        let yc = yoga.layout_of(cover).expect("yoga cover");

        if ((tb.width, tb.height), (tc.width, tc.height)) != (exp_box, exp_cover) {
            failures.push(format!("taffy {name}: got (({}, {}), ({}, {})) expected ({exp_box:?}, {exp_cover:?})", tb.width, tb.height, tc.width, tc.height));
        }
        if ((yb.width, yb.height), (yc.width, yc.height)) != (exp_box, exp_cover) {
            failures.push(format!("yoga {name}: got (({}, {}), ({}, {})) expected ({exp_box:?}, {exp_cover:?})", yb.width, yb.height, yc.width, yc.height));
        }
    }
    assert!(failures.is_empty(), "parity mismatches:\n{}", failures.join("\n"));

    // Content-box `width: 100%; aspect-ratio: 2` settles the fit-content width (`108` / `116`)
    // identically on both engines (Taffy also matches Chrome's exact `content-box` ratio height
    // `66`; upstream Yoga applies `aspectRatio` to the border-box width `116 / 2 = 58`).
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (b, cover) = {
        let mut tx = store.tx();
        let (b, c) = fixed_col(&mut tx);
        tx.edit::<Layout>(c).box_sizing(BoxSizing::ContentBox).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        pad(&mut tx, c, 6.0);
        tx.edit::<Visual>(c).border_width(2.0);
        tx.commit_into(&mut changes);
        (b, c)
    };
    let mut taffy = TaffyStoreLayout::new();
    taffy.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    let (tb, tc) = (taffy.layout_of(b).expect("tb"), taffy.layout_of(cover).expect("tc"));
    assert_eq!(((tb.width, tb.height), (tc.width, tc.height)), ((108.0, 104.0), (116.0, 66.0)));
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    yoga.sync_changes(&store, &changes);
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    let (yb, yc) = (yoga.layout_of(b).expect("yb"), yoga.layout_of(cover).expect("yc"));
    assert_eq!((yb.width, yc.width), (108.0, 116.0));
}

#[test]
fn share_of_width_overlay_clamps_positioning_and_dynamic_mutations_match_on_taffy_and_yoga() {
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 402.0, height: 874.0, scale_factor: 1.0 };

    // 1. Auto-width menu overlay with `width: 100%; aspect-ratio: 2` child widens/narrows cleanly.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (anchor, menu, row, cover);
    {
        let mut tx = store.tx();
        (anchor, menu, row, cover) = (tx.create(), tx.create(), tx.create(), tx.create());
        tx.edit::<DebugId>(anchor).id("anchor");
        tx.edit::<Layout>(anchor)
            .position(Position::Absolute)
            .inset_left(px(20.0))
            .inset_top(px(100.0))
            .width(px(20.0))
            .height(px(44.0));
        tx.edit::<Layout>(menu)
            .flex_direction(FlexDirection::Column)
            .padding_top(px(4.0))
            .padding_right(px(4.0))
            .padding_bottom(px(4.0))
            .padding_left(px(4.0));
        tx.edit::<Overlay>(menu)
            .layer(OverlayLayer::Menu)
            .anchor_id("anchor")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(4.0)
            .viewport_padding_px(8.0)
            .options(
                OverlayFlags::OPEN | OverlayFlags::FLIP | OverlayFlags::SHIFT | OverlayFlags::AUTO_SIZE,
            );
        tx.edit::<Layout>(row).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(menu, &[row, cover]);
        tx.set_children(NodeId::ROOT, &[anchor, menu]);
        tx.commit_into(&mut changes);
    }
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    taffy.set_viewport(vp);
    yoga.set_viewport(vp);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    for (label, anchor_w, exp_m, exp_c) in [
        ("own_size", 20.0, (108.0, 88.0), (100.0, 50.0)),
        ("widened", 208.0, (208.0, 138.0), (200.0, 100.0)),
        ("narrowed_back", 20.0, (108.0, 88.0), (100.0, 50.0)),
    ] {
        let mut tx = store.tx();
        tx.edit::<Layout>(anchor).width(px(anchor_w));
        tx.commit_into(&mut changes);
        taffy.commit_frame(&store, &changes);
        yoga.commit_frame(&store, &changes);
        let tm = taffy.layout_of(menu).expect("taffy menu");
        let tc = taffy.layout_of(cover).expect("taffy cover");
        let ym = yoga.layout_of(menu).expect("yoga menu");
        let yc = yoga.layout_of(cover).expect("yoga cover");
        assert_eq!(((tm.width, tm.height), (tc.width, tc.height)), (exp_m, exp_c), "taffy {label}");
        assert_eq!(((ym.width, ym.height), (yc.width, yc.height)), (exp_m, exp_c), "yoga {label}");
        assert_eq!(yoga.open_overlays(), taffy.open_overlays(), "overlays {label}");
    }

    // 2. Bottom-right fixed box + dynamic sibling width mutations + cover removal + row symmetry.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (b, sib, cover, row_box, row_sib, row_cover);
    {
        let mut tx = store.tx();
        (b, sib, cover) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(b)
            .position(Position::Fixed)
            .inset_right(px(0.0))
            .inset_bottom(px(0.0))
            .flex_direction(FlexDirection::Column)
            .padding_top(px(4.0))
            .padding_right(px(4.0))
            .padding_bottom(px(4.0))
            .padding_left(px(4.0));
        tx.edit::<Layout>(sib).width(px(100.0)).height(px(30.0)).flex_shrink(0.0);
        tx.edit::<Layout>(cover).width(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(b, &[sib, cover]);

        (row_box, row_sib, row_cover) = (tx.create(), tx.create(), tx.create());
        tx.edit::<Layout>(row_box)
            .position(Position::Fixed)
            .inset_left(px(0.0))
            .inset_top(px(0.0))
            .height(px(108.0))
            .flex_direction(FlexDirection::Row)
            .padding_top(px(4.0))
            .padding_right(px(4.0))
            .padding_bottom(px(4.0))
            .padding_left(px(4.0));
        tx.edit::<Layout>(row_sib).width(px(30.0)).height(px(100.0)).flex_shrink(0.0);
        tx.edit::<Layout>(row_cover).height(Length::percent(100.0)).aspect_ratio(Some(2.0)).flex_shrink(0.0);
        tx.set_children(row_box, &[row_sib, row_cover]);
        tx.set_children(NodeId::ROOT, &[b, row_box]);
        tx.commit_into(&mut changes);
    }
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    for (sib_w, exp_b, exp_c) in [
        (100.0, (294.0, 786.0, 108.0, 88.0), (100.0, 50.0)),
        (200.0, (194.0, 736.0, 208.0, 138.0), (200.0, 100.0)),
        (60.0, (334.0, 806.0, 68.0, 68.0), (60.0, 30.0)),
    ] {
        let mut tx = store.tx();
        tx.edit::<Layout>(sib).width(px(sib_w));
        tx.commit_into(&mut changes);
        taffy.sync_changes(&store, &changes);
        yoga.sync_changes(&store, &changes);
        assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
        assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
        for (engine, br, cr, rr, rcr) in [
            (
                "taffy",
                taffy.layout_of(b).expect("b"),
                taffy.layout_of(cover).expect("c"),
                taffy.layout_of(row_box).expect("rb"),
                taffy.layout_of(row_cover).expect("rc"),
            ),
            (
                "yoga",
                yoga.layout_of(b).expect("b"),
                yoga.layout_of(cover).expect("c"),
                yoga.layout_of(row_box).expect("rb"),
                yoga.layout_of(row_cover).expect("rc"),
            ),
        ] {
            assert_eq!((br.x, br.y, br.width, br.height), exp_b, "{engine} sib_w={sib_w} box");
            assert_eq!((cr.width, cr.height), exp_c, "{engine} sib_w={sib_w} cover");
            assert_eq!((rr.width, rr.height), (238.0, 108.0), "{engine} def-h row");
            assert_eq!((rcr.width, rcr.height), (200.0, 100.0), "{engine} def-h row cover");
        }
    }

    // 3. Removing `cover` reverts `b` to sibling height cleanly and leaves clean frames idle.
    let mut tx = store.tx();
    tx.set_children(b, &[sib]);
    tx.remove(cover);
    tx.commit_into(&mut changes);
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    assert_eq!(taffy.layout_of(b), yoga.layout_of(b));
    let br = yoga.layout_of(b).expect("b");
    assert_eq!((br.x, br.y, br.width, br.height), (334.0, 836.0, 68.0, 38.0));
    assert!(!taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(!yoga.compute_layout(&store, NodeId::ROOT, vp));
}
