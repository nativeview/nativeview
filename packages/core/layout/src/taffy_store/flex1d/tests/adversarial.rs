//! Targeted adversarial parity tests for `SIMPLE_FLEX_1D` vs pure Taffy 0.17.0:
//! freeze/unfreeze loops, fractional `sum_flex_grow`/`sum_flex_shrink < 1.0` with `gap > 0`,
//! wide 80×4 trees, percentage padding/margin/gap, `Display::Contents`, container-with-OOF toggle
//! to `Display::None`, `ContainerType::{Size, InlineSize}` + `@container` + boundary relayout,
//! `NaN`/negative style stress, and incremental dirty-frame + `ideal = false/true` `measure_root`.

use std::sync::Arc;

use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, RowPatch};
use nativeview_tables::container::ContainerQuery;
use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
use nativeview_tables::tables::{
    AlignItems, BoxSizing, ContainerType, Direction, Display, FlexDirection, JustifyContent,
    Layout, Position, Responsive, TextContent, Visual, core_realization_order,
};

use crate::{SizeConstraints, TaffyStoreLayout, TextMeasurer};

use super::{
    WrappingTextMeasurer, assert_engines_match, assert_measure_root_parity, assert_parity,
};

#[test]
fn adversarial_freeze_unfreeze_and_overflow_alignment_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    for (dir, vp_w, vp_h) in [
        (FlexDirection::Row, 500.0, 200.0),
        (FlexDirection::Row, 120.0, 200.0),
        (FlexDirection::Column, 200.0, 500.0),
        (FlexDirection::Column, 200.0, 120.0),
    ] {
        for justify in [
            JustifyContent::FlexStart,
            JustifyContent::Center,
            JustifyContent::FlexEnd,
            JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround,
            JustifyContent::SpaceEvenly,
        ] {
            for rtl in [false, true] {
                let mut store = NodeStore::new();
                store.set_realization_order(core_realization_order());
                let mut changes = ChangeSet::default();
                {
                    let mut tx = store.tx();
                    tx.edit::<Layout>(NodeId::ROOT)
                        .flex_direction(dir)
                        .justify_content(justify)
                        .column_gap(Length::points(12.0))
                        .row_gap(Length::points(12.0))
                        .padding_left(Length::points(10.0))
                        .padding_right(Length::points(14.0))
                        .padding_top(Length::points(8.0))
                        .padding_bottom(Length::points(6.0))
                        .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                    tx.edit::<Visual>(NodeId::ROOT).border_width(2.0);
                    let mut kids = Vec::new();
                    let specs = [
                        (40.0, 0.3, 0.2, Some(20.0), Some(90.0)),
                        (60.0, 0.4, 0.3, Some(50.0), Some(140.0)),
                        (80.0, 1.5, 2.0, Some(30.0), Some(200.0)),
                        (30.0, 2.0, 0.0, None, Some(65.0)),
                    ];
                    for (basis, grow, shrink, min_v, max_v) in specs {
                        let id = tx.create();
                        let mut l = tx.edit::<Layout>(id);
                        l = l
                            .flex_basis(Length::points(basis))
                            .flex_grow(grow)
                            .flex_shrink(shrink)
                            .margin_left(Length::points(4.0))
                            .margin_right(Length::points(6.0))
                            .padding_left(Length::points(5.0))
                            .padding_top(Length::points(3.0))
                            .box_sizing(BoxSizing::ContentBox);
                        if let Some(m) = min_v {
                            l = l.min_width(Length::points(m)).min_height(Length::points(m));
                        }
                        if let Some(m) = max_v {
                            let _ = l.max_width(Length::points(m)).max_height(Length::points(m));
                        }
                        tx.edit::<Visual>(id).border_width(1.0);
                        kids.push(id);
                    }
                    let hidden = tx.create();
                    tx.edit::<Layout>(hidden)
                        .display(Display::None)
                        .width(Length::points(500.0));
                    kids.push(hidden);
                    tx.set_children(NodeId::ROOT, &kids);
                    tx.commit_into(&mut changes);
                }
                let vp = Viewport {
                    width: vp_w,
                    height: vp_h,
                    scale_factor: 1.0,
                };
                assert_parity(
                    &store,
                    &changes,
                    vp,
                    true,
                    true,
                    Arc::clone(&measurer),
                    &format!("adversarial dir={dir:?} justify={justify:?} rtl={rtl} vp=({vp_w},{vp_h})"),
                );
            }
        }
    }
}

#[test]
fn fractional_sum_flex_grow_and_shrink_under_one_with_gap_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    // Growing: total basis 100 + 2*15 gap = 130 < 400; sum_flex_grow = 0.2 + 0.25 + 0.15 = 0.6 < 1.0
    // Shrinking: total basis 300 + 2*15 gap = 330 > 200; sum_flex_shrink = 0.15 + 0.25 + 0.2 = 0.6 < 1.0
    for (dir, vp_main, basis) in [
        (FlexDirection::Row, 400.0, 33.0),
        (FlexDirection::Row, 200.0, 100.0),
        (FlexDirection::Column, 400.0, 33.0),
        (FlexDirection::Column, 200.0, 100.0),
    ] {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT)
                .flex_direction(dir)
                .column_gap(Length::points(15.0))
                .row_gap(Length::points(15.0));
            let mut kids = Vec::new();
            for (g, s) in [(0.2, 0.15), (0.25, 0.25), (0.15, 0.2)] {
                let id = tx.create();
                tx.edit::<Layout>(id)
                    .flex_basis(Length::points(basis))
                    .flex_grow(g)
                    .flex_shrink(s)
                    .min_width(Length::points(0.0))
                    .min_height(Length::points(0.0));
                kids.push(id);
            }
            tx.set_children(NodeId::ROOT, &kids);
            tx.commit_into(&mut changes);
        }
        let vp = Viewport {
            width: if dir == FlexDirection::Row { vp_main } else { 200.0 },
            height: if dir == FlexDirection::Column { vp_main } else { 200.0 },
            scale_factor: 1.0,
        };
        assert_parity(
            &store,
            &changes,
            vp,
            true,
            true,
            Arc::clone(&measurer),
            &format!("fractional_lt1 dir={dir:?} main={vp_main} basis={basis}"),
        );
    }
}

#[test]
fn container_with_more_than_64_children_and_deep_nesting_matches_taffy() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(2.0));
        let mut rows = Vec::with_capacity(80);
        for _ in 0..80usize {
            let row = tx.create();
            tx.edit::<Layout>(row)
                .flex_direction(FlexDirection::Row)
                .column_gap(Length::points(4.0))
                .height(Length::points(24.0));
            let mut cells = Vec::with_capacity(4);
            for c in 0..4usize {
                let cell = tx.create();
                tx.edit::<Layout>(cell)
                    .flex_grow((c + 1) as f32)
                    .min_width(Length::points(20.0));
                if c == 3 {
                    tx.edit::<TextContent>(cell).text("Cell label text");
                }
                cells.push(cell);
            }
            tx.set_children(row, &cells);
            rows.push(row);
        }
        tx.set_children(NodeId::ROOT, &rows);
        tx.commit_into(&mut changes);
    }
    let vp = Viewport {
        width: 800.0,
        height: 600.0,
        scale_factor: 1.0,
    };
    assert_parity(&store, &changes, vp, true, true, measurer, "wide_80x4_tree");
}

#[test]
fn percentage_padding_margin_gap_and_sizing_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    for dir in [FlexDirection::Row, FlexDirection::Column] {
        for rtl in [false, true] {
            let mut store = NodeStore::new();
            store.set_realization_order(core_realization_order());
            let mut changes = ChangeSet::default();
            {
                let mut tx = store.tx();
                tx.edit::<Layout>(NodeId::ROOT)
                    .flex_direction(dir)
                    .padding_left(Length::percent(5.0))
                    .padding_right(Length::percent(5.0))
                    .padding_top(Length::percent(3.0))
                    .padding_bottom(Length::percent(3.0))
                    .column_gap(Length::percent(4.0))
                    .row_gap(Length::percent(4.0))
                    .direction(if rtl { Direction::Rtl } else { Direction::Ltr });
                let mut kids = Vec::new();
                for i in 0..4usize {
                    let id = tx.create();
                    tx.edit::<Layout>(id)
                        .width(Length::percent(20.0 + (i as f32) * 5.0))
                        .height(Length::percent(18.0 + (i as f32) * 4.0))
                        .padding_left(Length::percent(2.0))
                        .padding_right(Length::percent(3.0))
                        .margin_left(Length::percent(1.0))
                        .margin_right(Length::percent(2.0))
                        .box_sizing(if i % 2 == 0 {
                            BoxSizing::BorderBox
                        } else {
                            BoxSizing::ContentBox
                        });
                    tx.edit::<Visual>(id).border_width(2.0);
                    kids.push(id);
                }
                tx.set_children(NodeId::ROOT, &kids);
                tx.commit_into(&mut changes);
            }
            let vp = Viewport {
                width: 640.0,
                height: 480.0,
                scale_factor: 1.0,
            };
            assert_parity(
                &store,
                &changes,
                vp,
                true,
                true,
                Arc::clone(&measurer),
                &format!("pct_padding dir={dir:?} rtl={rtl}"),
            );
        }
    }
}

#[test]
fn display_contents_flattening_and_nested_oof_hide_toggle_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (contents_wrap, panel, fixed_toast, abs_badge) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(8.0));

        // Nested `display: contents` wrapper whose grandchildren flatten directly into ROOT.
        let contents_wrap = tx.create();
        tx.edit::<Layout>(contents_wrap).display(Display::Contents);
        let c1 = tx.create();
        tx.edit::<Layout>(c1)
            .flex_grow(1.0)
            .height(Length::points(40.0));
        let c2 = tx.create();
        tx.edit::<Layout>(c2)
            .width(Length::points(80.0))
            .height(Length::points(40.0));
        tx.set_children(contents_wrap, &[c1, c2]);

        // Container with nested descendants + hoisted `position: absolute` & `position: fixed`.
        let panel = tx.create();
        tx.edit::<Layout>(panel)
            .flex_direction(FlexDirection::Column)
            .position(Position::Relative)
            .width(Length::points(200.0))
            .height(Length::points(120.0));
        let inner = tx.create();
        tx.edit::<Layout>(inner)
            .flex_direction(FlexDirection::Row)
            .flex_grow(1.0);
        let leaf = tx.create();
        tx.edit::<TextContent>(leaf).text("Inside panel");
        let fixed_toast = tx.create();
        tx.edit::<Layout>(fixed_toast)
            .position(Position::Fixed)
            .inset_right(Length::points(12.0))
            .inset_bottom(Length::points(12.0))
            .width(Length::points(100.0))
            .height(Length::points(30.0));
        tx.set_children(inner, &[leaf, fixed_toast]);
        let abs_badge = tx.create();
        tx.edit::<Layout>(abs_badge)
            .position(Position::Absolute)
            .inset_top(Length::points(4.0))
            .inset_right(Length::points(4.0))
            .width(Length::points(16.0))
            .height(Length::points(16.0));
        tx.set_children(panel, &[inner, abs_badge]);

        tx.set_children(NodeId::ROOT, &[contents_wrap, panel]);
        tx.commit_into(&mut changes);
        (contents_wrap, panel, fixed_toast, abs_badge)
    };

    let vp = Viewport {
        width: 600.0,
        height: 400.0,
        scale_factor: 1.0,
    };
    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);

    let step = |store: &NodeStore,
                changes: &ChangeSet,
                fast: &mut TaffyStoreLayout,
                reference: &mut TaffyStoreLayout,
                label: &str| {
        fast.sync_changes(store, changes);
        reference.sync_changes(store, changes);
        assert_eq!(
            fast.compute_layout(store, NodeId::ROOT, vp),
            reference.compute_layout(store, NodeId::ROOT, vp)
        );
        assert!(fast.flex1d_hits > 0, "{label}: expected SIMPLE_FLEX_1D hit");
        assert_engines_match(store, fast, reference, false, label);
        assert_eq!(
            fast.hoisted.get(NodeId::ROOT.index()),
            reference.hoisted.get(NodeId::ROOT.index()),
            "{label}: root hoisted mismatch"
        );
        assert_eq!(
            fast.hoisted.get(panel.index()),
            reference.hoisted.get(panel.index()),
            "{label}: panel hoisted mismatch"
        );
    };

    step(&store, &changes, &mut fast, &mut reference, "visible_initial");
    assert_eq!(fast.hoisted.get(NodeId::ROOT.index()), &[fixed_toast]);
    assert_eq!(fast.hoisted.get(panel.index()), &[abs_badge]);

    // Toggle `panel` (which holds nested children + hoisted OOF boxes) to `Display::None`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(panel).display(Display::None);
        tx.commit_into(&mut changes);
    }
    step(&store, &changes, &mut fast, &mut reference, "panel_hidden");
    assert!(fast.hoisted.get(NodeId::ROOT.index()).is_empty());
    assert!(fast.hoisted.get(panel.index()).is_empty());

    // Restore `panel` and toggle `contents_wrap` to `Display::Flex`.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(panel).display(Display::Flex);
        tx.edit::<Layout>(contents_wrap).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    step(&store, &changes, &mut fast, &mut reference, "panel_restored");
    assert_eq!(fast.hoisted.get(NodeId::ROOT.index()), &[fixed_toast]);
}

#[test]
fn container_type_responsive_rules_and_boundary_relayout_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();

    let (size_box, inline_box, target_leaf, resp_child) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(10.0));

        let size_box = tx.create();
        tx.edit::<Layout>(size_box)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(320.0))
            .height(Length::points(80.0))
            .padding_left(Length::points(8.0))
            .padding_right(Length::points(8.0))
            .container_type(ContainerType::Size);
        let target_leaf = tx.create();
        tx.edit::<Layout>(target_leaf)
            .width(Length::points(40.0))
            .height(Length::points(24.0));
        let resp_child = tx.create();
        tx.edit::<Layout>(resp_child)
            .flex_grow(1.0)
            .height(Length::points(20.0));
        let mut wide_patch = RowPatch::new();
        wide_patch.set(Layout::HEIGHT, Length::points(50.0));
        let rules = StyleRules::new(vec![StyleRule::new(
            RulePredicate::container(ContainerQuery::min_width(250)),
            wide_patch,
        )]);
        tx.set_resource(resp_child, Responsive::STYLE_RULES, Some(&rules));
        tx.set_children(size_box, &[target_leaf, resp_child]);

        let inline_box = tx.create();
        tx.edit::<Layout>(inline_box)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(240.0))
            .container_type(ContainerType::InlineSize);
        let il_leaf = tx.create();
        tx.edit::<TextContent>(il_leaf).text("Inline size container leaf");
        tx.set_children(inline_box, &[il_leaf]);

        tx.set_children(NodeId::ROOT, &[size_box, inline_box]);
        tx.commit_into(&mut changes);
        (size_box, inline_box, target_leaf, resp_child)
    };

    let vp = Viewport {
        width: 500.0,
        height: 400.0,
        scale_factor: 1.0,
    };
    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);

    fast.sync_changes(&store, &changes);
    reference.sync_changes(&store, &changes);
    assert!(fast.compute_layout(&store, NodeId::ROOT, vp));
    assert!(reference.compute_layout(&store, NodeId::ROOT, vp));
    assert!(fast.flex1d_hits > 0);
    assert_engines_match(&store, &fast, &reference, false, "container_initial");
    assert_eq!(fast.layout_of(resp_child).unwrap().height, 50.0);

    // Edit `target_leaf` inside `ContainerType::Size` to exercise `boundary.rs` fast path.
    let hits_before = fast.flex1d_hits;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(target_leaf).width(Length::points(90.0));
        tx.commit_into(&mut changes);
    }
    fast.sync_changes(&store, &changes);
    reference.sync_changes(&store, &changes);
    assert!(fast.compute_layout(&store, NodeId::ROOT, vp));
    assert!(reference.compute_layout(&store, NodeId::ROOT, vp));
    assert!(
        fast.boundary_pass_count() > 0,
        "edit inside ContainerType::Size must use boundary pass"
    );
    assert!(
        fast.flex1d_hits > hits_before,
        "boundary pass must run SIMPLE_FLEX_1D on the dirty boundary container"
    );
    assert_engines_match(&store, &fast, &reference, false, "container_boundary_edit");
    assert_eq!(fast.resolved_container_env(resp_child), reference.resolved_container_env(resp_child));
    assert_eq!(fast.layout_of(inline_box), reference.layout_of(inline_box));
    assert_eq!(fast.layout_of(size_box), reference.layout_of(size_box));
}

#[test]
fn nan_and_negative_style_values_never_diverge_or_panic() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(-8.0));
        let neg_leaf = tx.create();
        tx.edit::<Layout>(neg_leaf)
            .width(Length::points(-20.0))
            .height(Length::points(-10.0))
            .flex_grow(-1.0)
            .flex_shrink(-2.0)
            .margin_left(Length::points(-12.0));
        tx.edit::<TextContent>(neg_leaf).text("Negative box");
        let nan_leaf = tx.create();
        tx.edit::<Layout>(nan_leaf)
            .width(Length::points(f32::NAN))
            .height(Length::points(20.0))
            .flex_grow(1.0);
        tx.edit::<TextContent>(nan_leaf).text("NaN width");
        let normal_leaf = tx.create();
        tx.edit::<Layout>(normal_leaf)
            .width(Length::points(60.0))
            .height(Length::points(30.0));
        tx.set_children(NodeId::ROOT, &[neg_leaf, nan_leaf, normal_leaf]);
        tx.commit_into(&mut changes);
    }
    let vp = Viewport {
        width: 300.0,
        height: 200.0,
        scale_factor: 1.0,
    };
    assert_parity(&store, &changes, vp, true, true, measurer, "nan_and_negative");
}

#[test]
fn incremental_dirty_frames_changed_rects_and_dry_run_parity() {
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    let (row, leaf_a, leaf_b, text_leaf) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .row_gap(Length::points(8.0))
            .padding_left(Length::points(12.0))
            .padding_top(Length::points(10.0));
        let row = tx.create();
        tx.edit::<Layout>(row)
            .flex_direction(FlexDirection::Row)
            .column_gap(Length::points(6.0))
            .align_items(AlignItems::Center);
        let leaf_a = tx.create();
        tx.edit::<Layout>(leaf_a)
            .flex_grow(1.0)
            .height(Length::points(30.0));
        let leaf_b = tx.create();
        tx.edit::<Layout>(leaf_b)
            .flex_grow(2.0)
            .min_width(Length::points(60.0))
            .height(Length::points(40.0));
        let text_leaf = tx.create();
        tx.edit::<TextContent>(text_leaf).text("Initial label");
        tx.set_children(row, &[leaf_a, leaf_b, text_leaf]);
        tx.set_children(NodeId::ROOT, &[row]);
        tx.commit_into(&mut changes);
        (row, leaf_a, leaf_b, text_leaf)
    };

    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);

    let vp = Viewport {
        width: 480.0,
        height: 320.0,
        scale_factor: 1.0,
    };
    let constraints = SizeConstraints {
        min_w: 0.0,
        min_h: 0.0,
        max_w: 400.0,
        max_h: f32::INFINITY,
    };
    let check_step = |store: &NodeStore,
                      changes: &ChangeSet,
                      fast: &mut TaffyStoreLayout,
                      reference: &mut TaffyStoreLayout,
                      step: &str| {
        let hits_before = fast.flex1d_hits;
        fast.sync_changes(store, changes);
        reference.sync_changes(store, changes);
        assert_eq!(
            fast.compute_layout(store, NodeId::ROOT, vp),
            reference.compute_layout(store, NodeId::ROOT, vp),
            "{step}: compute_layout ran mismatch"
        );
        assert!(fast.flex1d_hits > hits_before, "{step}: expected SIMPLE_FLEX_1D hit");
        assert_eq!(reference.flex1d_hits, 0);
        assert_eq!(
            fast.changed_rects(),
            reference.changed_rects(),
            "{step}: changed_rects mismatch"
        );
        assert_engines_match(store, fast, reference, false, step);
        assert_measure_root_parity(store, fast, reference, constraints, step);
    };

    check_step(&store, &changes, &mut fast, &mut reference, "frame0");

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(leaf_a).flex_grow(3.0);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "grow_edit");

    {
        let mut tx = store.tx();
        tx.edit::<TextContent>(text_leaf)
            .text("A much longer label that wraps inside the row");
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "text_edit");

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(row).direction(Direction::Rtl);
        tx.edit::<Layout>(leaf_b).display(Display::None);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "rtl_hidden");

    {
        let mut tx = store.tx();
        tx.edit::<Layout>(leaf_b).display(Display::Flex);
        tx.commit_into(&mut changes);
    }
    check_step(&store, &changes, &mut fast, &mut reference, "restore_leaf_b");
}

#[test]
fn flex_grow_zero_intrinsic_sizing_clamp_parity() {
    // Regression guard for Taffy 0.17.0 `determine_container_main_size` under intrinsic sizing
    // (`AvailableSpace::MinContent` / `MaxContent`): an item with `flex_grow == 0.0` clamps its
    // max main contribution to `clamping_basis` (its `flex_basis`, or `max(flex_basis, width)` in
    // row direction) instead of expanding to its unbounded content size.
    let measurer: Arc<dyn TextMeasurer> = Arc::new(WrappingTextMeasurer);
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let outer = tx.create();
        let inner_row = tx.create();
        let inner_col = tx.create();
        let row_item_fixed = tx.create();
        let row_item_grow = tx.create();
        let col_item_fixed = tx.create();
        let col_item_grow = tx.create();

        tx.set_children(NodeId::ROOT, &[outer]);
        tx.set_children(outer, &[inner_row, inner_col]);
        tx.set_children(inner_row, &[row_item_fixed, row_item_grow]);
        tx.set_children(inner_col, &[col_item_fixed, col_item_grow]);

        tx.edit::<Layout>(outer)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(400.0))
            .height(Length::points(300.0));

        // Row container with auto width so parent measures it under MinContent / MaxContent.
        tx.edit::<Layout>(inner_row)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .padding_left(Length::points(6.0))
            .padding_right(Length::points(4.0))
            .column_gap(Length::points(8.0));
        tx.edit::<Layout>(row_item_fixed)
            .display(Display::Flex)
            .flex_grow(0.0)
            .flex_shrink(1.0)
            .flex_basis(Length::points(40.0));
        tx.edit::<TextContent>(row_item_fixed)
            .text("Longer content exceeding 40px flex basis");
        tx.edit::<Layout>(row_item_grow)
            .display(Display::Flex)
            .flex_grow(1.0)
            .flex_shrink(1.0)
            .flex_basis(Length::points(40.0));
        tx.edit::<TextContent>(row_item_grow)
            .text("Growing item content exceeding 40px");

        // Column container with auto height measured intrinsically.
        tx.edit::<Layout>(inner_col)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .padding_top(Length::points(5.0))
            .padding_bottom(Length::points(7.0))
            .row_gap(Length::points(6.0));
        tx.edit::<Layout>(col_item_fixed)
            .display(Display::Flex)
            .flex_grow(0.0)
            .flex_shrink(0.0)
            .flex_basis(Length::points(24.0))
            .width(Length::points(80.0));
        tx.edit::<TextContent>(col_item_fixed)
            .text("Wrapped text line one two three four five six");
        tx.edit::<Layout>(col_item_grow)
            .display(Display::Flex)
            .flex_grow(1.0)
            .flex_basis(Length::points(24.0))
            .width(Length::points(80.0));
        tx.edit::<TextContent>(col_item_grow)
            .text("Wrapped text line one two three four five six");
        tx.commit_into(&mut changes);
    }

    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.set_text_measurer(Arc::clone(&measurer));
    reference.set_text_measurer(measurer);
    fast.sync_changes(&store, &changes);
    reference.sync_changes(&store, &changes);
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    fast.compute_layout(&store, NodeId::ROOT, vp);
    reference.compute_layout(&store, NodeId::ROOT, vp);
    assert!(fast.flex1d_hits > 0, "expected SIMPLE_FLEX_1D hit");
    assert_eq!(reference.flex1d_hits, 0);
    assert_engines_match(&store, &fast, &reference, false, "flex_grow_zero_intrinsic");
    assert_measure_root_parity(
        &store,
        &mut fast,
        &mut reference,
        SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 120.0, max_h: f32::INFINITY },
        "flex_grow_zero_intrinsic_narrow",
    );
    for (label, c) in [
        ("unbounded", SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: f32::INFINITY, max_h: f32::INFINITY }),
        ("bounded", SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 400.0, max_h: 300.0 }),
    ] {
        let mf = fast.measure_root(&store, NodeId::ROOT, c, false);
        let mr = reference.measure_root(&store, NodeId::ROOT, c, false);
        super::assert_surface_measure_parity(mf, mr, label);
    }
}

#[test]
fn compute_size_known_cross_clamp_parity() {
    // Regression guard for Taffy 0.17.0 `ComputeSize` short-circuit clamping a known cross size
    // against `min_size`, `max_size`, and `(padding + border).cross_sum(dir)`.
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let outer = tx.create();
        let clamped_max = tx.create();
        let clamped_pb = tx.create();
        let leaf_a = tx.create();
        let leaf_b = tx.create();

        tx.set_children(NodeId::ROOT, &[outer]);
        tx.set_children(outer, &[clamped_max, clamped_pb]);
        tx.set_children(clamped_max, &[leaf_a]);
        tx.set_children(clamped_pb, &[leaf_b]);

        tx.edit::<Layout>(outer)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::Stretch)
            .width(Length::points(300.0))
            .height(Length::points(240.0));

        // Parent stretches width to 300, while `clamped_max` has definite height & max_width < 300
        // plus asymmetric padding+border so ComputeSize short-circuit exercises cross clamping.
        tx.edit::<Layout>(clamped_max)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .height(Length::points(80.0))
            .max_width(Length::points(120.0))
            .padding_left(Length::points(13.333333))
            .padding_right(Length::points(17.666666));
        tx.edit::<Visual>(clamped_max).border_width(2.5);
        tx.edit::<Layout>(leaf_a)
            .display(Display::Flex)
            .width(Length::points(40.0))
            .height(Length::points(20.0));

        // Cross size floor: known cross is smaller than `(padding + border).cross_sum(dir)`.
        tx.edit::<Layout>(clamped_pb)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(200.0))
            .height(Length::points(10.0))
            .max_height(Length::points(12.0))
            .padding_top(Length::points(11.25))
            .padding_bottom(Length::points(14.75));
        tx.edit::<Visual>(clamped_pb).border_width(3.25);
        tx.edit::<Layout>(leaf_b)
            .display(Display::Flex)
            .width(Length::points(50.0))
            .height(Length::points(15.0));
        tx.commit_into(&mut changes);
    }

    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.sync_changes(&store, &changes);
    reference.sync_changes(&store, &changes);
    let vp = Viewport { width: 300.0, height: 240.0, scale_factor: 1.0 };
    fast.compute_layout(&store, NodeId::ROOT, vp);
    reference.compute_layout(&store, NodeId::ROOT, vp);
    assert!(fast.flex1d_hits > 0, "expected SIMPLE_FLEX_1D hit");
    assert_eq!(reference.flex1d_hits, 0);
    assert_engines_match(&store, &fast, &reference, false, "compute_size_known_cross_clamp");
    assert_measure_root_parity(
        &store,
        &mut fast,
        &mut reference,
        SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: 100.0, max_h: 40.0 },
        "compute_size_known_cross_clamp_small",
    );
    for (label, c) in [
        ("unbounded", SizeConstraints { min_w: 0.0, min_h: 0.0, max_w: f32::INFINITY, max_h: f32::INFINITY }),
        ("exact", SizeConstraints { min_w: 300.0, min_h: 240.0, max_w: 300.0, max_h: 240.0 }),
    ] {
        let mf = fast.measure_root(&store, NodeId::ROOT, c, false);
        let mr = reference.measure_root(&store, NodeId::ROOT, c, false);
        super::assert_surface_measure_parity(mf, mr, label);
    }
}

#[test]
fn min_max_sizing_keyword_bailout_matches_taffy_reference() {
    let mut store = NodeStore::new();
    store.set_realization_order(core_realization_order());
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        let outer = tx.create();
        let c_min = tx.create();
        let c_max_fit = tx.create();
        let c_item_kw = tx.create();
        let item_kw = tx.create();
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.set_children(outer, &[c_min, c_max_fit, c_item_kw]);
        tx.set_children(c_item_kw, &[item_kw]);

        tx.edit::<Layout>(outer)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Column)
            .align_items(AlignItems::FlexStart)
            .width(Length::points(400.0))
            .height(Length::points(300.0));

        // Container with `min_width: min-content` and `width: 10px` (must expand to child width!).
        let m1 = tx.create();
        let m2 = tx.create();
        tx.set_children(c_min, &[m1, m2]);
        tx.edit::<Layout>(c_min)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(10.0))
            .min_width(Length::MIN_CONTENT)
            .min_height(Length::MAX_CONTENT);
        tx.edit::<Layout>(m1).width(Length::points(40.0)).height(Length::points(25.0));
        tx.edit::<Layout>(m2).width(Length::points(55.0)).height(Length::points(35.0));

        // Container with `max_width: fit-content(70px)` and `width: 300px`.
        let f1 = tx.create();
        let f2 = tx.create();
        tx.set_children(c_max_fit, &[f1, f2]);
        tx.edit::<Layout>(c_max_fit)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .max_width(Length::fit_content(70.0));
        tx.edit::<Layout>(f1).width(Length::points(40.0)).height(Length::points(20.0));
        tx.edit::<Layout>(f2).width(Length::points(50.0)).height(Length::points(20.0));

        // Flex row whose item carries `max_width: fit-content` & `min_width: min-content`.
        let g1 = tx.create();
        let g2 = tx.create();
        tx.set_children(item_kw, &[g1, g2]);
        tx.edit::<Layout>(c_item_kw)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0));
        tx.edit::<Layout>(item_kw)
            .display(Display::Flex)
            .flex_direction(FlexDirection::Row)
            .flex_grow(1.0)
            .min_width(Length::MIN_CONTENT)
            .max_width(Length::FIT_CONTENT);
        tx.edit::<Layout>(g1).width(Length::points(45.0)).height(Length::points(18.0));
        tx.edit::<Layout>(g2).width(Length::points(35.0)).height(Length::points(18.0));

        tx.commit_into(&mut changes);
    }

    let mut fast = TaffyStoreLayout::new();
    let mut reference = TaffyStoreLayout::new();
    reference.force_taffy_flexbox = true;
    fast.sync_changes(&store, &changes);
    reference.sync_changes(&store, &changes);
    let vp = Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 };
    fast.compute_layout(&store, NodeId::ROOT, vp);
    reference.compute_layout(&store, NodeId::ROOT, vp);
    assert_engines_match(&store, &fast, &reference, false, "min_max_sizing_keyword_bailout");
}
