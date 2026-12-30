//! Item-level scroll snap of a laid-out scene whose items are far below their container, as the pages of a
//! virtual list are ([INV:scroll-snap-conformance] holds the rules of the walk).

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, ResolvedSnapTarget, ScrollAxis, SnapItemIndex, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch, Transaction};
use nativeview_tables::StylePatchExt;
use nativeview_tables::media::MediaQuery;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Direction, Display, FlexDirection, Layout, Overflow, Position, Responsive, Scroll, ScrollAxes, ScrollSnapAlign,
    ScrollSnapAxis, ScrollSnapStop, ScrollSnapStrictness, Visual, register_core_tables,
};
use nativeview_test_support::measure_allocs;

const WIDTH: f32 = 390.0;
const PAGES: u32 = 4;

/// A list of pages: canvas, slot and wrapper are between the scroller and a page, and a page has a scroller of
/// its own. `edit` changes the page nodes.
fn pages(is_rtl: bool, edit: impl Fn(&mut Transaction<'_>, u32, NodeId)) -> (NodeStore, LaidOutScene<TaffyStoreLayout>, NodeId) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        let sized = |tx: &mut Transaction<'_>, id: NodeId, width: f32| {
            tx.edit::<Layout>(id).width(Length::points(width)).height(Length::points(600.0)).flex_shrink(0.0);
        };
        sized(&mut tx, NodeId::ROOT, WIDTH);
        let scroller = tx.create();
        sized(&mut tx, scroller, WIDTH);
        tx.edit::<Layout>(scroller)
            .flex_direction(FlexDirection::Row)
            .direction(if is_rtl { Direction::Rtl } else { Direction::Ltr });
        tx.edit::<Scroll>(scroller)
            .axes(ScrollAxes::Horizontal)
            .scroll_snap_axis(ScrollSnapAxis::X)
            .scroll_snap_strictness(ScrollSnapStrictness::Mandatory);
        let canvas = tx.create();
        sized(&mut tx, canvas, WIDTH * PAGES as f32);
        tx.edit::<Layout>(canvas).position(Position::Relative);
        let slots: Vec<NodeId> = (0..PAGES)
            .map(|at| {
                let [slot, wrapper, page, list, row] = [(); 5].map(|()| tx.create());
                for id in [slot, page, list, row] {
                    sized(&mut tx, id, WIDTH);
                }
                let start = Length::points(WIDTH * at as f32);
                let slot_layout = tx.edit::<Layout>(slot).position(Position::Absolute).inset_top(Length::points(0.0));
                if is_rtl { slot_layout.inset_right(start) } else { slot_layout.inset_left(start) };
                tx.edit::<Layout>(wrapper).display(Display::Contents);
                tx.edit::<Layout>(page).scroll_snap_align(ScrollSnapAlign::Start).scroll_snap_stop(ScrollSnapStop::Always);
                tx.edit::<Visual>(list).overflow_y(Overflow::Auto);
                tx.edit::<Layout>(row).scroll_snap_align(ScrollSnapAlign::Start);
                edit(&mut tx, at, page);
                tx.set_children(list, &[row]);
                tx.set_children(page, &[list]);
                tx.set_children(wrapper, &[page]);
                tx.set_children(slot, &[wrapper]);
                slot
            })
            .collect();
        tx.set_children(canvas, &slots);
        tx.set_children(scroller, &[canvas]);
        tx.set_children(NodeId::ROOT, &[scroller]);
        tx.commit_into(&mut changes);
        scroller
    };
    let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
    scene.set_viewport(Viewport { width: WIDTH, height: 600.0, scale_factor: 1.0 });
    scene.commit_frame(&store, &changes);
    (store, scene, scroller)
}

fn at(page: f32, index: u32) -> Option<ResolvedSnapTarget> {
    Some(ResolvedSnapTarget { offset: page * WIDTH, item_index: SnapItemIndex(index) })
}

#[test]
fn a_fling_goes_to_the_next_page_of_a_virtual_list_and_not_further() {
    for is_rtl in [false, true] {
        let (store, mut scene, scroller) = pages(is_rtl, |_, _, _| {});
        let sign = if is_rtl { -1.0 } else { 1.0 };
        let (found, stats) = measure_allocs(|| {
            let rest = |from: f32, to: f32| {
                let (from, to) = (sign * from * WIDTH, sign * to * WIDTH);
                scene.resolve_scroll_snap(&store, scroller, ScrollAxis::X, from, to, to - from)
            };
            [rest(0.2, 9.0), rest(0.0, 0.45), rest(0.0, 0.55), rest(2.9, -9.0)]
        });
        let expected = [at(sign, 1), at(0.0 * sign, 0), at(sign, 1), at(2.0 * sign, 2)];
        assert_eq!(found, expected, "rtl: {is_rtl}");
        assert_eq!(stats.allocs, 0, "the walk stays on the stack");
        scene.set_scroll_offset_clamped(&store, scroller, sign * 3.0 * WIDTH, 0.0);
        assert_eq!(scene.active_scroll_snap_index(&store, scroller), Some(3), "rtl: {is_rtl}");
    }
}

/// What a page is like comes from the whole cascade, not only from its own row.
#[test]
fn rules_for_the_window_make_and_hide_items_far_below() {
    let rule = |patch: RowPatch| StyleRules::new(vec![StyleRule::media(MediaQuery::min_width(300), patch)]);
    let (store, scene, scroller) = pages(false, |tx, page, id| {
        let patch = match page {
            1 => RowPatch::new().display(Display::None),
            2 => RowPatch::new().scroll_snap_stop(ScrollSnapStop::Normal),
            _ => return,
        };
        tx.edit::<Responsive>(id).style_rules(Some(&rule(patch)));
    });
    let rest = |from: f32, to: f32| scene.resolve_scroll_snap(&store, scroller, ScrollAxis::X, from * WIDTH, to * WIDTH, 1.0);
    assert_eq!(rest(0.0, 1.0), at(0.0, 0), "the hidden page is no item, and does not count");
    assert_eq!(rest(0.0, 9.0), at(3.0, 2), "a fling can pass the page that does not hold it");
}
