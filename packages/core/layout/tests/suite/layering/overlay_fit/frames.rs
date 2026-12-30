//! What a frame does to an overlay with limits: nothing as long as nothing has changed, and everything that has to follow
//! when it is laid out again, also in a frame that only scrolls.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use nativeview_engine::Viewport;
use nativeview_layout::{HeuristicTextMeasurer, TextMeasurer, TextStyle, paragraph_runs, paragraph_text_str};
use nativeview_store::{ChangeSet, Length, NodeId, Rgba, RowPatch};
use nativeview_tables::container::{AnchoredFallbackQuery, ContainerQuery};
use nativeview_tables::interaction::{FocusModality, InteractionState};
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AnchorPlacement, AnchorSizeMatch, ContainerType, DebugId, FlexDirection, Interaction, Layout, Overflow, Overlay,
    OverlayFlags, OverlayLayer, OverlayPlacement, Position, Responsive, Scroll, ScrollAxes, TextContent, TextOverflow,
    Transform, Typography, Visual,
};
use nativeview_tables::transform::Transform2D;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use super::{EDGE, GAP, Menu, PADDING, ROW, flags, px};

/// Puts the anchor of `ui` 40 below the top of a page of 1000 that scrolls in the window.
fn on_a_page(ui: &mut Menu) -> NodeId {
    let (anchor, menu) = (ui.anchor, ui.menu);
    let (window_width, window_height) = (ui.viewport.width, ui.viewport.height);
    let mut page = NodeId::NULL;
    ui.commit(|tx| {
        page = tx.create();
        let content = tx.create();
        tx.edit::<Layout>(page).flex_direction(FlexDirection::Column).width(px(window_width)).height(px(window_height));
        tx.edit::<Visual>(page).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(page).axes(ScrollAxes::Vertical);
        tx.edit::<Layout>(content).position(Position::Relative).height(px(1000.0)).flex_shrink(0.0);
        tx.set_children(content, &[anchor]);
        tx.set_children(page, &[content]);
        tx.set_children(NodeId::ROOT, &[page, menu]);
    });
    page
}

/// The nodes of which the boxes have changed, in the order in which they were made.
fn changed(ui: &Menu) -> Vec<NodeId> {
    let mut changed = ui.scene.changed_rects().expect("an exact list").to_vec();
    changed.sort_unstable_by_key(|id| id.index());
    changed
}

#[test]
fn the_contents_follow_a_page_that_scrolls_and_only_when_the_room_changes() {
    let mut ui = Menu::open((300.0, 300.0), [20.0, 200.0, 252.0, 36.0], (232.0, 4));
    let page = on_a_page(&mut ui);
    assert_eq!(ui.size(), (252.0, 128.0), "above the anchor");
    ui.check();
    for (offset, height, is_laid_out) in
        [(10.0, 128.0, false), (60.0, 128.0, false), (70.0, 122.0, true), (75.0, 127.0, true), (75.0, 127.0, false), (90.0, 128.0, true), (150.0, 128.0, false)]
    {
        ui.scene.set_scroll_offset_clamped(&ui.store, page, 0.0, offset);
        let frame = ui.idle_frame();
        assert_eq!(ui.size(), (252.0, height), "scrolled by {offset}");
        assert_eq!((frame.layout_ran, frame.scroll_only_anchor_update), (is_laid_out, is_laid_out), "scrolled by {offset}");
        let expected: &[NodeId] = if is_laid_out { &[ui.menu, ui.list] } else { &[] };
        assert_eq!(changed(&ui), expected, "scrolled by {offset}");
        ui.check();
    }
}

#[test]
fn a_host_that_scrolls_between_two_commits_is_told_what_has_moved() {
    let mut ui = Menu::open((300.0, 300.0), [20.0, 200.0, 252.0, 36.0], (232.0, 4));
    let page = on_a_page(&mut ui);
    let resized = vec![ui.menu, ui.list];
    let mut scroll = |offset: f32| {
        ui.scene.set_scroll_offset_clamped(&ui.store, page, 0.0, offset);
        ui.scene.clear_changed_rects();
        let is_laid_out = ui.scene.reconcile_overlays_with_transform(&ui.store, |_, base| base);
        (is_laid_out, changed(&ui))
    };
    assert_eq!(scroll(60.0), (false, vec![]));
    assert_eq!(scroll(70.0), (true, resized.clone()));
    assert_eq!(scroll(70.0), (false, vec![]));
    assert_eq!(scroll(90.0), (true, resized));
    assert_eq!(ui.size(), (252.0, 128.0));
    ui.check();
}

#[test]
fn a_list_at_its_end_stays_there_when_scrolling_the_page_makes_room() {
    let mut ui = Menu::open((300.0, 300.0), [20.0, 100.0, 252.0, 36.0], (232.0, 10));
    let page = on_a_page(&mut ui);
    ui.scene.set_scroll_offset_clamped(&ui.store, ui.list, 0.0, f32::MAX);
    ui.idle_frame();
    assert_eq!(ui.scene.scroll_offset(ui.list).1, ui.reach());
    let before = ui.reach();
    ui.scene.set_scroll_offset_clamped(&ui.store, page, 0.0, 50.0);
    ui.idle_frame();
    assert_eq!(ui.reach(), before - 50.0);
    assert_eq!(ui.scene.scroll_offset(ui.list).1, ui.reach());
    assert!(ui.scene.last_reconciled_scroll_nodes().contains(&ui.list), "the host hears of the new offset");
    ui.check();
}

#[test]
fn the_contents_follow_an_anchor_that_a_transform_widens() {
    let mut ui = Menu::open((402.0, 874.0), [20.0, 100.0, 200.0, 40.0], (232.0, 3));
    for (scale, width) in [(1.0, 232.0), (1.5, 300.0), (1.55, 310.0), (1.1, 232.0), (1.25, 250.0)] {
        // An animation, between two commits.
        let anchor = ui.anchor;
        let transform = Transform2D { scale_x: scale, ..Default::default() };
        ui.scene.clear_changed_rects();
        ui.scene.reconcile_overlays_with_transform(&ui.store, |id, base| if id == anchor { Some(transform) } else { base });
        assert_eq!(ui.size().0, width, "scaled by {scale}");
        assert_eq!(ui.in_menu(ui.rows[2])[2], width - 2.0 * PADDING, "scaled by {scale}");
        // A change of the app.
        ui.scene.reconcile_overlays_with_transform(&ui.store, |_, base| base);
        assert_eq!(ui.size().0, 232.0);
        ui.commit(|tx| {
            tx.edit::<Transform>(anchor).scale_x(scale);
        });
        assert_eq!(ui.size().0, width, "scaled by {scale}");
        ui.check();
        ui.commit(|tx| {
            tx.edit::<Transform>(anchor).scale_x(1.0);
        });
    }
}

/// Adds a menu beside row `row`, as wide as its anchor at least, with two rows of its own.
fn add_submenu(ui: &mut Menu, row: usize) -> (NodeId, NodeId) {
    let (rows, menu, list) = (ui.rows.clone(), ui.menu, ui.list);
    let (mut submenu, mut inner) = (NodeId::NULL, NodeId::NULL);
    ui.commit(|tx| {
        submenu = tx.create();
        inner = tx.create();
        tx.edit::<DebugId>(rows[row]).id("row");
        tx.edit::<Layout>(submenu).flex_direction(FlexDirection::Column);
        tx.edit::<Layout>(inner).height(px(70.0)).flex_shrink(0.0);
        tx.edit::<Overlay>(submenu)
            .layer(OverlayLayer::Menu)
            .anchor_id("row")
            .placement(OverlayPlacement::BottomStart)
            .offset_px(0.0)
            .viewport_padding_px(EDGE)
            .options(flags());
        tx.set_children(submenu, &[inner]);
        tx.set_children(menu, &[list, submenu]);
    });
    (submenu, inner)
}

#[test]
fn a_submenu_follows_a_row_of_a_menu_with_limits() {
    let mut ui = Menu::open((300.0, 200.0), [20.0, 40.0, 272.0, 36.0], (232.0, 10));
    let (submenu, inner) = add_submenu(&mut ui, 1);
    let row = ui.scene.visual_rect_of(&ui.store, ui.rows[1]).expect("the row");
    assert_eq!([row.x, row.y, row.width], [24.0, 80.0 + PADDING + ROW, 264.0]);
    assert_eq!(ui.painted(submenu), [24.0, row.y - 70.0, 264.0, 70.0], "as wide as the row, above it");
    ui.check();
    for width in [252.0, 200.0, 272.0] {
        ui.anchor_width(width);
        let row_width = width.max(232.0) - 2.0 * PADDING;
        assert_eq!(ui.painted(submenu)[2], row_width, "beside an anchor of {width}");
        assert_eq!(ui.in_menu(inner)[2], row_width, "beside an anchor of {width}");
        ui.check();
    }
    // The row moves with the list, and the submenu with it.
    let before = ui.painted(submenu)[1];
    ui.scene.set_scroll_offset_clamped(&ui.store, ui.list, 0.0, 10.0);
    ui.idle_frame();
    assert_eq!(ui.painted(submenu)[1], before - 10.0);
    ui.check();
    // More room for the menu, less for its submenu.
    ui.set_window(300.0, 420.0);
    ui.check();
    ui.set_window(300.0, 200.0);
    ui.check();
}

/// Counts how many texts are measured.
struct Counting(AtomicUsize);

impl TextMeasurer for Counting {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        self.0.fetch_add(1, Ordering::Relaxed);
        HeuristicTextMeasurer.measure(text, style, max_width)
    }
}

#[test]
fn a_menu_with_limits_is_not_laid_out_again_while_nothing_changes() {
    assert_counts_only_this_thread();
    let mut other = NodeId::NULL;
    // Wider than its contents and lower, with a text that wraps.
    let mut ui = Menu::open_with((300.0, 200.0), [20.0, 40.0, 252.0, 36.0], (232.0, 10), |tx, ui| {
        other = tx.create();
        tx.edit::<Layout>(other).position(Position::Absolute).width(px(10.0)).height(px(10.0));
        tx.edit::<Transform>(ui.anchor).translate_x(1.0);
        tx.edit::<Visual>(other).background(Rgba::rgb(255, 0, 0));
        let text = tx.create();
        tx.edit::<TextContent>(text).text("A text that is longer than one line of this menu, so that it has to wrap in it.");
        tx.edit::<Layout>(text).flex_shrink(0.0);
        tx.set_children(ui.menu, &[text, ui.list]);
        tx.set_children(NodeId::ROOT, &[ui.anchor, ui.menu, other]);
    });
    let measurer = Arc::new(Counting(AtomicUsize::new(0)));
    ui.scene.set_text_measurer(measurer.clone());
    ui.idle_frame();
    assert!(measurer.0.load(Ordering::Relaxed) > 0, "the text is measured with it");
    let page = ui.list;
    let mut changes = ChangeSet::default();
    for is_warm in [false, true] {
        measurer.0.store(0, Ordering::Relaxed);
        let ((), allocations) = count_allocs(|| {
            for step in 0..16u8 {
                // The rows scroll, the anchor moves sideways, and the app changes a colour.
                ui.scene.set_scroll_offset_clamped(&ui.store, page, 0.0, f32::from(step % 5) * 7.0);
                let mut tx = ui.store.tx();
                tx.edit::<Transform>(ui.anchor).translate_x(f32::from(1 + step % 3));
                tx.edit::<Visual>(other).background(Rgba::rgb(step, 0, 0));
                tx.commit_into(&mut changes);
                let frame = ui.scene.commit_frame(&ui.store, &changes);
                assert!(!frame.layout_ran, "step {step}");
                ui.scene.reconcile_overlays_with_transform(&ui.store, |_, base| base);
            }
        });
        assert_eq!(measurer.0.load(Ordering::Relaxed), 0, "no text is measured again");
        if is_warm {
            assert_eq!(allocations, 0, "a frame in which nothing is laid out allocates nothing");
        }
    }
    // Something else is laid out: the menu keeps its boxes.
    for width in [20.0, 30.0, 40.0] {
        let frame = ui.commit(|tx| {
            tx.edit::<Layout>(other).width(px(width));
        });
        assert!(frame.layout_ran);
        assert_eq!(ui.scene.changed_rects(), Some(&[other][..]));
    }
    assert_eq!(measurer.0.load(Ordering::Relaxed), 0, "no text is measured again");
}

#[test]
fn a_change_in_a_menu_with_limits_takes_one_pass() {
    let mut ui = Menu::open((300.0, 200.0), [20.0, 40.0, 252.0, 36.0], (232.0, 10));
    let (menu, rows) = (ui.menu, ui.rows.clone());
    let passes = |ui: &Menu| ui.scene.layout_engine().full_layout_count();
    let before = passes(&ui);
    ui.commit(|tx| {
        tx.edit::<Layout>(rows[0]).height(px(20.0));
    });
    assert_eq!(passes(&ui), before + 1);
    let changed = ui.scene.changed_rects().expect("an exact list");
    assert!(!changed.contains(&menu) && !changed.contains(&ui.list), "they stay as large as they were");
    ui.check();
}

/// A rule for boxes in a container of at least `width`.
fn from(width: u16, patch: RowPatch) -> StyleRules {
    StyleRules::new(vec![StyleRule::new(RulePredicate::container(ContainerQuery::min_width(width)), patch)])
}

/// A menu of 150 beside an anchor of 200. From a width of 240 on, its first row is 50 high, and its text 30.
fn with_rules() -> (Menu, NodeId) {
    let mut higher = RowPatch::new();
    higher.set(Layout::HEIGHT, px(50.0));
    higher.set(Visual::BACKGROUND, Rgba::rgb(1, 2, 3));
    let mut larger = RowPatch::new();
    larger.set(Typography::FONT_SIZE, 30.0f32);
    let mut text = NodeId::NULL;
    let mut ui = Menu::open_with((402.0, 874.0), [20.0, 100.0, 200.0, 36.0], (100.0, 2), |tx, ui| {
        text = tx.create();
        tx.edit::<TextContent>(text).text("Text");
        tx.edit::<Typography>(text).font_size(12.0);
        tx.edit::<Responsive>(text).style_rules(Some(&from(240, larger)));
        tx.edit::<Layout>(ui.menu).width(px(150.0)).container_type(ContainerType::InlineSize);
        tx.edit::<Responsive>(ui.rows[0]).style_rules(Some(&from(240, higher)));
        tx.set_children(ui.menu, &[ui.list, text]);
    });
    ui.scene.mark_published();
    (ui, text)
}

fn font_size(ui: &Menu, text: NodeId) -> f32 {
    let view = ui.scene.paragraphs().and_then(|p| p.paragraph_view(&ui.store, text)).expect("a text");
    paragraph_runs(&view)[0].font_size
}

#[test]
fn rules_for_the_width_of_the_menu_follow_it() {
    let (mut ui, text) = with_rules();
    assert_eq!((ui.in_menu(ui.rows[0])[3], font_size(&ui, text)), (30.0, 12.0));
    for (anchor, height, size) in [(260.0, 50.0, 30.0), (200.0, 30.0, 12.0), (260.0, 50.0, 30.0)] {
        let epoch = ui.scene.responsive_epoch();
        ui.anchor_width(anchor);
        assert_eq!(ui.in_menu(ui.rows[0])[3], height, "beside an anchor of {anchor}");
        assert_eq!(font_size(&ui, text), size, "beside an anchor of {anchor}");
        assert_eq!(ui.scene.unpublished_paragraphs(), [text], "the host draws it again");
        ui.scene.mark_published();
        let is_patched = ui.scene.style_cascade().patched(&ui.store, ui.rows[0], Visual::BACKGROUND).is_some();
        assert_eq!(is_patched, height == 50.0);
        assert_ne!(ui.scene.responsive_epoch(), epoch, "the host resolves the rules again");
        ui.check();
    }
}

/// An animation can widen an anchor and make it narrower again without a commit. The text has changed each time.
#[test]
fn a_text_that_a_rule_changes_between_two_commits_is_drawn_again_every_time() {
    let (mut ui, text) = with_rules();
    let anchor = ui.anchor;
    for (scale, size) in [(1.3, 30.0), (1.0, 12.0), (1.3, 30.0), (1.4, 30.0)] {
        let was = font_size(&ui, text);
        let transform = Transform2D { scale_x: scale, ..Default::default() };
        ui.scene.clear_changed_rects();
        let resolve = |id, base| if id == anchor { Some(transform) } else { base };
        assert!(ui.scene.reconcile_overlays_with_transform(&ui.store, resolve));
        assert_eq!(font_size(&ui, text), size, "scaled by {scale}");
        let told: &[NodeId] = if was == size { &[] } else { &[text] };
        assert_eq!(ui.scene.unpublished_paragraphs(), told, "scaled by {scale}");
        ui.scene.mark_published();
    }
}

#[test]
fn a_text_that_is_cut_is_cut_for_the_width_that_the_menu_gets() {
    let mut text = NodeId::NULL;
    let mut ui = Menu::open_with((402.0, 874.0), [20.0, 100.0, 60.0, 36.0], (108.0, 1), |tx, ui| {
        text = tx.create();
        tx.edit::<TextContent>(text).text("A name that is longer than the menu");
        tx.edit::<Typography>(text).max_lines(core::num::NonZeroU16::new(1)).text_overflow(TextOverflow::Ellipsis);
        tx.edit::<Layout>(ui.menu).width(px(108.0));
        tx.set_children(ui.menu, &[ui.list, text]);
    });
    let shown = |ui: &Menu| {
        let view = ui.scene.paragraphs().and_then(|p| p.paragraph_view(&ui.store, text)).expect("a text");
        paragraph_text_str(&view).to_owned()
    };
    let narrow = shown(&ui);
    assert!(narrow.ends_with('…'));
    ui.scene.mark_published();
    ui.anchor_width(200.0);
    let wide = shown(&ui);
    assert!(wide.ends_with('…') && wide.len() > narrow.len(), "{wide:?} after {narrow:?}");
    assert_eq!(ui.scene.unpublished_paragraphs(), [text], "the host draws it again");
    ui.scene.mark_published();
    ui.anchor_width(380.0);
    assert!(!shown(&ui).ends_with('…'));
    ui.anchor_width(60.0);
    assert_eq!(shown(&ui), narrow);
    ui.check();
}

#[test]
fn a_highlight_anchored_to_a_row_is_as_wide_as_the_row() {
    let mut highlight = NodeId::NULL;
    let mut ui = Menu::open_with((402.0, 874.0), [20.0, 100.0, 252.0, 36.0], (232.0, 3), |tx, ui| {
        highlight = tx.create();
        tx.edit::<Layout>(highlight).position(Position::Absolute);
        tx.edit::<Responsive>(highlight)
            .anchor_target("active")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Responsive>(ui.rows[1]).anchor_name("active");
        tx.set_children(ui.menu, &[ui.list, highlight]);
    });
    for width in [252.0, 100.0, 300.0] {
        ui.anchor_width(width);
        assert_eq!(ui.in_menu(highlight), ui.in_menu(ui.rows[1]), "beside an anchor of {width}");
        ui.check();
    }
}

#[test]
fn a_fixed_box_in_the_menu_stays_in_the_window() {
    let mut badge = NodeId::NULL;
    let mut ui = Menu::open_with((402.0, 874.0), [20.0, 100.0, 252.0, 36.0], (232.0, 3), |tx, ui| {
        badge = tx.create();
        tx.edit::<Layout>(badge)
            .position(Position::Fixed)
            .inset_right(px(0.0))
            .inset_bottom(px(0.0))
            .width(Length::percent(50.0))
            .height(px(10.0));
        tx.set_children(ui.menu, &[ui.list, badge]);
    });
    for width in [252.0, 100.0, 300.0] {
        ui.anchor_width(width);
        let rect = ui.scene.layout_of(badge).expect("the fixed box");
        assert_eq!([rect.x, rect.y, rect.width, rect.height], [201.0, 864.0, 201.0, 10.0]);
        ui.check();
    }
}

/// A node of which the box changes in the same commit as something that needs a second pass is in the list of that commit.
#[test]
fn a_second_pass_does_not_hide_what_the_first_one_has_changed() {
    let mut higher = RowPatch::new();
    higher.set(Layout::HEIGHT, px(60.0));
    let rules = StyleRules::new(vec![StyleRule::new(
        RulePredicate::container(ContainerQuery::anchored_fallback(AnchoredFallbackQuery::FlipBlock)),
        higher,
    )]);
    let mut other = NodeId::NULL;
    let mut ui = Menu::open_with((300.0, 400.0), [20.0, 100.0, 252.0, 36.0], (232.0, 3), |tx, ui| {
        other = tx.create();
        tx.edit::<Layout>(other).position(Position::Absolute).width(px(10.0)).height(px(10.0));
        tx.edit::<Responsive>(ui.rows[0]).style_rules(Some(&rules));
        tx.edit::<Interaction>(ui.rows[1]).focusable(true);
        tx.set_children(NodeId::ROOT, &[ui.anchor, ui.menu, other]);
    });
    let anchor = ui.anchor;
    // The menu flips above its anchor, which makes its first row higher.
    ui.commit(|tx| {
        tx.edit::<Layout>(anchor).inset_top(px(340.0)).width(px(260.0));
        tx.edit::<Layout>(other).width(px(20.0));
    });
    assert_eq!(ui.in_menu(ui.rows[0])[3], 60.0);
    let changed = ui.scene.changed_rects().expect("an exact list");
    for node in [anchor, other, ui.menu, ui.rows[0], ui.rows[1], ui.labels[2]] {
        assert_eq!(changed.iter().filter(|&&id| id == node).count(), 1, "{node:?} in {changed:?}");
    }
    let [_, y, _, height] = ui.painted(ui.menu);
    assert_eq!((height, y + height), (128.0, 340.0 - GAP));
    ui.check();
}

/// The focus can change boxes between two commits. What is anchored in the tree is beside its anchor then, too, although a pass
/// does not know how far a page has scrolled.
#[test]
fn a_badge_stays_at_its_anchor_when_something_else_gets_the_focus() {
    let mut ui = Menu::open((300.0, 300.0), [20.0, 200.0, 252.0, 36.0], (232.0, 1));
    let page = on_a_page(&mut ui);
    let (anchor, menu) = (ui.anchor, ui.menu);
    let (mut badge, mut field) = (NodeId::NULL, NodeId::NULL);
    let mut higher = RowPatch::new();
    higher.set(Layout::HEIGHT, px(40.0));
    ui.commit(|tx| {
        badge = tx.create();
        field = tx.create();
        tx.edit::<Layout>(badge).position(Position::Fixed).width(px(20.0)).height(px(10.0));
        tx.edit::<Responsive>(badge).anchor_target("badged").anchor_placement(AnchorPlacement::Bottom);
        tx.edit::<Responsive>(anchor).anchor_name("badged");
        tx.edit::<Layout>(field).position(Position::Absolute).height(px(20.0));
        tx.edit::<Interaction>(field).focusable(true);
        let rules = StyleRules::new(vec![StyleRule::state(InteractionState::FOCUS, higher)]);
        tx.edit::<Responsive>(field).style_rules(Some(&rules));
        tx.set_children(NodeId::ROOT, &[page, menu, badge, field]);
    });
    ui.scene.set_scroll_offset_clamped(&ui.store, page, 0.0, 50.0);
    ui.idle_frame();
    let y = |ui: &Menu, id| ui.scene.layout_of(id).expect("a box").y;
    assert_eq!(y(&ui, badge), 186.0);
    for (focused, height) in [(Some(field), 40.0), (None, 20.0)] {
        assert!(ui.scene.set_focus_in_store(&ui.store, focused, FocusModality::Keyboard).relayout);
        assert_eq!(ui.scene.layout_of(field).expect("the field").height, height);
        assert_eq!(y(&ui, badge), 186.0, "with the focus on {focused:?}");
        ui.check();
    }
}

#[test]
fn a_menu_that_loses_its_anchor_has_its_own_size() {
    let mut ui = Menu::open((300.0, 400.0), [20.0, 100.0, 252.0, 36.0], (232.0, 3));
    let (anchor, menu) = (ui.anchor, ui.menu);
    ui.commit(|tx| {
        tx.edit::<DebugId>(anchor).id("another");
    });
    assert_eq!(ui.size(), (232.0, 98.0));
    ui.check();
    ui.commit(|tx| {
        tx.edit::<DebugId>(anchor).id("anchor");
    });
    assert_eq!(ui.size(), (252.0, 98.0));
    ui.check();
    ui.commit(|tx| {
        tx.edit::<Overlay>(menu).options(OverlayFlags::OPEN);
    });
    assert_eq!(ui.size(), (232.0, 98.0), "without `AUTO_SIZE`");
    ui.check();
    let viewport = Viewport { width: 300.0, height: 120.0, scale_factor: 1.0 };
    ui.set_window(viewport.width, viewport.height);
    assert_eq!(ui.size(), (232.0, 98.0), "and without `SHIFT`");
    ui.check();
}
