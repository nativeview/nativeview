//! Integration tests for live `InteractionTracker` + `StateRules`-aware semantic UI queries on
//! [`HeadlessBackend`].

use nativeview_abi::SurfaceId;
use nativeview_backend_headless::{
    AriaRole, HeadlessBackend, InteractionState, RoleQuery, RowPatch, StylePatchExt, TextMatch,
};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_tables::rules::{StyleRule, StyleRules};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, DebugId, Display, Layout, Overlay, OverlayFlags,
    OverlayLayer, Responsive, TextContent, Visibility, Visual, register_core_tables,
};

#[test]
fn headless_semantic_queries_honor_live_state_rules_display_visibility_and_disabled() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (hover_hide_btn, disabled_vis_parent, vis_override_btn, modal, modal_btn) = {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));

        // Button that becomes `display: none` when hovered via live `StateRules`.
        let hover_hide_btn = tx.create();
        tx.edit::<Layout>(hover_hide_btn)
            .width(Length::points(120.0))
            .height(Length::points(40.0));
        tx.edit::<Accessibility>(hover_hide_btn)
            .role(Some(AriaRole::Button))
            .label("Hover To Hide");
        tx.edit::<DebugId>(hover_hide_btn).test_id("hover-hide");
        tx.edit::<Responsive>(hover_hide_btn)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().display(Display::None),
            )])));

        // Container that flips `visibility: hidden` when disabled via `StateRules`, while its
        // child button explicitly sets `visibility: visible` to stay queryable.
        let disabled_vis_parent = tx.create();
        tx.edit::<Accessibility>(disabled_vis_parent)
            .role(Some(AriaRole::Button))
            .label("Parent Control");
        let mut hide_when_disabled = RowPatch::new();
        hide_when_disabled.set(Visual::VISIBILITY, Visibility::Hidden);
        tx.edit::<Responsive>(disabled_vis_parent)
            .style_rules(Some(&StyleRules::new(vec![StyleRule::state(
                InteractionState::DISABLED,
                hide_when_disabled,
            )])));
        let vis_override_btn = tx.create();
        tx.edit::<Visual>(vis_override_btn)
            .visibility(Visibility::Visible);
        tx.edit::<Accessibility>(vis_override_btn)
            .role(Some(AriaRole::Button))
            .label("Always Visible Child");
        tx.set_children(disabled_vis_parent, &[vis_override_btn]);

        // Closed modal (becomes open later).
        let lbl = tx.create();
        tx.edit::<DebugId>(lbl).id("dlg-heading");
        tx.edit::<TextContent>(lbl).text("Confirm Action");

        let modal = tx.create();
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::EMPTY);
        tx.edit::<Accessibility>(modal)
            .role(Some(AriaRole::Dialog))
            .relations(Some(&AriaRelations {
                labelled_by: "dlg-heading".to_string(),
                ..Default::default()
            }));
        let modal_btn = tx.create();
        tx.edit::<Accessibility>(modal_btn)
            .role(Some(AriaRole::Button))
            .label("Proceed");
        tx.set_children(modal, &[lbl, modal_btn]);

        tx.set_children(NodeId::ROOT, &[hover_hide_btn, disabled_vis_parent, modal]);
        tx.commit_into(&mut changes);
        (
            hover_hide_btn,
            disabled_vis_parent,
            vis_override_btn,
            modal,
            modal_btn,
        )
    };

    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("initial commit");

    // Initially visible.
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Hover To Hide"),
        Some(hover_hide_btn)
    );
    assert_eq!(store.find_by_test_id("hover-hide"), Some(hover_hide_btn));
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Parent Control"),
        Some(disabled_vis_parent)
    );
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Proceed"),
        None
    );

    // Hover `hover_hide_btn` -> `StateRules` applies `Display::None`, hiding it from queries!
    let r = backend.scene().visual_rect_of(&store, hover_hide_btn).expect("button box");
    let _ = backend.dispatch_mouse(&store, nativeview_abi::InteractionEvent::PointerMove, r.x + r.width / 2.0, r.y + r.height / 2.0);
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Hover To Hide"),
        None
    );
    let _ = backend.dispatch_mouse(&store, nativeview_abi::InteractionEvent::PointerLeave, 0.0, 0.0);
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Hover To Hide"),
        Some(hover_hide_btn)
    );

    // Disable `disabled_vis_parent` -> flips `Visibility::Hidden`, hiding parent while child with
    // explicit `Visibility::Visible` remains queryable AND inherits `disabled == true`!
    let _ = backend.set_node_disabled(disabled_vis_parent, true);
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Parent Control"),
        None
    );
    assert_eq!(
        backend.semantic_tree(&store).get_by_role_query(
            RoleQuery::new(AriaRole::Button)
                .name(TextMatch::Contains("Visible Child"))
                .disabled(true),
        ),
        Ok(vis_override_btn)
    );

    // Open modal -> background becomes inert and modal dialog resolves `aria-labelledby`.
    {
        let mut tx = store.tx();
        tx.edit::<Overlay>(modal).options(OverlayFlags::OPEN);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("open modal");
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Dialog, "Confirm Action"),
        Some(modal)
    );
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Proceed"),
        Some(modal_btn)
    );
    assert_eq!(
        backend
            .semantic_tree(&store)
            .find_by_role(AriaRole::Button, "Hover To Hide"),
        None
    );
    assert!(
        backend
            .semantic_tree(&store)
            .find_by_text("Confirm Action")
            .is_some()
    );
}
