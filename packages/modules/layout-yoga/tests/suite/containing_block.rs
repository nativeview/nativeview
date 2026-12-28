//! CSS Positioning Level 3 & CSS Transforms Level 1 containing-block parity between
//! `TaffyStoreLayout` and `YogaLayoutEngine`.

use nativeview_engine::Viewport;
use nativeview_layout::{StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaRole, FlexDirection, Layout, Position, Transform};

use crate::require::require_yoga_or_skip;

#[test]
fn absolute_containing_block_parity_static_relative_sticky_listitem_and_transform() {
    if !require_yoga_or_skip() {
        return;
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (
        static_parent,
        abs_in_static,
        rel_parent,
        abs_in_rel,
        sticky_parent,
        abs_in_sticky,
        li_parent,
        abs_in_li,
        tf_parent,
        abs_in_tf,
    ) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(30.0))
            .padding_left(Length::points(40.0));

        // 1. Static parent (NOT a containing block): absolute child resolves against viewport root (0, 0).
        let static_parent = tx.create();
        tx.edit::<Layout>(static_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_static = tx.create();
        tx.edit::<Layout>(abs_in_static)
            .position(Position::Absolute)
            .inset_top(Length::points(5.0))
            .inset_left(Length::points(7.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(static_parent, &[abs_in_static]);

        // 2. Relative parent (IS a containing block): absolute child resolves against rel_parent.
        let rel_parent = tx.create();
        tx.edit::<Layout>(rel_parent)
            .position(Position::Relative)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_rel = tx.create();
        tx.edit::<Layout>(abs_in_rel)
            .position(Position::Absolute)
            .inset_top(Length::points(5.0))
            .inset_left(Length::points(7.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(rel_parent, &[abs_in_rel]);

        // 3. Sticky parent (IS a containing block, insets ignored in layout flow).
        let sticky_parent = tx.create();
        tx.edit::<Layout>(sticky_parent)
            .position(Position::Sticky)
            .inset_top(Length::points(12.0))
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        let abs_in_sticky = tx.create();
        tx.edit::<Layout>(abs_in_sticky)
            .position(Position::Absolute)
            .inset_top(Length::points(4.0))
            .inset_left(Length::points(6.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(sticky_parent, &[abs_in_sticky]);

        // 4. Static ListItem (IS a containing block for outside ::marker).
        let li_parent = tx.create();
        tx.edit::<Layout>(li_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Accessibility>(li_parent)
            .role(Some(AriaRole::ListItem));
        let abs_in_li = tx.create();
        tx.edit::<Layout>(abs_in_li)
            .position(Position::Absolute)
            .inset_top(Length::points(2.0))
            .inset_left(Length::points(3.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(li_parent, &[abs_in_li]);

        // 5. Static box with non-identity Transform (IS a containing block per CSS Transforms L1).
        let tf_parent = tx.create();
        tx.edit::<Layout>(tf_parent)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Transform>(tf_parent).translate_x(4.0);
        let abs_in_tf = tx.create();
        tx.edit::<Layout>(abs_in_tf)
            .position(Position::Absolute)
            .inset_top(Length::points(6.0))
            .inset_left(Length::points(9.0))
            .width(Length::points(10.0))
            .height(Length::points(8.0));
        tx.set_children(tf_parent, &[abs_in_tf]);

        tx.set_children(
            NodeId::ROOT,
            &[static_parent, rel_parent, sticky_parent, li_parent, tf_parent],
        );
        tx.commit_into(&mut changes);
        (
            static_parent,
            abs_in_static,
            rel_parent,
            abs_in_rel,
            sticky_parent,
            abs_in_sticky,
            li_parent,
            abs_in_li,
            tf_parent,
            abs_in_tf,
        )
    };

    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);

    let vp = Viewport {
        width: 400.0,
        height: 300.0,
        scale_factor: 1.0,
    };
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));

    for (label, id) in [
        ("static_parent", static_parent),
        ("abs_in_static", abs_in_static),
        ("rel_parent", rel_parent),
        ("abs_in_rel", abs_in_rel),
        ("sticky_parent", sticky_parent),
        ("abs_in_sticky", abs_in_sticky),
        ("li_parent", li_parent),
        ("abs_in_li", abs_in_li),
        ("tf_parent", tf_parent),
        ("abs_in_tf", abs_in_tf),
    ] {
        let tr = taffy.layout_of(id).expect("taffy rect");
        let yr = yoga.layout_of(id).expect("yoga rect");
        assert!(
            (tr.x - yr.x).abs() <= 0.5
                && (tr.y - yr.y).abs() <= 0.5
                && (tr.width - yr.width).abs() <= 0.5
                && (tr.height - yr.height).abs() <= 0.5,
            "{label} diverged: taffy={tr:?} yoga={yr:?}"
        );
    }

    assert_eq!(
        (
            yoga.layout_of(abs_in_static).unwrap().x,
            yoga.layout_of(abs_in_static).unwrap().y
        ),
        (7.0, 5.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_rel).unwrap().x,
            yoga.layout_of(abs_in_rel).unwrap().y
        ),
        (47.0, 75.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_sticky).unwrap().x,
            yoga.layout_of(abs_in_sticky).unwrap().y
        ),
        (46.0, 114.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_li).unwrap().x,
            yoga.layout_of(abs_in_li).unwrap().y
        ),
        (43.0, 152.0)
    );
    assert_eq!(
        (
            yoga.layout_of(abs_in_tf).unwrap().x,
            yoga.layout_of(abs_in_tf).unwrap().y
        ),
        (49.0, 196.0)
    );

    // Updating a non-identity Transform to another non-identity Transform must NOT dirty Yoga layout.
    let mut anim_delta = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Transform>(tf_parent).translate_x(12.0);
        tx.commit_into(&mut anim_delta);
    }
    yoga.sync_changes(&store, &anim_delta);
    assert!(
        !yoga.compute_layout(&store, NodeId::ROOT, vp),
        "non-identity -> non-identity Transform update must not dirty Yoga layout"
    );

    // Detaching the Transform drops the containing block and reflows abs_in_tf back to root.
    let mut detach_delta = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<Transform>(tf_parent);
        tx.commit_into(&mut detach_delta);
    }
    taffy.sync_changes(&store, &detach_delta);
    yoga.sync_changes(&store, &detach_delta);
    assert!(taffy.compute_layout(&store, NodeId::ROOT, vp));
    assert!(yoga.compute_layout(&store, NodeId::ROOT, vp));
    let tr_after = taffy.layout_of(abs_in_tf).unwrap();
    let yr_after = yoga.layout_of(abs_in_tf).unwrap();
    assert_eq!((tr_after.x, tr_after.y), (9.0, 6.0));
    assert_eq!((yr_after.x, yr_after.y), (9.0, 6.0));
}

/// A padded parent (300px with 20px left+right padding => 260px content box) containing a
/// 50%-wide paragraph (`130px`) with 10% horizontal padding (`26px` per side, `78px` content box)
/// must resolve the exact same inset across Taffy, Yoga, `text-overflow` ellipsis, and hit-test.
#[test]
fn padded_parent_percent_padding_taffy_yoga_overflow_and_hit_test_parity() {
    use nativeview_layout::LaidOutScene;
    use nativeview_tables::tables::{
        Display, Interaction, TextContent, TextOverflow, Typography,
    };
    if !require_yoga_or_skip() {
        return;
    }
    nativeview_tables::tables::register_core_tables();
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (parent, para, link, badge) = {
        let mut tx = store.tx();
        let [parent, para, link, badge, tail] = [(); 5].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[parent]);
        tx.set_children(parent, &[para]);
        tx.set_children(para, &[link, badge, tail]);
        tx.edit::<Layout>(parent)
            .width(Length::points(300.0))
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(20.0));
        tx.edit::<Layout>(para)
            .width(Length::percent(50.0))
            .padding_left(Length::percent(10.0))
            .padding_right(Length::percent(10.0));
        tx.edit::<Typography>(para)
            .font_size(14.0)
            .max_lines(core::num::NonZeroU16::new(1))
            .text_overflow(TextOverflow::Ellipsis);
        tx.edit::<TextContent>(para).text("");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<Interaction>(link).focusable(true);
        tx.edit::<TextContent>(link).text("Go");
        tx.edit::<Layout>(badge)
            .display(Display::InlineBlock)
            .width(Length::points(18.0))
            .height(Length::points(14.0));
        tx.edit::<TextContent>(tail).text(" trailing text forcing ellipsis clamp");
        tx.commit_into(&mut changes);
        (parent, para, link, badge)
    };

    let mut taffy = LaidOutScene::new(TaffyStoreLayout::new());
    taffy.set_viewport(vp);
    taffy.commit_frame(&store, &changes);
    let mut yoga = LaidOutScene::new(YogaLayoutEngine::new().expect("yoga"));
    yoga.set_viewport(vp);
    yoga.commit_frame(&store, &changes);

    // 260px parent content box -> 50% para = 130px; 10% of 260px = 26px left/right -> 78px content.
    for (label, id) in [("parent", parent), ("para", para), ("badge", badge)] {
        let tr = taffy.layout_of(id).expect("taffy rect");
        let yr = yoga.layout_of(id).expect("yoga rect");
        assert!(
            (tr.x - yr.x).abs() <= 1.0 && (tr.y - yr.y).abs() <= 1.0
                && (tr.width - yr.width).abs() <= 1.0 && (tr.height - yr.height).abs() <= 1.0,
            "{label} mismatch: taffy={tr:?} yoga={yr:?}",
        );
    }
    let tp = taffy.layout_of(para).expect("taffy para");
    assert!((tp.x - 20.0).abs() <= 0.5 && (tp.width - 130.0).abs() <= 0.5, "para={tp:?}");

    let t_insets = taffy.paragraph_content_insets(&store, para, tp.width);
    let y_insets = yoga.paragraph_content_insets(&store, para, tp.width);
    assert!((t_insets.0 - 26.0).abs() <= 0.5 && (t_insets.2 - 26.0).abs() <= 0.5, "taffy insets={t_insets:?}");
    assert!((y_insets.0 - 26.0).abs() <= 0.5 && (y_insets.2 - 26.0).abs() <= 0.5, "yoga insets={y_insets:?}");

    let t_ov = taffy.paragraphs().expect("tp").last_overflow_content_box(para).expect("t ov");
    let y_ov = yoga.paragraphs().expect("yp").last_overflow_content_box(para).expect("y ov");
    assert!((t_ov.0 - 26.0).abs() <= 0.5 && (t_ov.2 - 78.0).abs() <= 1.0, "taffy overflow={t_ov:?}");
    assert!((y_ov.0 - 26.0).abs() <= 0.5 && (y_ov.2 - 78.0).abs() <= 1.0, "yoga overflow={y_ov:?}");

    // Pointer inside left 26px padding (x = 20 + 18 = 38; > 13px self-width bug!) hits `para`, NOT `link`.
    // Pointer at content start (x = 20 + 26 + 4 = 50) hits `link` on BOTH engines.
    let mid_y = tp.y + tp.height * 0.5;
    assert_eq!(taffy.hit_test_painted(&store, 38.0, mid_y), Some(para), "taffy padding zone must hit para");
    assert_eq!(yoga.hit_test_painted(&store, 38.0, mid_y), Some(para), "yoga padding zone must hit para");
    assert_eq!(taffy.hit_test_painted(&store, 50.0, mid_y), Some(link), "taffy content start must hit link");
    assert_eq!(yoga.hit_test_painted(&store, 50.0, mid_y), Some(link), "yoga content start must hit link");
}

/// Bottom-only percentage padding (`padding-bottom: 10%`) AND a focused padded ancestor whose
/// `:focus` padding shrinks its content box must both resolve identically between Taffy and Yoga
/// across initial layout, parent resize, focus, and blur.
#[test]
fn bottom_only_percent_padding_and_focused_padded_ancestor_parity() {
    use nativeview_layout::LaidOutScene;
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Display, Interaction, Responsive, TextContent, Typography};
    if !require_yoga_or_skip() { return; }
    nativeview_tables::tables::register_core_tables();
    let vp = Viewport { width: 440.0, height: 320.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (bot_parent, bot_para, bot_sib, foc_parent, foc_para, foc_badge) = {
        let mut tx = store.tx();
        let [bp, bpara, bsib, fp, fpara, fbadge, ftxt] = [(); 7].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[bp, fp]);
        tx.set_children(bp, &[bpara, bsib]);
        tx.set_children(fp, &[fpara]);
        tx.set_children(fpara, &[fbadge, ftxt]);

        // (A) Bottom-only `padding-bottom: 10%` inside a padded parent (`300 - 40 = 260` => `26px`).
        tx.edit::<Layout>(bp)
            .width(Length::points(300.0))
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(20.0));
        tx.edit::<Layout>(bpara).padding_bottom(Length::percent(10.0));
        tx.edit::<Typography>(bpara).font_size(14.0);
        tx.edit::<TextContent>(bpara).text("Bottom pct");
        tx.edit::<Layout>(bsib).width(Length::points(80.0)).height(Length::points(20.0));

        // (B) Focused padded ancestor (`300px`, `:focus { pad_l/r: 30px }` => `240px` content box)
        //     containing a `width: 50%` paragraph with `10%` horizontal padding (`30px -> 24px`).
        tx.edit::<Layout>(fp).width(Length::points(300.0));
        tx.edit::<Interaction>(fp).focusable(true).tab_index(Some(0));
        let mut p = RowPatch::new();
        p.set(Layout::PADDING_LEFT, Length::points(30.0));
        p.set(Layout::PADDING_RIGHT, Length::points(30.0));
        let rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), p)]);
        tx.edit::<Responsive>(fp).style_rules(Some(&rules));
        tx.edit::<Layout>(fpara)
            .width(Length::percent(50.0))
            .padding_left(Length::percent(10.0))
            .padding_right(Length::percent(10.0));
        tx.edit::<Typography>(fpara).font_size(14.0);
        tx.edit::<TextContent>(fpara).text("");
        tx.edit::<Layout>(fbadge).display(Display::InlineBlock).width(Length::points(18.0)).height(Length::points(14.0));
        tx.edit::<TextContent>(ftxt).text(" child");
        tx.commit_into(&mut changes);
        (bp, bpara, bsib, fp, fpara, fbadge)
    };
    let (mut taffy, mut yoga) = (LaidOutScene::new(TaffyStoreLayout::new()), LaidOutScene::new(YogaLayoutEngine::new().expect("yoga")));
    taffy.set_viewport(vp);
    yoga.set_viewport(vp);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);

    let check = |tag: &str, t: &LaidOutScene<TaffyStoreLayout>, y: &LaidOutScene<YogaLayoutEngine>, ids: &[NodeId]| {
        for &id in ids {
            let (tr, yr) = (t.layout_of(id).expect("t"), y.layout_of(id).expect("y"));
            assert!(
                (tr.x - yr.x).abs() <= 1.0 && (tr.y - yr.y).abs() <= 1.0
                    && (tr.width - yr.width).abs() <= 1.0 && (tr.height - yr.height).abs() <= 1.0,
                "{tag} mismatch on {id:?}: taffy={tr:?} yoga={yr:?}",
            );
        }
    };
    check("initial", &taffy, &yoga, &[bot_para, bot_sib, foc_para, foc_badge]);
    let sib_y_300 = yoga.layout_of(bot_sib).expect("sib 300").y;

    // Resize `bot_parent` 300 -> 400 (`260 -> 360`, so `padding-bottom: 10%` grows by `+10px`).
    let mut resize = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(bot_parent).width(Length::points(400.0));
        tx.commit_into(&mut resize);
    }
    taffy.commit_frame(&store, &resize);
    yoga.commit_frame(&store, &resize);
    check("resized-bottom-pct", &taffy, &yoga, &[bot_para, bot_sib]);
    let sib_y_400 = yoga.layout_of(bot_sib).expect("sib 400").y;
    assert!((sib_y_400 - (sib_y_300 + 10.0)).abs() <= 1.5, "bottom 10% must grow +10px: {sib_y_300} -> {sib_y_400}");

    // Focus `foc_parent`: content box shrinks `300 -> 240`, so `foc_para` shrinks `150 -> 120`
    // and its 10% left padding changes `30 -> 24` (`foc_badge.x` moves `30 -> 30 + 24 = 54`).
    let _ = taffy.set_focus_in_store(&store, Some(foc_parent), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(foc_parent), FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    check("focused-parent", &taffy, &yoga, &[foc_parent, foc_para, foc_badge]);
    assert!((yoga.layout_of(foc_badge).expect("focused badge").x - 54.0).abs() <= 1.5);

    // Blur `foc_parent`: reverts cleanly (`foc_badge.x` back to `30.0`).
    let _ = taffy.set_focus_in_store(&store, None, FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, None, FocusModality::Keyboard);
    taffy.commit_frame(&store, &ChangeSet::default());
    yoga.commit_frame(&store, &ChangeSet::default());
    check("blurred-parent", &taffy, &yoga, &[foc_parent, foc_para, foc_badge]);
    assert!((yoga.layout_of(foc_badge).expect("blurred badge").x - 30.0).abs() <= 1.5);
}

#[test]
fn yoga_order_display_toggle_restores_contents_and_responsive_detach() {
    use nativeview_layout::LaidOutScene;
    use nativeview_store::RowPatch;
    use nativeview_tables::interaction::{FocusModality, InteractionState};
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{Display, FlexDirection, Interaction, Layout, Responsive};
    if !require_yoga_or_skip() {
        return;
    }
    nativeview_tables::tables::register_core_tables();
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (cont, _wrap, a, b) = {
        let mut tx = store.tx();
        let [cont, wrap, a, b] = [(); 4].map(|_| tx.create());
        tx.edit::<Layout>(cont).display(Display::Flex).flex_direction(FlexDirection::Row).width(Length::points(240.0));
        tx.edit::<Layout>(wrap).display(Display::Contents);
        tx.edit::<Layout>(a).width(Length::points(50.0)).height(Length::points(20.0)).order(2);
        tx.edit::<Interaction>(a).focusable(true).tab_index(Some(0));
        tx.edit::<Layout>(b).width(Length::points(50.0)).height(Length::points(20.0)).order(-1);
        tx.set_children(wrap, &[a, b]);
        tx.set_children(cont, &[wrap]);
        tx.set_children(NodeId::ROOT, &[cont]);
        tx.commit_into(&mut changes);
        (cont, wrap, a, b)
    };
    let (mut taffy, mut yoga) = (LaidOutScene::new(TaffyStoreLayout::new()), LaidOutScene::new(YogaLayoutEngine::new().expect("yoga")));
    taffy.set_viewport(vp);
    yoga.set_viewport(vp);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(yoga.layout_of(b).unwrap().x < yoga.layout_of(a).unwrap().x, "Flex flattens contents & sorts by order");

    // Flex -> Block must restore `wrap`'s children (never orphan them!) and revert to vertical doc order.
    { let mut tx = store.tx(); tx.edit::<Layout>(cont).display(Display::Block); tx.commit_into(&mut changes); }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    let (ra, rb) = (yoga.layout_of(a).unwrap(), yoga.layout_of(b).unwrap());
    assert_eq!((ra.width, rb.width), (50.0, 50.0), "Flex -> Block must not orphan contents children");
    assert!(ra.x < rb.x || ra.y < rb.y, "Block must restore doc order: a={ra:?} b={rb:?}");
    assert_eq!(yoga.layout_of(a), taffy.layout_of(a), "Flex -> Block Taffy/Yoga parity for a");
    assert_eq!(yoga.layout_of(b), taffy.layout_of(b), "Flex -> Block Taffy/Yoga parity for b");

    // Block -> Flex + Responsive state-order attach & detach on `a`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(cont).display(Display::Flex);
        tx.edit::<Layout>(a).order(0);
        tx.edit::<Layout>(b).order(0);
        let mut patch = RowPatch::new();
        patch.set(Layout::ORDER, 5i32);
        let rules = StyleRules::new(vec![StyleRule::new(RulePredicate::state(InteractionState::FOCUS), patch)]);
        tx.edit::<Responsive>(a).style_rules(Some(&rules));
        tx.commit_into(&mut changes);
    }
    let _ = taffy.set_focus_in_store(&store, Some(a), FocusModality::Keyboard);
    let _ = yoga.set_focus_in_store(&store, Some(a), FocusModality::Keyboard);
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(yoga.layout_of(b).unwrap().x < yoga.layout_of(a).unwrap().x, "focused state order=5 puts a after b");

    // Detaching Responsive row while focused must re-sort back to document order (`a` before `b`).
    { let mut tx = store.tx(); tx.detach::<Responsive>(a); tx.commit_into(&mut changes); }
    taffy.commit_frame(&store, &changes);
    yoga.commit_frame(&store, &changes);
    assert!(yoga.layout_of(a).unwrap().x < yoga.layout_of(b).unwrap().x, "detaching Responsive must restore doc order");
}
