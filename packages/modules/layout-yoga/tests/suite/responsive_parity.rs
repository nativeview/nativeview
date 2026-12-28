//! Taffy-vs-Yoga parity tests for `@media` and `@container` queries (`Responsive` rows,
//! `show_on`, `Display::None`, responsive typography, unnamed & named containers, nested
//! containers, parent-resize container updates, and uncontained fallbacks).

use nativeview_abi::Dimension;
use nativeview_engine::Viewport;
use nativeview_layout::{SizeConstraints, StoreLayoutEngine, TaffyStoreLayout};
use nativeview_layout_yoga::YogaLayoutEngine;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::StylePatchExt;
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::media::{MediaContrast, MediaContrastPref, MediaEnv, MediaQuery};
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    CalcExpr, CalcOp, CalcTable, ContainerType, Display, FlexDirection, Layout, Responsive,
    TextContent, Typography, calc_field,
};

use crate::rect_parity::assert_rect_parity;
use crate::require::require_yoga_or_skip;

fn assert_engines_parity(
    label: &str,
    store: &NodeStore,
    taffy: &mut TaffyStoreLayout,
    yoga: &mut YogaLayoutEngine,
    viewport: Viewport,
    nodes: &[NodeId],
) {
    taffy.compute_layout(store, NodeId::ROOT, viewport);
    yoga.compute_layout(store, NodeId::ROOT, viewport);
    for &id in nodes {
        let tr = taffy.layout_of(id);
        let yr = yoga.layout_of(id);
        assert!(tr.is_some(), "[{label}] missing taffy rect for node #{}", id.raw());
        assert!(yr.is_some(), "[{label}] missing yoga rect for node #{}", id.raw());
        if let (Some(tr), Some(yr)) = (tr, yr) {
            assert_rect_parity(label, id, tr, yr);
        }
    }
}

#[test]
fn media_breakpoints_display_none_features_and_typography_parity() {
    if !require_yoga_or_skip() {
        return;
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (stack, sidebar, card, heading) = {
        let mut tx = store.tx();
        let stack = tx.create();
        let sidebar = tx.create();
        let card = tx.create();
        let heading = tx.create();
        tx.set_children(NodeId::ROOT, &[stack]);
        tx.set_children(stack, &[sidebar, card]);
        tx.set_children(card, &[heading]);

        tx.edit::<Layout>(stack)
            .width(Length::percent(100.0))
            .flex_direction(FlexDirection::Column)
            .padding_left(Length::points(8.0))
            .padding_top(Length::points(8.0));
        tx.edit::<Layout>(sidebar)
            .width(Length::points(120.0))
            .height(Length::points(60.0));
        tx.edit::<Layout>(card)
            .width(Length::points(200.0))
            .padding_left(Length::points(10.0))
            .padding_top(Length::points(10.0));
        tx.edit::<TextContent>(heading).text("Responsive Headline");
        tx.edit::<Typography>(heading)
            .font_size(14.0)
            .line_height(Length::points(18.0));

        tx.with_temp_resources(|r| {
            // Switch Column -> Row at >= 640pt and increase padding on prefers-contrast: more.
            let stack_rules = StyleRules::new(vec![
                StyleRule::media(
                    MediaQuery::min_width(640),
                    RowPatch::new()
                        .flex_direction(FlexDirection::Row)
                        .padding_left(24.0),
                ),
                StyleRule::media(
                    MediaQuery::contrast(MediaContrast::More),
                    RowPatch::new().padding_top(20.0),
                ),
            ]);
            r.tx()
                .edit::<Responsive>(stack)
                .style_rules(Some(&stack_rules));

            // Sidebar hidden below 640pt via `show_on`.
            let (sw, se) = Responsive::pack_media_query(MediaQuery::min_width(640));
            r.tx()
                .edit::<Responsive>(sidebar)
                .show_on_widths(sw)
                .show_on_env(se);

            // Card grows wider on landscape and hides on dark + reduced-motion.
            let card_rules = StyleRules::new(vec![
                StyleRule::media(
                    MediaQuery::landscape(),
                    RowPatch::new().width(Dimension::Points(320.0)),
                ),
                StyleRule::media(
                    MediaQuery::dark().and_reduced_motion(true),
                    RowPatch::new().display(Display::None),
                ),
            ]);
            r.tx()
                .edit::<Responsive>(card)
                .style_rules(Some(&card_rules));

            // Responsive typography on heading at >= 640pt.
            let head_rules = StyleRules::new(vec![StyleRule::media(
                MediaQuery::min_width(640),
                RowPatch::new()
                    .font_size(28.0)
                    .line_height(Length::points(36.0)),
            )]);
            r.tx()
                .edit::<Responsive>(heading)
                .style_rules(Some(&head_rules));
        });

        tx.commit_into(&mut changes);
        (stack, sidebar, card, heading)
    };

    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);

    let nodes = [stack, sidebar, card, heading];

    // 1. Narrow portrait (400 x 800): sidebar hidden, stack is Column, heading 14/18.
    let narrow_vp = Viewport {
        width: 400.0,
        height: 800.0,
        scale_factor: 1.0,
    };
    assert_engines_parity("media-narrow", &store, &mut taffy, &mut yoga, narrow_vp, &nodes);
    assert_eq!(yoga.layout_of(sidebar).expect("sidebar").width, 0.0);
    let narrow_head_h = yoga.layout_of(heading).expect("heading").height;
    assert!(narrow_head_h > 0.0);

    // 2. Grow across 640pt into wide landscape (800 x 600): sidebar visible, Row, 28/36 heading.
    let wide_vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    assert_engines_parity("media-wide", &store, &mut taffy, &mut yoga, wide_vp, &nodes);
    assert_eq!(yoga.layout_of(sidebar).expect("sidebar").width, 120.0);
    assert_eq!(yoga.layout_of(card).expect("card").width, 320.0);
    let wide_head_h = yoga.layout_of(heading).expect("heading").height;
    assert!(
        wide_head_h > narrow_head_h,
        "responsive font-size/line-height should grow heading height ({narrow_head_h} -> {wide_head_h})"
    );

    // 3. Toggle prefers-contrast: more + dark_mode + reduced_motion.
    let env = MediaEnv {
        width_pt: 800.0,
        height_pt: 600.0,
        dark_mode: true,
        reduced_motion: true,
        contrast: MediaContrastPref::More,
        ..MediaEnv::default()
    };
    taffy.set_media_env(env);
    yoga.set_media_env(env);
    assert_engines_parity("media-dark-rm-contrast", &store, &mut taffy, &mut yoga, wide_vp, &nodes);
    assert_eq!(yoga.layout_of(card).expect("card").width, 0.0);
    assert_eq!(yoga.layout_of(sidebar).expect("sidebar").y, 20.0);

    // 4. Shrink back to narrow light mode: everything reverts cleanly.
    let reset_env = MediaEnv {
        width_pt: 400.0,
        height_pt: 800.0,
        ..MediaEnv::default()
    };
    taffy.set_media_env(reset_env);
    yoga.set_media_env(reset_env);
    assert_engines_parity("media-shrink-back", &store, &mut taffy, &mut yoga, narrow_vp, &nodes);
    assert_eq!(yoga.layout_of(sidebar).expect("sidebar").width, 0.0);
    assert_eq!(yoga.layout_of(card).expect("card").width, 200.0);
    assert_eq!(yoga.layout_of(heading).expect("heading").height, narrow_head_h);
}

#[test]
fn container_queries_unnamed_named_nested_resize_and_fallback_parity() {
    if !require_yoga_or_skip() {
        return;
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (shell, outer, inner, named_child, unnamed_child, cq_text, orphan) = {
        let mut tx = store.tx();
        let shell = tx.create();
        let outer = tx.create();
        let inner = tx.create();
        let named_child = tx.create();
        let unnamed_child = tx.create();
        let cq_text = tx.create();
        let orphan = tx.create();

        tx.set_children(NodeId::ROOT, &[shell, orphan]);
        tx.set_children(shell, &[outer]);
        tx.set_children(outer, &[inner, named_child]);
        tx.set_children(inner, &[unnamed_child, cq_text]);

        tx.edit::<Layout>(shell).width(Length::percent(100.0));
        // Outer named container ("panel"), width 100% of shell, padding 20px each side.
        tx.edit::<Layout>(outer)
            .width(Length::percent(100.0))
            .padding_left(Length::points(20.0))
            .padding_right(Length::points(20.0))
            .container_type(ContainerType::InlineSize);
        tx.edit::<Responsive>(outer).container_name("panel");

        // Inner unnamed container: 50% of outer content width.
        tx.edit::<Layout>(inner)
            .width(Length::percent(50.0))
            .height(Length::points(200.0))
            .container_type(ContainerType::Size);

        tx.edit::<Layout>(named_child)
            .width(Length::points(80.0))
            .height(Length::points(30.0));
        tx.edit::<Layout>(unnamed_child)
            .width(Length::points(60.0))
            .height(Length::points(24.0));
        tx.edit::<TextContent>(cq_text).text("Container Text");
        tx.edit::<Typography>(cq_text)
            .font_size(12.0)
            .line_height(Length::points(16.0));
        // Orphan lives directly under ROOT (no container ancestor at all).
        tx.edit::<Layout>(orphan)
            .width(Length::points(50.0))
            .height(Length::points(20.0));

        tx.with_temp_resources(|r| {
            // Queries named ancestor "panel" (>= 500pt content box -> width 220, height 50).
            let named_rules = StyleRules::new(vec![StyleRule::named_container(
                "panel",
                ContainerQuery::min_width(500),
                RowPatch::new()
                    .width(Dimension::Points(220.0))
                    .height(Dimension::Points(50.0)),
            )]);
            r.tx()
                .edit::<Responsive>(named_child)
                .style_rules(Some(&named_rules));

            // Queries nearest unnamed container (`inner`, >= 260pt width & >= 150pt height).
            let unnamed_rules = StyleRules::new(vec![StyleRule::container(
                ContainerQuery::min_width(260).and_min_height(150),
                RowPatch::new()
                    .width(Dimension::Points(180.0))
                    .height(Dimension::Points(48.0)),
            )]);
            r.tx()
                .edit::<Responsive>(unnamed_child)
                .style_rules(Some(&unnamed_rules));

            // Nested child querying OUTER named container ("panel") for typography!
            let cq_text_rules = StyleRules::new(vec![StyleRule::named_container(
                "panel",
                ContainerQuery::min_width(500),
                RowPatch::new()
                    .font_size(24.0)
                    .line_height(Length::points(32.0)),
            )]);
            r.tx()
                .edit::<Responsive>(cq_text)
                .style_rules(Some(&cq_text_rules));

            // Orphan queries nonexistent container -> must cleanly NOT match.
            let orphan_rules = StyleRules::new(vec![
                StyleRule::container(
                    ContainerQuery::min_width(10),
                    RowPatch::new().width(Dimension::Points(999.0)),
                ),
                StyleRule::named_container(
                    "missing",
                    ContainerQuery::min_width(10),
                    RowPatch::new().height(Dimension::Points(999.0)),
                ),
            ]);
            r.tx()
                .edit::<Responsive>(orphan)
                .style_rules(Some(&orphan_rules));
        });

        tx.commit_into(&mut changes);
        (shell, outer, inner, named_child, unnamed_child, cq_text, orphan)
    };

    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);

    let nodes = [shell, outer, inner, named_child, unnamed_child, cq_text, orphan];

    // 1. Wide viewport (640pt): outer content = 600pt (>= 500 matches "panel"),
    //    inner content = 300x200 (>= 260x150 matches unnamed).
    let wide_vp = Viewport {
        width: 640.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    assert_engines_parity("cq-wide", &store, &mut taffy, &mut yoga, wide_vp, &nodes);
    assert_eq!(yoga.layout_of(named_child).expect("named").width, 220.0);
    assert_eq!(yoga.layout_of(unnamed_child).expect("unnamed").width, 180.0);
    assert_eq!(yoga.layout_of(orphan).expect("orphan").width, 50.0);
    assert_eq!(yoga.layout_of(orphan).expect("orphan").height, 20.0);
    let wide_cq_text_h = yoga.layout_of(cq_text).expect("cq_text").height;

    // 2. Medium viewport (550pt): outer content = 510pt (>= 500 STILL matches "panel"),
    //    inner content = 255x200 (< 260, so unnamed reverts to 60x24!).
    let mid_vp = Viewport {
        width: 550.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    assert_engines_parity("cq-mid", &store, &mut taffy, &mut yoga, mid_vp, &nodes);
    assert_eq!(yoga.layout_of(named_child).expect("named").width, 220.0);
    assert_eq!(yoga.layout_of(unnamed_child).expect("unnamed").width, 60.0);

    // 3. Parent resize via store mutation (shell -> 400pt): outer content = 360pt (< 500),
    //    both named & unnamed revert, and cq_text font-size/line-height shrinks!
    let mut resize_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(shell).width(Length::points(400.0));
        tx.commit_into(&mut resize_changes);
    }
    taffy.sync_changes(&store, &resize_changes);
    yoga.sync_changes(&store, &resize_changes);
    assert_engines_parity("cq-parent-resized", &store, &mut taffy, &mut yoga, wide_vp, &nodes);
    assert_eq!(yoga.layout_of(named_child).expect("named").width, 80.0);
    assert_eq!(yoga.layout_of(unnamed_child).expect("unnamed").width, 60.0);
    let narrow_cq_text_h = yoga.layout_of(cq_text).expect("cq_text").height;
    assert!(
        narrow_cq_text_h < wide_cq_text_h,
        "named @container typography should shrink after parent resize ({wide_cq_text_h} -> {narrow_cq_text_h})"
    );
}

#[test]
fn hidden_container_ancestor_toggles_visible_frame2_parity() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (wrapper, container, child) = {
        let mut tx = store.tx();
        let wrapper = tx.create();
        let container = tx.create();
        let child = tx.create();
        tx.set_children(NodeId::ROOT, &[wrapper]);
        tx.set_children(wrapper, &[container]);
        tx.set_children(container, &[child]);
        tx.edit::<Layout>(wrapper)
            .display(Display::None)
            .width(Length::points(500.0));
        tx.edit::<Layout>(container)
            .width(Length::percent(100.0))
            .container_type(ContainerType::InlineSize);
        tx.edit::<Layout>(child)
            .width(Length::points(80.0))
            .height(Length::points(20.0));
        tx.with_temp_resources(|r| {
            let rules = StyleRules::new(vec![StyleRule::container(
                ContainerQuery::min_width(400),
                RowPatch::new()
                    .width(Dimension::Points(260.0))
                    .height(Dimension::Points(60.0)),
            )]);
            r.tx().edit::<Responsive>(child).style_rules(Some(&rules));
        });
        tx.commit_into(&mut changes);
        (wrapper, container, child)
    };
    let vp = Viewport { width: 600.0, height: 400.0, scale_factor: 1.0 };
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    let nodes = [wrapper, container, child];

    // Frame 1: hidden ancestor -> child hidden (0x0).
    assert_engines_parity("cq-hidden-f1", &store, &mut taffy, &mut yoga, vp, &nodes);
    assert_eq!(yoga.layout_of(child).expect("child").width, 0.0);

    // Frame 2: unhide wrapper -> container resolves to 500pt immediately, child becomes 260x60.
    let mut show_changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wrapper).display(Display::Flex);
        tx.commit_into(&mut show_changes);
    }
    taffy.sync_changes(&store, &show_changes);
    yoga.sync_changes(&store, &show_changes);
    assert_engines_parity("cq-visible-f2", &store, &mut taffy, &mut yoga, vp, &nodes);
    assert_eq!(yoga.layout_of(child).expect("child").width, 260.0);
    assert_eq!(yoga.layout_of(child).expect("child").height, 60.0);

    // Frame 3: re-hide wrapper & shrink to 300pt, then unhide on Frame 4 -> stale 500pt scope
    // must have been cleared when hidden so child stays 80x20.
    let mut hide_shrink = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wrapper)
            .display(Display::None)
            .width(Length::points(300.0));
        tx.commit_into(&mut hide_shrink);
    }
    taffy.sync_changes(&store, &hide_shrink);
    yoga.sync_changes(&store, &hide_shrink);
    assert_engines_parity("cq-rehide-f3", &store, &mut taffy, &mut yoga, vp, &nodes);

    let mut unhide_narrow = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(wrapper).display(Display::Flex);
        tx.commit_into(&mut unhide_narrow);
    }
    taffy.sync_changes(&store, &unhide_narrow);
    yoga.sync_changes(&store, &unhide_narrow);
    assert_engines_parity("cq-unhide-narrow-f4", &store, &mut taffy, &mut yoga, vp, &nodes);
    assert_eq!(yoga.layout_of(child).expect("child").width, 80.0);
}

#[test]
fn demoting_last_container_reverts_styles_and_typography_parity() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (container, child, label) = {
        let mut tx = store.tx();
        let container = tx.create();
        let child = tx.create();
        let label = tx.create();
        tx.set_children(NodeId::ROOT, &[container]);
        tx.set_children(container, &[child, label]);
        tx.edit::<Layout>(container)
            .width(Length::points(500.0))
            .container_type(ContainerType::InlineSize);
        tx.edit::<Layout>(child)
            .width(Length::points(70.0))
            .height(Length::points(20.0));
        tx.edit::<TextContent>(label).text("Container Heading");
        tx.edit::<Typography>(label)
            .font_size(12.0)
            .line_height(Length::points(16.0));
        tx.with_temp_resources(|r| {
            let box_rules = StyleRules::new(vec![StyleRule::container(
                ContainerQuery::min_width(400),
                RowPatch::new().width(Dimension::Points(240.0)),
            )]);
            r.tx().edit::<Responsive>(child).style_rules(Some(&box_rules));
            let text_rules = StyleRules::new(vec![StyleRule::container(
                ContainerQuery::min_width(400),
                RowPatch::new()
                    .font_size(26.0)
                    .line_height(Length::points(34.0)),
            )]);
            r.tx().edit::<Responsive>(label).style_rules(Some(&text_rules));
        });
        tx.commit_into(&mut changes);
        (container, child, label)
    };
    let vp = Viewport { width: 600.0, height: 400.0, scale_factor: 1.0 };
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);
    let nodes = [container, child, label];

    assert_engines_parity("cq-before-demote", &store, &mut taffy, &mut yoga, vp, &nodes);
    assert_eq!(yoga.layout_of(child).expect("child").width, 240.0);
    let matched_label_h = yoga.layout_of(label).expect("label").height;

    // Demote the sole container back to `ContainerType::Normal`.
    let mut demote = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(container).container_type(ContainerType::Normal);
        tx.commit_into(&mut demote);
    }
    taffy.sync_changes(&store, &demote);
    yoga.sync_changes(&store, &demote);
    assert_engines_parity("cq-after-demote", &store, &mut taffy, &mut yoga, vp, &nodes);
    assert_eq!(yoga.layout_of(child).expect("child").width, 70.0);
    let reverted_label_h = yoga.layout_of(label).expect("label").height;
    assert!(
        reverted_label_h < matched_label_h,
        "paragraph typography must revert when last container is demoted ({matched_label_h} -> {reverted_label_h})"
    );
}

#[test]
fn measure_root_calc_units_and_recycled_paragraph_slot_parity() {
    if !require_yoga_or_skip() {
        return;
    }
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (container, calc_child, para) = {
        let mut tx = store.tx();
        let container = tx.create();
        let calc_child = tx.create();
        let para = tx.create();
        tx.set_children(NodeId::ROOT, &[container]);
        tx.set_children(container, &[calc_child, para]);
        tx.edit::<Layout>(container)
            .width(Length::points(400.0))
            .flex_direction(FlexDirection::Column)
            .container_type(ContainerType::InlineSize);
        // width = calc(50cqw + 20px) => 220px inside 400pt container!
        let expr = CalcExpr::new(vec![CalcOp::Cqw(50.0), CalcOp::Px(20.0), CalcOp::Add]);
        let mut table = CalcTable::new();
        table.set(calc_field::WIDTH, expr);
        tx.edit::<Layout>(calc_child)
            .width(Length::calc(calc_field::WIDTH))
            .height(Length::points(30.0));
        tx.edit::<TextContent>(para).text("Measure Me");
        tx.edit::<Typography>(para)
            .font_size(14.0)
            .line_height(Length::points(20.0));
        tx.with_temp_resources(|r| {
            r.tx().edit::<Layout>(calc_child).calc_exprs(Some(&table));
            // Responsive height on calc_child when container >= 350pt so measure_root must converge.
            let rules = StyleRules::new(vec![StyleRule::container(
                ContainerQuery::min_width(350),
                RowPatch::new().height(Dimension::Points(90.0)),
            )]);
            r.tx().edit::<Responsive>(calc_child).style_rules(Some(&rules));
            let para_rules = StyleRules::new(vec![StyleRule::media(
                MediaQuery::min_width(500),
                RowPatch::new()
                    .font_size(24.0)
                    .line_height(Length::points(32.0)),
            )]);
            r.tx().edit::<Responsive>(para).style_rules(Some(&para_rules));
        });
        tx.commit_into(&mut changes);
        (container, calc_child, para)
    };

    let vp = Viewport { width: 600.0, height: 400.0, scale_factor: 1.0 };
    let mut taffy = TaffyStoreLayout::new();
    let mut yoga = YogaLayoutEngine::new().expect("real RN Yoga");
    let env = MediaEnv { width_pt: 600.0, height_pt: 400.0, ..MediaEnv::default() };
    taffy.set_media_env(env);
    yoga.set_media_env(env);
    taffy.sync_changes(&store, &changes);
    yoga.sync_changes(&store, &changes);

    // Dry-run measure_root must evaluate @media and converge @container (height = 90 + 32 = 122).
    let constraints = SizeConstraints { min_w: 0.0, max_w: 600.0, min_h: 0.0, max_h: 600.0 };
    let tm = taffy.measure_root(&store, container, constraints, false);
    let ym = yoga.measure_root(&store, container, constraints, false);
    assert!(
        (tm.width - ym.width).abs() <= 1.0 && (tm.height - ym.height).abs() <= 1.0,
        "measure_root parity mismatch: taffy={tm:?} yoga={ym:?}"
    );
    assert_engines_parity("calc-cq", &store, &mut taffy, &mut yoga, vp, &[container, calc_child, para]);
    assert_eq!(yoga.layout_of(calc_child).expect("calc_child").width, 220.0);
    assert_eq!(yoga.layout_of(calc_child).expect("calc_child").height, 90.0);

    // Recycle `para`'s slot with a new paragraph that has a smaller responsive line-height.
    let mut recycle = ChangeSet::default();
    let para2 = {
        let mut tx = store.tx();
        tx.remove(para);
        let p2 = tx.create();
        tx.set_children(container, &[calc_child, p2]);
        tx.edit::<TextContent>(p2).text("Recycled");
        tx.edit::<Typography>(p2)
            .font_size(10.0)
            .line_height(Length::points(12.0));
        tx.with_temp_resources(|r| {
            let p2_rules = StyleRules::new(vec![StyleRule::media(
                MediaQuery::min_width(500),
                RowPatch::new()
                    .font_size(14.0)
                    .line_height(Length::points(18.0)),
            )]);
            r.tx().edit::<Responsive>(p2).style_rules(Some(&p2_rules));
        });
        tx.commit_into(&mut recycle);
        p2
    };
    taffy.sync_changes(&store, &recycle);
    yoga.sync_changes(&store, &recycle);
    assert_engines_parity("recycled-para", &store, &mut taffy, &mut yoga, vp, &[container, calc_child, para2]);
}
