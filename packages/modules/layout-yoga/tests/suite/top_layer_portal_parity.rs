//! Taffy vs Yoga parity tests for Slice B Top-Layer Portal Reparenting.

use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, SizeConstraints, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    Display, FlexDirection, Layout, Overflow, Overlay, OverlayFlags, OverlayLayer, Position, Visual,
};
use crate::rect_parity::assert_rect_parity;
use crate::require::require_yoga_or_skip;

#[test]
fn yoga_matches_taffy_for_closed_open_nested_and_reopened_top_layer_overlays() {
    if !require_yoga_or_skip() {
        return;
    }

    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let (card, sib_a, ov, ov_child, nested, sib_b) = {
        let mut tx = store.tx();
        let card = tx.create();
        let sib_a = tx.create();
        let ov = tx.create();
        let ov_child = tx.create();
        let nested = tx.create();
        let sib_b = tx.create();

        tx.edit::<Layout>(card)
            .width(Length::points(120.0))
            .height(Length::points(100.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Visual>(card)
            .overflow_x(Overflow::Hidden)
            .overflow_y(Overflow::Hidden);
        tx.edit::<Layout>(sib_a)
            .width(Length::points(100.0))
            .height(Length::points(24.0));
        tx.edit::<Layout>(sib_b)
            .width(Length::points(100.0))
            .height(Length::points(24.0));

        tx.edit::<Layout>(ov)
            .position(Position::Static)
            .width(Length::percent(50.0))
            .height(Length::points(180.0));
        tx.edit::<Overlay>(ov)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE); // starts closed

        tx.edit::<Layout>(ov_child)
            .width(Length::percent(100.0))
            .height(Length::points(50.0));
        tx.edit::<Layout>(nested)
            .width(Length::percent(25.0))
            .height(Length::points(40.0));
        tx.edit::<Overlay>(nested)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::OPEN | OverlayFlags::LIGHT_DISMISS);

        tx.set_children(ov, &[ov_child, nested]);
        tx.set_children(card, &[sib_a, ov, sib_b]);
        tx.set_children(NodeId::ROOT, &[card]);
        tx.commit_into(&mut changes);
        (card, sib_a, ov, ov_child, nested, sib_b)
    };

    let nodes = [NodeId::ROOT, card, sib_a, ov, ov_child, nested, sib_b];
    let check_parity = |label: &str, t: &mut LaidOutScene<TaffyStoreLayout>, y: &mut LaidOutScene<YogaLayoutEngine>, store: &NodeStore| {
        for &id in &nodes {
            let tr = t.layout_of(id).expect("taffy rect");
            let yr = y.layout_of(id).expect("yoga rect");
            assert_rect_parity(label, id, tr, yr);
        }
        let sc = SizeConstraints::loose(800.0, f32::INFINITY);
        let tm = t.layout_engine_mut().measure_root(store, NodeId::ROOT, sc, false);
        let ym = y.layout_engine_mut().measure_root(store, NodeId::ROOT, sc, false);
        assert!(
            (tm.width - ym.width).abs() < 1.0 && (tm.height - ym.height).abs() < 1.0,
            "{label} measure_root mismatch: taffy={tm:?} yoga={ym:?}"
        );
    };

    // 1. Closed overlay
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("closed", &mut taffy, &mut yoga, &store);

    // 2. Open outer modal + nested popover
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!((yoga.layout_of(ov).expect("yoga ov").width - 400.0).abs() < 0.5);
    assert!((yoga.layout_of(nested).expect("yoga nested").width - 200.0).abs() < 0.5);
    check_parity("open+nested", &mut taffy, &mut yoga, &store);

    // 3. Hide card with Display::None
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).display(Display::None);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(yoga.open_overlays().is_empty());
    check_parity("hidden-ancestor", &mut taffy, &mut yoga, &store);

    // 4. Restore card + close + reopen outer overlay
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(card).display(Display::Flex);
        tx.edit::<Overlay>(ov).options(OverlayFlags::NONE);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("reclosed", &mut taffy, &mut yoga, &store);

    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(ov)
            .options(OverlayFlags::OPEN | OverlayFlags::BACKDROP_SCRIM);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check_parity("reopened", &mut taffy, &mut yoga, &store);
}

/// An open overlay card mounted inside a paragraph (under a link run) is a hoisted box in both
/// engines: Yoga creates nodes for it and its content even though its DOM parent is inline, and
/// its compiled paragraph sizes it like Taffy's.
#[test]
fn yoga_matches_taffy_for_open_overlay_inside_paragraph() {
    use nativeview_tables::tables::{Accessibility, AriaRole, TextContent, Typography};
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let (para, link, card, card_text) = {
        let mut tx = store.tx();
        let [p, link, label, card, card_text] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<Layout>(p).width(Length::points(320.0));
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<Typography>(link).font_size(20.0);
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<TextContent>(card_text).text("Quick doc");
        tx.commit_into(&mut changes);
        (p, link, card, card_text)
    };
    let check = |label: &str, t: &LaidOutScene<TaffyStoreLayout>, y: &LaidOutScene<YogaLayoutEngine>| {
        for id in [NodeId::ROOT, para, card, card_text] {
            let tr = t.layout_of(id).expect("taffy rect");
            let yr = y.layout_of(id).expect("yoga rect");
            assert_rect_parity(label, id, tr, yr);
        }
        let yr = y.layout_of(card_text).expect("yoga card text");
        assert!(yr.width > 0.0 && yr.height > 0.0, "{label}: {yr:?}");
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check("open", &taffy, &yoga);

    // The card inherits the link's typography through the inline run in both engines.
    let before = yoga.layout_of(card_text).expect("rect").height;
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(link).font_size(40.0);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check("link font-size", &taffy, &yoga);
    assert!(yoga.layout_of(card_text).expect("rect").height > before);
}

/// A card mounted under an rtl, 24pt link in a later frame, and an existing card reparented there
/// from another paragraph's run, inherit through the run in both engines: same rects, and their
/// paragraphs compile with the link's font size and direction.
#[test]
fn yoga_matches_taffy_for_overlay_mounted_or_reparented_under_inline_run() {
    use nativeview_abi::NV_BASE_DIR_RTL;
    use nativeview_store::Transaction;
    use nativeview_tables::tables::{Direction, TextContent, Typography};
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let card = |tx: &mut Transaction<'_>, text: &str| {
        let [card, card_text] = [(); 2].map(|_| tx.create());
        tx.set_children(card, &[card_text]);
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(200.0));
        tx.edit::<TextContent>(card_text).text(text);
        (card, card_text)
    };
    let (link, label, other, other_label, (b, b_text)) = {
        let mut tx = store.tx();
        let [p, link, label, p2, other, other_label] = [(); 6].map(|_| tx.create());
        let b = card(&mut tx, "Moved");
        tx.set_children(NodeId::ROOT, &[p, p2]);
        tx.set_children(p, &[link]);
        tx.set_children(link, &[label]);
        tx.set_children(p2, &[other]);
        tx.set_children(other, &[other_label, b.0]);
        for para in [p, p2] {
            tx.edit::<Layout>(para).width(Length::points(320.0));
        }
        tx.edit::<TextContent>(p).text("See ");
        tx.edit::<TextContent>(p2).text("And ");
        tx.edit::<Typography>(link).font_size(24.0);
        tx.edit::<Layout>(link).direction(Direction::Rtl);
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<Typography>(other).font_size(14.0);
        tx.edit::<TextContent>(other_label).text("Other");
        tx.commit_into(&mut changes);
        (link, label, other, other_label, b)
    };
    let check = |label: &str,
                 t: &LaidOutScene<TaffyStoreLayout>,
                 y: &LaidOutScene<YogaLayoutEngine>,
                 cards: &[(NodeId, NodeId, f32, bool)]| {
        for &(card, text, font_size, rtl) in cards {
            for id in [card, text] {
                let tr = t.layout_of(id).expect("taffy rect");
                let yr = y.layout_of(id).expect("yoga rect");
                assert_rect_parity(label, id, tr, yr);
            }
            let paras = y.paragraphs().expect("yoga paragraphs");
            let runs = paras.paragraph_runs_slice(text);
            assert!(!runs.is_empty() && runs.iter().all(|r| r.font_size == font_size), "{label}: {runs:?}");
            let dir = paras.paragraph_of(text).expect("span").base_direction;
            assert_eq!(dir == NV_BASE_DIR_RTL, rtl, "{label}: {text:?} base direction {dir}");
        }
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check("initial", &taffy, &yoga, &[(b, b_text, 14.0, false)]);

    let (a, a_text) = {
        let mut tx = store.tx();
        let a = card(&mut tx, "Mounted");
        tx.set_children(link, &[label, a.0]);
        tx.commit_into(&mut changes);
        a
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check("mounted", &taffy, &yoga, &[(a, a_text, 24.0, true), (b, b_text, 14.0, false)]);

    {
        let mut tx = store.tx();
        tx.set_children(other, &[other_label]);
        tx.set_children(link, &[label, a, b]);
        tx.commit_into(&mut changes);
    }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    check("reparented", &taffy, &yoga, &[(a, a_text, 24.0, true), (b, b_text, 24.0, true)]);
}
