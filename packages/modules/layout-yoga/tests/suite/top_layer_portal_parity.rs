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


/// An open hoisted overlay card inside a clamped paragraph that also embeds inline widgets must
/// retain its visible rect during placeholder overflow reconciliation in both Taffy and Yoga.
#[test]
fn clamped_placeholder_paragraph_preserves_hoisted_inline_overlay_rect() {
    use nativeview_tables::tables::{TextContent, TextOverflow, Typography};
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

    let (para, badge, card, card_text) = {
        let mut tx = store.tx();
        let [p, t1, badge, card, card_text] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[t1, badge, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<Layout>(p).width(Length::points(110.0));
        tx.edit::<Typography>(p)
            .font_size(16.0)
            .max_lines(core::num::NonZeroU16::new(1))
            .text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(t1).text("Long introductory phrase before widget ");
        tx.edit::<Layout>(badge)
            .display(Display::InlineBlock)
            .width(Length::points(56.0))
            .height(Length::points(20.0));
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.edit::<Layout>(card).width(Length::points(180.0)).height(Length::points(44.0));
        tx.edit::<TextContent>(card_text).text("Popover");
        tx.commit_into(&mut changes);
        (p, badge, card, card_text)
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);

    let (tc, yc) = (taffy.layout_of(card).expect("taffy card"), yoga.layout_of(card).expect("yoga card"));
    assert_rect_parity("hoisted-card-in-clamped-placeholder-para", card, tc, yc);
    assert!(tc.width >= 179.0 && tc.height >= 43.0, "hoisted overlay card must not be zeroed: {tc:?}");
    let (tt, yt) = (taffy.layout_of(card_text).expect("taffy text"), yoga.layout_of(card_text).expect("yoga text"));
    assert_rect_parity("hoisted-card-text-in-clamped-placeholder-para", card_text, tt, yt);
    assert!(tt.width > 0.0 && tt.height > 0.0, "overlay content must remain visible: {tt:?}");
    assert_eq!(taffy.layout_of(badge).unwrap_or_default().width, 0.0, "taffy badge clipped in {para:?}");
    assert_eq!(yoga.layout_of(badge).unwrap_or_default().width, 0.0, "yoga badge clipped in {para:?}");
}

/// A clamped centered outer paragraph whose surviving inline widget contains an unclamped nested
/// paragraph with a text-prefixed inline badge must translate the nested badge cleanly by the
/// outer widget delta without clobbering it back to raw Yoga `(0, 0)`.
#[test]
fn outer_ellipsis_preserves_nested_paragraph_badge_offset_parity() {
    use nativeview_tables::tables::{TextAlign, TextContent, TextOverflow, Typography};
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

    let (outer_w, nested_badge) = {
        let mut tx = store.tx();
        let [outer_p, outer_w, inner_p, prefix, inline_wrap, badge, tail] = [(); 7].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[outer_p]);
        tx.set_children(outer_p, &[outer_w, tail]);
        tx.set_children(outer_w, &[inner_p]);
        // Wrap the nested `InlineBlock` badge inside an inline styled span to verify translation
        // traverses inline wrappers via `for_each_box_child_rev`.
        tx.set_children(inline_wrap, &[badge]);
        tx.set_children(inner_p, &[prefix, inline_wrap]);
        tx.edit::<Layout>(outer_p).width(Length::points(220.0));
        tx.edit::<Typography>(outer_p)
            .font_size(16.0)
            .text_align(TextAlign::Center)
            .max_lines(core::num::NonZeroU16::new(1))
            .text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(outer_p).text("");
        tx.edit::<Layout>(outer_w).display(Display::InlineBlock).width(Length::points(90.0)).height(Length::points(24.0));
        tx.edit::<Layout>(inner_p).width(Length::points(90.0));
        tx.edit::<Typography>(inner_p).font_size(14.0);
        tx.edit::<TextContent>(inner_p).text("");
        tx.edit::<TextContent>(prefix).text("Key ");
        tx.edit::<Typography>(inline_wrap).font_weight(700);
        tx.edit::<Layout>(badge).display(Display::InlineBlock).width(Length::points(26.0)).height(Length::points(18.0));
        tx.edit::<TextContent>(tail).text(" very long trailing content that triggers outer ellipsis");
        tx.commit_into(&mut changes);
        (outer_w, badge)
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);

    let (tw, yw) = (taffy.layout_of(outer_w).expect("taffy outer"), yoga.layout_of(outer_w).expect("yoga outer"));
    let (tb, yb) = (taffy.layout_of(nested_badge).expect("taffy badge"), yoga.layout_of(nested_badge).expect("yoga badge"));
    assert_rect_parity("outer-widget-aligned", outer_w, tw, yw);
    assert_rect_parity("nested-badge-after-outer-ellipsis", nested_badge, tb, yb);
    assert!(yb.x > yw.x + 10.0, "nested span-wrapped badge must preserve 'Key ' prefix offset: outer={yw:?} badge={yb:?}");
}

/// `:focus` state padding on a clamped centered paragraph must update Yoga's paragraph height,
/// keep surviving inline widgets contained inside the resolved padded box, and shift following
/// siblings cleanly through both focus AND blur transitions.
#[test]
fn yoga_focus_padding_clamped_centered_placeholder_matches_resolved_content_box() {
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        Interaction, Responsive, TextAlign, TextContent, TextOverflow, Typography,
    };
    if !require_yoga_or_skip() {
        return;
    }
    let vp = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);

    let (para, early_w, sibling) = {
        let mut tx = store.tx();
        let [para, early, mid, sibling] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(para).width(Length::points(180.0));
        tx.edit::<Interaction>(para).focusable(true).tab_index(Some(0));
        tx.edit::<Typography>(para)
            .font_size(16.0)
            .text_align(TextAlign::Center)
            .max_lines(core::num::NonZeroU16::new(1))
            .text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Layout>(early).display(Display::InlineBlock).width(Length::points(28.0)).height(Length::points(18.0));
        tx.edit::<TextContent>(mid).text(" very long trailing text forcing ellipsis ");
        let mut patch = RowPatch::new();
        patch.set(Layout::PADDING_LEFT, Length::points(30.0));
        patch.set(Layout::PADDING_RIGHT, Length::points(30.0));
        patch.set(Layout::PADDING_TOP, Length::points(12.0));
        patch.set(Layout::PADDING_BOTTOM, Length::points(16.0));
        let rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), patch)]);
        tx.edit::<Responsive>(para).style_rules(Some(&rules));
        tx.edit::<Layout>(sibling).width(Length::points(180.0)).height(Length::points(30.0));
        tx.set_children(para, &[early, mid]);
        tx.set_children(NodeId::ROOT, &[para, sibling]);
        tx.commit_into(&mut changes);
        (para, early, sibling)
    };
    // 1. Commit initial unfocused layout first.
    yoga.commit_frame(&store, &changes);
    let base_para = yoga.layout_of(para).expect("unfocused para");
    let base_widget = yoga.layout_of(early_w).expect("unfocused widget");
    let base_sib = yoga.layout_of(sibling).expect("unfocused sibling");
    assert!(base_widget.y >= base_para.y && base_widget.y + base_widget.height <= base_para.y + base_para.height + 0.5);

    // 2. Focus `para` and verify focus stays active, height grows by pad_top + pad_bottom (28px),
    //    widget stays contained inside the resolved padded box, and following sibling shifts down.
    let _ = yoga.set_focus_in_store(&store, Some(para), FocusModality::Keyboard);
    yoga.commit_frame(&store, &ChangeSet::default());
    assert_eq!(yoga.interaction_tracker().focused(), Some(para), "focus must remain active after commit_frame");
    let paras = yoga.paragraphs().expect("yoga paragraphs");
    let (pl, pt, cw) = paras.last_overflow_content_box(para).expect("resolved content box");
    assert!((pl - 30.0).abs() <= 0.5 && (pt - 12.0).abs() <= 0.5 && (cw - 120.0).abs() <= 1.0, "got ({pl}, {pt}, {cw})");
    let rp = yoga.layout_of(para).expect("focused para");
    let re = yoga.layout_of(early_w).expect("focused widget");
    let rs = yoga.layout_of(sibling).expect("focused sibling");
    assert!((rp.height - (base_para.height + 28.0)).abs() <= 1.5, "height must grow by 28px: base={base_para:?} focused={rp:?}");
    assert!((rs.y - (base_sib.y + (rp.height - base_para.height))).abs() <= 1.0, "sibling must shift down: base={base_sib:?} focused={rs:?}");
    assert!(re.x >= rp.x + 30.0 - 0.5 && re.x + re.width <= rp.x + rp.width - 30.0 + 0.5, "widget horizontally contained: {re:?}");
    assert!(re.y >= rp.y + 12.0 - 0.5 && re.y + re.height <= rp.y + rp.height - 16.0 + 0.5, "widget vertically contained: {re:?}");
    let painted_v = paras.paragraph_view(&store, para).expect("painted view");
    let mut places = Vec::new();
    let _ = nativeview_layout::heuristic_layout_paragraph_placeholders(&painted_v, Some(cw), &mut places);
    let expected = places.iter().find(|p| p.node_id == early_w).expect("painted placement");
    assert!(
        (re.x - (rp.x + pl + expected.x)).abs() <= 1.5 && (re.y - (rp.y + pt + expected.y)).abs() <= 1.5,
        "focused widget {re:?} must match resolved content box origin ({}, {}) + ({}, {})",
        rp.x + pl, rp.y + pt, expected.x, expected.y,
    );

    // 3. Blur `para` and verify height, widget containment, and sibling position revert cleanly.
    let _ = yoga.set_focus_in_store(&store, None, FocusModality::Keyboard);
    yoga.commit_frame(&store, &ChangeSet::default());
    assert_eq!(yoga.interaction_tracker().focused(), None, "blur must clear focus");
    let blur_para = yoga.layout_of(para).expect("blurred para");
    let blur_widget = yoga.layout_of(early_w).expect("blurred widget");
    let blur_sib = yoga.layout_of(sibling).expect("blurred sibling");
    assert!((blur_para.height - base_para.height).abs() <= 1.0, "blurred height must revert: base={base_para:?} blur={blur_para:?}");
    assert!((blur_sib.y - base_sib.y).abs() <= 1.0, "blurred sibling must revert: base={base_sib:?} blur={blur_sib:?}");
    assert!((blur_widget.x - base_widget.x).abs() <= 1.5 && (blur_widget.y - base_widget.y).abs() <= 1.5, "blurred widget must revert: base={base_widget:?} blur={blur_widget:?}");

    // 4. After blur, an ordinary base `Layout::padding_top` edit must apply (not stale `state_insets`).
    let mut pad_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(para).padding_top(Length::points(20.0));
        tx.commit_into(&mut pad_changes);
    }
    yoga.commit_frame(&store, &pad_changes);
    let (ep, ew, es) = (yoga.layout_of(para).expect("ep"), yoga.layout_of(early_w).expect("ew"), yoga.layout_of(sibling).expect("es"));
    assert!((ep.height - (base_para.height + 20.0)).abs() <= 1.5 && (ew.y - (base_widget.y + 20.0)).abs() <= 1.5 && (es.y - (base_sib.y + 20.0)).abs() <= 1.5);

    // 5. Focused `Taffy -> Yoga` `swap_layout_engine` with an empty `ChangeSet` must resolve
    //    active `:focus` padding on initial seeding (height, widget containment, sibling position).
    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    taffy.commit_frame(&store, &ChangeSet::default());
    let _ = taffy.set_focus_in_store(&store, Some(para), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    let (tp, tw, ts) = (taffy.layout_of(para).expect("tp"), taffy.layout_of(early_w).expect("tw"), taffy.layout_of(sibling).expect("ts"));
    let mut swapped = taffy.swap_layout_engine(YogaLayoutEngine::new().expect("yoga"));
    swapped.commit_frame(&store, &ChangeSet::default());
    assert_eq!(swapped.interaction_tracker().focused(), Some(para), "focus must survive swap_layout_engine");
    let (sp, sw, ss) = (swapped.layout_of(para).expect("sp"), swapped.layout_of(early_w).expect("sw"), swapped.layout_of(sibling).expect("ss"));
    assert_rect_parity("swap-focused-para", para, tp, sp);
    assert_rect_parity("swap-focused-widget", early_w, tw, sw);
    assert_rect_parity("swap-focused-sibling", sibling, ts, ss);
    assert!(sw.x >= sp.x + 30.0 - 0.5 && sw.y >= sp.y + 12.0 - 0.5 && sw.y + sw.height <= sp.y + sp.height - 16.0 + 0.5);
}

/// Resizing a focused `width: 50%` paragraph with percentage `:focus` padding must resolve
/// percentage padding against containing-block `parent_width` matching Taffy, and asymmetric
/// `BoxBorders` / `:focus { border-style: none }` / `:focus` `Visual::BOX_BORDERS` must match Taffy.
#[test]
fn yoga_focus_resize_percent_padding_and_asymmetric_borders_parity() {
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{
        BorderStyle, BoxBorders, Interaction, Responsive, TextContent, Typography, Visual,
    };
    if !require_yoga_or_skip() { return; }
    let vp200 = Viewport { width: 200.0, height: 300.0, scale_factor: 1.0 };
    let vp300 = Viewport { width: 300.0, height: 300.0, scale_factor: 1.0 };
    let (mut store, mut changes) = (NodeStore::new(), ChangeSet::default());
    let (mut taffy, mut yoga) = (LaidOutScene::new(TaffyStoreLayout::new()), LaidOutScene::new(YogaLayoutEngine::new().expect("yoga")));
    taffy.set_viewport(vp200);
    yoga.set_viewport(vp200);

    let (pct_para, pct_w, asym_para, asym_w, res_para, res_w) = {
        let mut tx = store.tx();
        let [pct_p, pct_w, pct_t, asym_p, asym_w, asym_t, res_p, res_w, res_t] = [(); 9].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[pct_p, asym_p, res_p]);
        tx.set_children(pct_p, &[pct_w, pct_t]);
        tx.set_children(asym_p, &[asym_w, asym_t]);
        tx.set_children(res_p, &[res_w, res_t]);

        // (A) `width: 50%` paragraph (`parent_width != self_width`) with `:focus` 10% horizontal padding.
        tx.edit::<Layout>(pct_p).width(Length::percent(50.0));
        tx.edit::<Interaction>(pct_p).focusable(true).tab_index(Some(0));
        tx.edit::<Typography>(pct_p).font_size(14.0);
        tx.edit::<TextContent>(pct_p).text("");
        tx.edit::<Layout>(pct_w).display(Display::InlineBlock).width(Length::points(24.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(pct_t).text(" pct");
        let mut pct_patch = RowPatch::new();
        pct_patch.set(Layout::PADDING_LEFT, Length::percent(10.0));
        pct_patch.set(Layout::PADDING_RIGHT, Length::percent(10.0));
        let pct_rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), pct_patch)]);
        tx.edit::<Responsive>(pct_p).style_rules(Some(&pct_rules));

        // (B) Asymmetric base `BoxBorders` `[Top=2, Right=14, Bottom=6, Left=8]` + `:focus { border-style: none }`.
        let base_bb = BoxBorders { side_width_mask: nativeview_tables::tables::BorderSideMask::ALL, widths: [2.0, 14.0, 6.0, 8.0], ..BoxBorders::EMPTY };
        tx.edit::<Layout>(asym_p).width(Length::points(180.0));
        tx.edit::<Interaction>(asym_p).focusable(true).tab_index(Some(0));
        tx.edit::<Visual>(asym_p).border_width(4.0).border_style(BorderStyle::Solid).box_borders(Some(&base_bb));
        tx.edit::<Typography>(asym_p).font_size(14.0);
        tx.edit::<TextContent>(asym_p).text("");
        tx.edit::<Layout>(asym_w).display(Display::InlineBlock).width(Length::points(24.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(asym_t).text(" asym");
        let mut none_patch = RowPatch::new();
        none_patch.set(Visual::BORDER_STYLE, BorderStyle::None);
        let asym_rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), none_patch)]);
        tx.edit::<Responsive>(asym_p).style_rules(Some(&asym_rules));

        // (C) `:focus` `Visual::BOX_BORDERS` resource override (`[Top=10, Right=4, Bottom=12, Left=16]`).
        let focus_bb = BoxBorders { side_width_mask: nativeview_tables::tables::BorderSideMask::ALL, widths: [10.0, 4.0, 12.0, 16.0], ..BoxBorders::EMPTY };
        tx.edit::<Layout>(res_p).width(Length::points(180.0));
        tx.edit::<Interaction>(res_p).focusable(true).tab_index(Some(0));
        tx.edit::<Visual>(res_p).border_width(1.0).border_style(BorderStyle::Solid);
        tx.edit::<Typography>(res_p).font_size(14.0);
        tx.edit::<TextContent>(res_p).text("");
        tx.edit::<Layout>(res_w).display(Display::InlineBlock).width(Length::points(24.0)).height(Length::points(16.0));
        tx.edit::<TextContent>(res_t).text(" res");
        tx.with_temp_resources(|scope| {
            let rid = scope.intern(&focus_bb);
            let mut bb_patch = RowPatch::new();
            bb_patch.set_res_id(Visual::BOX_BORDERS, rid);
            let res_rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), bb_patch)]);
            scope.tx().edit::<Responsive>(res_p).style_rules(Some(&res_rules));
        });
        tx.commit_into(&mut changes);
        (pct_p, pct_w, asym_p, asym_w, res_p, res_w)
    };
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    for (l, id) in [("unfocused-asym-p", asym_para), ("unfocused-asym-w", asym_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }

    // (A) Focus `pct_para` (`width: 50%` = 100px inside 200px parent => 10% pad = 20px), then resize to 300px (=> 30px).
    let _ = taffy.set_focus_in_store(&store, Some(pct_para), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(pct_para), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (l, id) in [("focused-pct200-p", pct_para), ("focused-pct200-w", pct_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }
    assert!((yoga.layout_of(pct_w).expect("w200").x - 20.0).abs() <= 1.5, "10% of parent 200px must be 20px");
    taffy.set_viewport(vp300);
    yoga.set_viewport(vp300);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (l, id) in [("focused-pct300-p", pct_para), ("focused-pct300-w", pct_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }
    assert!((yoga.layout_of(pct_w).expect("w300").x - 30.0).abs() <= 1.5, "10% of parent 300px must be 30px");

    // (B) Focus `asym_para` (`:focus { border-style: none }`) -> matches Taffy.
    let _ = taffy.set_focus_in_store(&store, Some(asym_para), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(asym_para), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (l, id) in [("focused-border-none-p", asym_para), ("focused-border-none-w", asym_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }
    assert!(yoga.layout_of(asym_w).expect("y").x <= 1.5, "border-style:none must drop left 8px border");

    // (C) Focus `res_para` (`:focus` `Visual::BOX_BORDERS`) -> matches Taffy, then blur -> reverts.
    let _ = taffy.set_focus_in_store(&store, Some(res_para), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(res_para), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (l, id) in [("focused-box-borders-p", res_para), ("focused-box-borders-w", res_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }
    assert!((yoga.layout_of(res_w).expect("y").x - 16.0).abs() <= 1.5, "focused BoxBorders left=16px must apply");
    let _ = taffy.set_focus_in_store(&store, None, FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, None, FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    for (l, id) in [("blurred-box-borders-p", res_para), ("blurred-box-borders-w", res_w)] {
        assert_rect_parity(l, id, taffy.layout_of(id).expect("t"), yoga.layout_of(id).expect("y"));
    }
}
