//! Comprehensive WAI-ARIA role resolution, W3C AccName 1.2 computation, visibility/exclusion,
//! modal inertness, and ergonomic semantic query tests over `NodeStore`.

mod edge;

use nativeview_abi::InteractionEvent;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::TestIdExt;
use nativeview_engine::semantics::{
    ResolvedRole, SemanticScratch, StaticSemanticOracle, compute_accessible_name_into,
    resolve_node_role, resolve_semantic_role,
};
use nativeview_engine::semantics_query::{RoleQuery, SemanticQueryError, SemanticTree, TextMatch};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, AriaTriState, DebugId, Display, Interaction,
    Layout, Overlay, OverlayFlags, OverlayLayer, Scroll, TextContent, Visibility,
    Visual, register_core_tables,
};

#[test]
fn accname_1_2_priority_order_and_aria_labelledby_edge_cases() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (
        labelled_input,
        label_hidden_target,
        nested_hidden_secret,
        aria_label_btn,
        whitespace_label_btn,
        img_node,
        placeholder_input,
        dialog_no_content_name,
        cycle_a,
        self_ref_btn,
    ) = {
        let mut tx = store.tx();

        // Hidden `display:none` target referenced by `aria-labelledby` (AccName 1.2 §4.3.1 Step 2B)
        // containing a visible child + an explicitly `aria-hidden` grandchild that must stay omitted.
        let label_hidden_target = tx.create();
        tx.edit::<DebugId>(label_hidden_target).id("lbl-email");
        tx.edit::<Layout>(label_hidden_target)
            .display(Display::None);
        let visible_part = tx.create();
        tx.edit::<TextContent>(visible_part).text("  Work   Email ");
        let nested_hidden_secret = tx.create();
        tx.edit::<Accessibility>(nested_hidden_secret).hidden(true);
        tx.edit::<TextContent>(nested_hidden_secret).text("SECRET");
        tx.set_children(label_hidden_target, &[visible_part, nested_hidden_secret]);

        let suffix_target = tx.create();
        tx.edit::<DebugId>(suffix_target).id("lbl-req");
        tx.edit::<Accessibility>(suffix_target).hidden(true);
        tx.edit::<TextContent>(suffix_target).text("(required)");

        // TextBox with `aria-labelledby` (incl. duplicate token) + `aria-label`:
        // `aria-labelledby` MUST win over `aria-label`.
        let labelled_input = tx.create();
        tx.edit::<Accessibility>(labelled_input)
            .role(Some(AriaRole::TextBox))
            .label("Ignored aria-label")
            .relations(Some(&AriaRelations {
                labelled_by: "lbl-email lbl-req lbl-email".to_string(),
                ..Default::default()
            }));

        // Button with non-empty `aria-label` wins over descendant text.
        let aria_label_btn = tx.create();
        tx.edit::<Accessibility>(aria_label_btn)
            .role(Some(AriaRole::Button))
            .label("  Close   Dialog ");
        let inner_x = tx.create();
        tx.edit::<TextContent>(inner_x).text("×");
        tx.set_children(aria_label_btn, &[inner_x]);

        // Button with whitespace-only `aria-label` falls back to content.
        let whitespace_label_btn = tx.create();
        tx.edit::<Accessibility>(whitespace_label_btn)
            .role(Some(AriaRole::Button))
            .label("   \t\n ");
        let save_a = tx.create();
        tx.edit::<TextContent>(save_a).text("Save");
        let save_b = tx.create();
        tx.edit::<TextContent>(save_b).text("Draft");
        tx.set_children(whitespace_label_btn, &[save_a, save_b]);

        // Image ARIA role + explicit accessible label.
        let img_node = tx.create();
        tx.edit::<Accessibility>(img_node)
            .role(Some(AriaRole::Image))
            .label("Company Logo");

        // Explicit `aria-label` fallback on TextBox when no labelledby exists.
        let placeholder_input = tx.create();
        tx.edit::<Accessibility>(placeholder_input)
            .role(Some(AriaRole::TextBox))
            .label("Search docs...");

        // Dialog does NOT support name from content.
        let dialog_no_content_name = tx.create();
        tx.edit::<Accessibility>(dialog_no_content_name)
            .role(Some(AriaRole::Dialog));
        let dlg_body = tx.create();
        tx.edit::<TextContent>(dlg_body)
            .text("Body text should not become dialog name");
        tx.set_children(dialog_no_content_name, &[dlg_body]);

        // Mutual `aria-labelledby` cycle (A -> B -> A): must terminate cleanly and not recurse
        // into B's `aria-labelledby` per AccName 1.2 §4.3.1 Step 2B.c.
        let cycle_a = tx.create();
        tx.edit::<DebugId>(cycle_a).id("cyc-a");
        tx.edit::<Accessibility>(cycle_a)
            .role(Some(AriaRole::Button))
            .relations(Some(&AriaRelations {
                labelled_by: "cyc-b".to_string(),
                ..Default::default()
            }));
        let cycle_b = tx.create();
        tx.edit::<DebugId>(cycle_b).id("cyc-b");
        tx.edit::<TextContent>(cycle_b).text("Cycle Target");
        tx.edit::<Accessibility>(cycle_b)
            .relations(Some(&AriaRelations {
                labelled_by: "cyc-a".to_string(),
                ..Default::default()
            }));

        // Self-referencing `aria-labelledby="self-btn lbl-req"`.
        let self_ref_btn = tx.create();
        tx.edit::<DebugId>(self_ref_btn).id("self-btn");
        tx.edit::<Accessibility>(self_ref_btn)
            .role(Some(AriaRole::Button))
            .label("Submit")
            .relations(Some(&AriaRelations {
                labelled_by: "self-btn lbl-req".to_string(),
                ..Default::default()
            }));

        tx.set_children(
            NodeId::ROOT,
            &[
                label_hidden_target,
                suffix_target,
                labelled_input,
                aria_label_btn,
                whitespace_label_btn,
                img_node,
                placeholder_input,
                dialog_no_content_name,
                cycle_a,
                cycle_b,
                self_ref_btn,
            ],
        );
        tx.commit_into(&mut changes);
        (
            labelled_input,
            label_hidden_target,
            nested_hidden_secret,
            aria_label_btn,
            whitespace_label_btn,
            img_node,
            placeholder_input,
            dialog_no_content_name,
            cycle_a,
            self_ref_btn,
        )
    };

    assert_eq!(
        SemanticTree::new(&store).accessible_name(labelled_input),
        "Work Email (required)"
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(aria_label_btn),
        "Close Dialog"
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(whitespace_label_btn),
        "Save Draft"
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(img_node),
        "Company Logo"
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(placeholder_input),
        "Search docs..."
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(dialog_no_content_name),
        ""
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(cycle_a),
        "Cycle Target"
    );
    assert_eq!(
        SemanticTree::new(&store).accessible_name(self_ref_btn),
        "Submit (required)"
    );

    // Hidden target & secret child are NOT matched directly by normal visible queries.
    assert_eq!(SemanticTree::new(&store).find_by_text("SECRET"), None);
    assert_eq!(SemanticTree::new(&store).find_by_text("Work Email"), None);
    let _ = (label_hidden_target, nested_hidden_secret);

    // `find_by_role` and `find_by_label` resolve `labelled_input` cleanly.
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::TextBox, "Work Email (required)"),
        Some(labelled_input)
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_label(TextMatch::ContainsIgnoreCase("work email")),
        Some(labelled_input)
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_label("Search docs..."),
        Some(placeholder_input)
    );
}

#[test]
fn visibility_hidden_allows_visible_child_override_while_display_none_and_closed_overlay_prune() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (
        vis_hidden_btn,
        vis_visible_child_btn,
        display_none_child_btn,
        closed_overlay_btn,
        a11y_hidden_child_btn,
        contents_btn,
    ) = {
        let mut tx = store.tx();

        // `Visibility::Hidden` ancestor with an explicitly `Visibility::Visible` child button!
        let vis_hidden_btn = tx.create();
        tx.edit::<Visual>(vis_hidden_btn)
            .visibility(Visibility::Hidden);
        tx.edit::<Accessibility>(vis_hidden_btn)
            .role(Some(AriaRole::Button))
            .label("Hidden Parent");
        let vis_visible_child_btn = tx.create();
        tx.edit::<Visual>(vis_visible_child_btn)
            .visibility(Visibility::Visible);
        tx.edit::<Accessibility>(vis_visible_child_btn)
            .role(Some(AriaRole::Button))
            .label("Visible Child");
        tx.set_children(vis_hidden_btn, &[vis_visible_child_btn]);

        // `Display::None` prunes its entire subtree even if child says `Visibility::Visible`.
        let dn_parent = tx.create();
        tx.edit::<Layout>(dn_parent).display(Display::None);
        let display_none_child_btn = tx.create();
        tx.edit::<Visual>(display_none_child_btn)
            .visibility(Visibility::Visible);
        tx.edit::<Accessibility>(display_none_child_btn)
            .role(Some(AriaRole::Button))
            .label("Display None Child");
        tx.set_children(dn_parent, &[display_none_child_btn]);

        // Closed `Overlay` prunes its subtree.
        let closed_ov = tx.create();
        tx.edit::<Overlay>(closed_ov)
            .layer(OverlayLayer::Popover)
            .options(OverlayFlags::EMPTY);
        let closed_overlay_btn = tx.create();
        tx.edit::<Accessibility>(closed_overlay_btn)
            .role(Some(AriaRole::Button))
            .label("Closed Overlay Btn");
        tx.set_children(closed_ov, &[closed_overlay_btn]);

        // `aria-hidden="true"` prunes its subtree.
        let a11y_hidden_parent = tx.create();
        tx.edit::<Accessibility>(a11y_hidden_parent).hidden(true);
        let a11y_hidden_child_btn = tx.create();
        tx.edit::<Accessibility>(a11y_hidden_child_btn)
            .role(Some(AriaRole::Button))
            .label("Aria Hidden Child");
        tx.set_children(a11y_hidden_parent, &[a11y_hidden_child_btn]);

        // `Display::Contents` wrapper flattens cleanly so its child is discoverable.
        let contents_wrap = tx.create();
        tx.edit::<Layout>(contents_wrap).display(Display::Contents);
        let contents_btn = tx.create();
        tx.edit::<Accessibility>(contents_btn)
            .role(Some(AriaRole::Button))
            .label("Inside Contents");
        tx.set_children(contents_wrap, &[contents_btn]);

        tx.set_children(
            NodeId::ROOT,
            &[
                vis_hidden_btn,
                dn_parent,
                closed_ov,
                a11y_hidden_parent,
                contents_wrap,
            ],
        );
        tx.commit_into(&mut changes);
        (
            vis_hidden_btn,
            vis_visible_child_btn,
            display_none_child_btn,
            closed_overlay_btn,
            a11y_hidden_child_btn,
            contents_btn,
        )
    };

    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Hidden Parent"),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Visible Child"),
        Some(vis_visible_child_btn)
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Display None Child"),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Closed Overlay Btn"),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Aria Hidden Child"),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Inside Contents"),
        Some(contents_btn)
    );

    // `include_hidden: true` returns all 6 buttons in deterministic DFS order.
    let all = SemanticTree::new(&store)
        .find_all_by_role(RoleQuery::new(AriaRole::Button).include_hidden(true));
    assert_eq!(
        all,
        vec![
            vis_hidden_btn,
            vis_visible_child_btn,
            display_none_child_btn,
            closed_overlay_btn,
            a11y_hidden_child_btn,
            contents_btn,
        ]
    );
}

#[test]
fn open_modal_inertness_hides_background_and_picks_topmost_modal() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (bg_btn, modal1_btn, modal2_btn) = {
        let mut tx = store.tx();
        let bg_btn = tx.create();
        tx.edit::<Accessibility>(bg_btn)
            .role(Some(AriaRole::Button))
            .label("Background");
        tx.edit::<DebugId>(bg_btn).test_id("bg-btn");

        let modal1 = tx.create();
        tx.edit::<Overlay>(modal1)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.edit::<Accessibility>(modal1)
            .role(Some(AriaRole::Dialog))
            .label("First Modal");
        let modal1_btn = tx.create();
        tx.edit::<Accessibility>(modal1_btn)
            .role(Some(AriaRole::Button))
            .label("Confirm First");
        tx.set_children(modal1, &[modal1_btn]);

        let modal2 = tx.create();
        tx.edit::<Overlay>(modal2)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.edit::<Accessibility>(modal2)
            .role(Some(AriaRole::AlertDialog))
            .label("Top Modal");
        let modal2_btn = tx.create();
        tx.edit::<Accessibility>(modal2_btn)
            .role(Some(AriaRole::Button))
            .label("Confirm Top");
        tx.edit::<DebugId>(modal2_btn).test_id("top-btn");
        tx.set_children(modal2, &[modal2_btn]);

        tx.set_children(NodeId::ROOT, &[bg_btn, modal1, modal2]);
        tx.commit_into(&mut changes);
        (bg_btn, modal1_btn, modal2_btn)
    };

    // Only topmost open modal (`modal2`) is active; background and underlying modal1 are inert.
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Background"),
        None
    );
    // `test_id` lookups are structural (like `getByTestId`): inert nodes are still found.
    assert_eq!(store.find_by_test_id("bg-btn"), Some(bg_btn));
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Confirm First"),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Confirm Top"),
        Some(modal2_btn)
    );
    assert_eq!(store.find_by_test_id("top-btn"), Some(modal2_btn));

    // `include_hidden: true` bypasses modal inertness.
    let all = SemanticTree::new(&store)
        .find_all_by_role(RoleQuery::new(AriaRole::Button).include_hidden(true));
    assert_eq!(all, vec![bg_btn, modal1_btn, modal2_btn]);
}

#[test]
fn role_resolution_presentational_conflict_and_state_filters_and_errors() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let (
        pres_non_focusable_press,
        pres_focusable_link,
        secure_with_pres,
        h2,
        cb_mixed,
        disabled_group_btn,
        dup_btn_1,
        dup_btn_2,
    ) = {
        let mut tx = store.tx();

        // Non-focusable `Presentation` on pressable node -> GenericContainer (does NOT become Button).
        let pres_non_focusable_press = tx.create();
        tx.edit::<Accessibility>(pres_non_focusable_press)
            .role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(pres_non_focusable_press)
            .listen(InteractionEvent::Press);

        // Focusable `Presentation` on pressable node -> WAI-ARIA 1.2 §5.2.8.1 conflict ignores Presentation!
        let pres_focusable_link = tx.create();
        tx.edit::<Accessibility>(pres_focusable_link)
            .role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(pres_focusable_link)
            .focusable(true)
            .listen(InteractionEvent::Press);

        // Focusable `Presentation` on text-key-capturing button -> WAI-ARIA 1.2 §5.2.8.1 conflict ignores Presentation!
        let secure_with_pres = tx.create();
        tx.edit::<Accessibility>(secure_with_pres)
            .role(Some(AriaRole::Presentation));
        tx.edit::<Interaction>(secure_with_pres)
            .captures_text_keys(true)
            .listen(nativeview_abi::InteractionEvent::Press);

        // Heading level 2.
        let h2 = tx.create();
        tx.edit::<Accessibility>(h2)
            .role(Some(AriaRole::Heading))
            .level(Some(2));
        tx.edit::<TextContent>(h2).text("Settings");

        // Mixed checkbox with expanded/pressed/selected states.
        let cb_mixed = tx.create();
        tx.edit::<Accessibility>(cb_mixed)
            .role(Some(AriaRole::Checkbox))
            .checked(Some(AriaTriState::Mixed))
            .pressed(Some(AriaTriState::True))
            .selected(Some(AriaTriState::False))
            .expanded(Some(AriaTriState::True))
            .label("Select All");

        // Inherited disabled ancestor.
        let disabled_group = tx.create();
        tx.edit::<Interaction>(disabled_group).disabled(true);
        let disabled_group_btn = tx.create();
        tx.edit::<Accessibility>(disabled_group_btn)
            .role(Some(AriaRole::Button))
            .label("Submit");
        tx.set_children(disabled_group, &[disabled_group_btn]);

        // Two enabled buttons with same label to test `MultipleMatches`.
        let dup_btn_1 = tx.create();
        tx.edit::<Accessibility>(dup_btn_1)
            .role(Some(AriaRole::Button))
            .label("Delete");
        let dup_btn_2 = tx.create();
        tx.edit::<Accessibility>(dup_btn_2)
            .role(Some(AriaRole::Button))
            .label("Delete");

        let scroll = tx.create();
        tx.edit::<Scroll>(scroll);

        tx.set_children(
            NodeId::ROOT,
            &[
                pres_non_focusable_press,
                pres_focusable_link,
                secure_with_pres,
                h2,
                cb_mixed,
                disabled_group,
                dup_btn_1,
                dup_btn_2,
                scroll,
            ],
        );
        tx.commit_into(&mut changes);
        (
            pres_non_focusable_press,
            pres_focusable_link,
            secure_with_pres,
            h2,
            cb_mixed,
            disabled_group_btn,
            dup_btn_1,
            dup_btn_2,
        )
    };

    assert_eq!(
        resolve_node_role(&store, NodeId::ROOT, |_| false),
        ResolvedRole::WINDOW
    );
    assert_eq!(
        resolve_node_role(&store, pres_non_focusable_press, |_| false),
        ResolvedRole::GENERIC
    );
    assert_eq!(
        resolve_semantic_role(&store, pres_non_focusable_press),
        None
    );
    assert_eq!(
        resolve_node_role(&store, pres_focusable_link, |_| false),
        ResolvedRole::aria(AriaRole::Button)
    );
    assert_eq!(
        resolve_node_role(&store, secure_with_pres, |_| false),
        ResolvedRole::aria(AriaRole::Button)
    );
    assert_eq!(
        resolve_semantic_role(&store, secure_with_pres),
        Some(AriaRole::Button)
    );

    // State filters.
    let tree = SemanticTree::new(&store);
    assert_eq!(
        tree.get_by_role_query(RoleQuery::new(AriaRole::Heading).level(2).name("Settings")),
        Ok(h2)
    );
    assert!(
        tree.get_by_role_query(RoleQuery::new(AriaRole::Heading).level(3))
            .is_err()
    );
    assert_eq!(
        tree.get_by_role_query(
            RoleQuery::new(AriaRole::Checkbox)
                .checked(AriaTriState::Mixed)
                .pressed(AriaTriState::True)
                .selected(AriaTriState::False)
                .expanded(AriaTriState::True)
                .name(TextMatch::IgnoreCase("select all"))
        ),
        Ok(cb_mixed)
    );
    assert_eq!(
        tree.get_by_role_query(RoleQuery::new(AriaRole::Button).disabled(true)),
        Ok(disabled_group_btn)
    );

    // Strict single-match errors include helpful tree summary.
    let not_found = SemanticTree::new(&store)
        .get_by_role(AriaRole::Button, "Nonexistent")
        .unwrap_err();
    match &not_found {
        SemanticQueryError::NotFound { tree_summary, .. } => {
            assert!(tree_summary.contains("heading"));
            assert!(tree_summary.contains("Settings"));
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    let multi = SemanticTree::new(&store)
        .get_by_role(AriaRole::Button, "Delete")
        .unwrap_err();
    match &multi {
        SemanticQueryError::MultipleMatches { matches, .. } => {
            assert_eq!(matches, &vec![dup_btn_1, dup_btn_2]);
        }
        other => panic!("expected MultipleMatches, got {other:?}"),
    }

    // Standalone `compute_accessible_name_into` works cleanly.
    let mut scratch = SemanticScratch::new();
    let mut buf = String::new();
    compute_accessible_name_into(&store, &StaticSemanticOracle, h2, &mut scratch, &mut buf);
    assert_eq!(buf, "Settings");
}
