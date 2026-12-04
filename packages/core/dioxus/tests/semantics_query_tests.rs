//! Integration tests for ergonomic WAI-ARIA semantic UI queries on [`DioxusSurface`].

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::{
    AriaRole, AriaTriState, DioxusSurface, OverlayFlags, OverlayLayer, RoleQuery,
    SemanticQueryError, TextMatch, table_attr_fn,
};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::Overlay;

#[component]
fn SemanticFormApp() -> Element {
    rsx! {
        view {
            view {
                accessibility_role: "heading",
                aria_level: "2",
                text { "Account Settings" }
            }
            text { id: "email-lbl", "Email Address" }
            view {
                test_id: "email-input",
                accessibility_role: "textbox",
                aria_labelledby: "email-lbl",
            }
            button {
                test_id: "save-btn",
                aria_pressed: "true",
                text { "Save Changes" }
            }
            pressable {
                accessibility_role: "link",
                text { "Read Docs" }
            }
            view {
                aria_hidden: "true",
                button {
                    text { "Hidden Action" }
                }
            }
            view {
                nv_table: table_attr_fn(|tx, node| {
                    tx.edit::<Overlay>(node)
                        .layer(OverlayLayer::Modal)
                        .options(OverlayFlags::NONE);
                }),
                button { text { "Closed Dialog Button" } }
            }
        }
    }
}

#[test]
fn dioxus_surface_semantic_queries_find_roles_labels_test_ids_and_text() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, SemanticFormApp);
    let _ = surface.reconcile(FrameId(1));

    let heading = surface
        .semantic_tree()
        .get_by_role_query(
            RoleQuery::new(AriaRole::Heading)
                .level(2)
                .name("Account Settings"),
        )
        .expect("heading level 2");
    assert_eq!(
        surface.semantic_tree().accessible_name(heading),
        "Account Settings"
    );

    let email = surface
        .semantic_tree()
        .get_by_role(AriaRole::TextBox, "Email Address")
        .expect("email input by aria-labelledby");
    assert_eq!(
        surface.semantic_tree().find_by_label("Email Address"),
        Some(email)
    );
    assert_eq!(surface.store().find_by_test_id("email-input"), Some(email));

    let save = surface
        .semantic_tree()
        .get_by_role_query(
            RoleQuery::new(AriaRole::Button)
                .name(TextMatch::ContainsIgnoreCase("save"))
                .pressed(AriaTriState::True),
        )
        .expect("save button");
    assert_eq!(surface.store().find_by_test_id("save-btn"), Some(save));
    assert_eq!(
        surface.semantic_tree().semantic_role(save),
        Some(AriaRole::Button)
    );

    let link = surface
        .semantic_tree()
        .find_by_role(AriaRole::Link, "Read Docs")
        .expect("docs link");
    assert_eq!(surface.semantic_tree().accessible_name(link), "Read Docs");

    assert!(
        surface
            .semantic_tree()
            .find_by_text("Account Settings")
            .is_some()
    );

    // Hidden (`aria-hidden`) and closed `<dialog>` descendants are excluded by default.
    assert_eq!(
        surface
            .semantic_tree()
            .find_by_role(AriaRole::Button, "Hidden Action"),
        None
    );
    assert_eq!(
        surface
            .semantic_tree()
            .find_by_role(AriaRole::Button, "Closed Dialog Button"),
        None
    );

    // `include_hidden: true` surfaces them.
    let all_btns = surface
        .semantic_tree()
        .find_all_by_role(RoleQuery::new(AriaRole::Button).include_hidden(true));
    assert_eq!(all_btns.len(), 3);

    // Diagnostic error lists visible semantic nodes without panicking.
    let err = surface
        .semantic_tree()
        .get_by_role(AriaRole::Button, "Does Not Exist")
        .unwrap_err();
    match err {
        SemanticQueryError::NotFound { tree_summary, .. } => {
            assert!(tree_summary.contains("Save Changes"));
            assert!(tree_summary.contains("Account Settings"));
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
}
