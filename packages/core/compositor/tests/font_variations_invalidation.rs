//! Regression tests for Finding #5: `CompositorScene` must resolve `@media` / `:hover`
//! `font_variations`, invalidate chunks on `Typography` resource mutation (direct and
//! ancestor-inherited), and invalidate child paragraphs when ancestor `font_variations` changes.

use nativeview_abi::NodeId;
use nativeview_compositor::{
    materialize_scene_display_list, CompositorScene, DisplayList, PaintOp, SceneSyncEnv,
    SyncCommitParams,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore, RowPatch};
use nativeview_tables::font_variation::{FontAxisTag, FontVariationAxis, FontVariations};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    register_core_tables, Interaction, Layout, Responsive, ResponsiveRules, StateRules, TextContent,
    Typography,
};
use nativeview_tables::StylePatchExt;

fn make_fv(wght: f32) -> FontVariations {
    FontVariations::from_axes([FontVariationAxis::new(FontAxisTag::WGHT, wght).expect("finite wght")])
}

fn all_paragraph_axes(scene: &CompositorScene) -> Vec<Vec<(u32, f32)>> {
    let mut dl = DisplayList::default();
    materialize_scene_display_list(scene, 1.0, &mut dl);
    dl.ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::DrawParagraph { paragraph, .. } => Some(
                paragraph
                    .variations
                    .iter()
                    .map(|a| (a.tag.to_be_u32(), a.value))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

fn sync_step(
    store: &NodeStore,
    changes: &ChangeSet,
    layout: &mut LaidOutScene<TaffyStoreLayout>,
    comp: &mut CompositorScene,
    viewport: Viewport,
    viewport_dirty: bool,
) {
    layout.set_viewport(viewport);
    let outcome = layout.commit_frame(store, changes);
    let env = SceneSyncEnv::minimal(store, layout, None);
    comp.sync_commit(
        &env,
        SyncCommitParams {
            changes,
            viewport,
            viewport_dirty,
            layout_ran: outcome.layout_ran,
            plugin_dirty_nodes: &[],
            plugin_base_epoch_changed: false,
        },
        None,
    );
}

#[test]
fn hover_and_media_font_variations_update_single_run_and_multi_run_paragraphs() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let vp_narrow = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };
    let vp_wide = Viewport { width: 900.0, height: 240.0, scale_factor: 1.0 };

    let (para_hover, span_id) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));

        // Single-run paragraph with `:drag-over` / `:hover` font_variations StateRule.
        let p_hover = tx.create();
        tx.edit::<TextContent>(p_hover).text("HoverMe");
        tx.with_temp_resources(|r| {
            let fv_hover = r.intern(&make_fv(750.0));
            r.tx()
                .edit::<Interaction>(p_hover)
                .state_rules(Some(&StateRules::new(vec![StateStyleRule::new(
                    InteractionState::DRAG_OVER,
                    RowPatch::new().font_variations_id(fv_hover),
                )])));
        });

        // Multi-run paragraph with `@media (min-width: 600px)` font_variations on an inline span.
        let p_media = tx.create();
        tx.edit::<TextContent>(p_media).text("Base ");
        let span = tx.create();
        tx.edit::<TextContent>(span).text("Responsive");
        tx.with_temp_resources(|r| {
            let fv_media = r.intern(&make_fv(850.0));
            r.tx()
                .edit::<Responsive>(span)
                .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule {
                    query: MediaQuery::min_width(600),
                    patch: RowPatch::new().font_variations_id(fv_media),
                }])));
        });
        tx.set_children(p_media, &[span]);
        tx.set_children(NodeId::ROOT, &[p_hover, p_media]);
        tx.commit_into(&mut changes);
        (p_hover, span)
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    let mut comp = CompositorScene::new();
    sync_step(&store, &changes, &mut layout, &mut comp, vp_narrow, true);

    assert!(
        all_paragraph_axes(&comp).iter().all(|v| v.is_empty()),
        "expected no variations before state-rule/media activation"
    );

    // Activate StateRules on single-run `para_hover`: must leave DrawText fast path and emit
    // DrawParagraph with wght=750.
    let ic = layout.set_drag_over_in_store(&store, Some(para_hover));
    let dirty: Vec<NodeId> = ic.dirty.to_vec();
    let env = SceneSyncEnv::minimal(&store, &layout, None);
    comp.update_dirty_paint_nodes(&env, &dirty, None);
    assert!(
        all_paragraph_axes(&comp)
            .iter()
            .any(|v| v.contains(&(FontAxisTag::WGHT.to_be_u32(), 750.0))),
        "single-run StateRules font_variations must emit DrawParagraph with wght=750"
    );

    // Clear state rule and widen viewport across `@media (min-width: 600px)` for multi-run span.
    let ic2 = layout.set_drag_over_in_store(&store, None);
    let dirty2: Vec<NodeId> = ic2.dirty.to_vec();
    let env2 = SceneSyncEnv::minimal(&store, &layout, None);
    comp.update_dirty_paint_nodes(&env2, &dirty2, None);

    let empty = ChangeSet::default();
    sync_step(&store, &empty, &mut layout, &mut comp, vp_wide, true);
    let mut dl2 = DisplayList::default();
    materialize_scene_display_list(&comp, 1.0, &mut dl2);
    let has_media_fv = dl2.ops.iter().any(|op| {
        matches!(op, PaintOp::DrawParagraph { paragraph, .. }
            if paragraph.runs.iter().any(|r| r.node_id == span_id)
                && paragraph.variations.iter().any(|a| a.tag == FontAxisTag::WGHT && a.value == 850.0))
    });
    assert!(has_media_fv, "multi-run @media font_variations on inline span must emit wght=850");
}

#[test]
fn typography_resource_mutation_and_ancestor_inheritance_invalidate_compositor_paragraph() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let vp = Viewport { width: 320.0, height: 240.0, scale_factor: 1.0 };

    let container = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(320.0))
            .height(Length::points(240.0));
        let container = tx.create();
        tx.edit::<Typography>(container).font_variations_ephemeral(&make_fv(520.0));
        let child_text = tx.create();
        tx.edit::<TextContent>(child_text).text("Inherited");
        tx.set_children(container, &[child_text]);
        tx.set_children(NodeId::ROOT, &[container]);
        tx.commit_into(&mut changes);
        container
    };

    let mut layout = LaidOutScene::new(TaffyStoreLayout::new());
    let mut comp = CompositorScene::new();
    sync_step(&store, &changes, &mut layout, &mut comp, vp, true);
    assert_eq!(
        all_paragraph_axes(&comp),
        vec![vec![(FontAxisTag::WGHT.to_be_u32(), 520.0)]]
    );

    // 1. Mutate `container`'s ephemeral `FontVariations` resource in place (same ResourceId, new
    //    axis coordinate 640.0) without touching `child_text`.
    let fv_id_before = store.row::<Typography>(container).font_variations();
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(container).font_variations_ephemeral(&make_fv(640.0));
        tx.commit_into(&mut changes);
    }
    assert_eq!(store.row::<Typography>(container).font_variations(), fv_id_before);
    sync_step(&store, &changes, &mut layout, &mut comp, vp, false);
    assert_eq!(
        all_paragraph_axes(&comp),
        vec![vec![(FontAxisTag::WGHT.to_be_u32(), 640.0)]],
        "in-place FontVariations resource update must invalidate inherited paragraph"
    );

    // 2. Switch ancestor container's `Typography::font_variations` to a distinct interned resource.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(container).font_variations(Some(&make_fv(820.0)));
        tx.commit_into(&mut changes);
    }
    sync_step(&store, &changes, &mut layout, &mut comp, vp, false);
    assert_eq!(
        all_paragraph_axes(&comp),
        vec![vec![(FontAxisTag::WGHT.to_be_u32(), 820.0)]],
        "ancestor-only font_variations switch must propagate to child paragraph"
    );

    // 3. Reset ancestor container's `Typography::font_variations` back to None.
    {
        let mut tx = store.tx();
        tx.edit::<Typography>(container).font_variations(None);
        tx.commit_into(&mut changes);
    }
    sync_step(&store, &changes, &mut layout, &mut comp, vp, false);
    assert!(
        all_paragraph_axes(&comp).iter().all(|v| v.is_empty()),
        "resetting ancestor font_variations to None must clear child paragraph variations"
    );
}
