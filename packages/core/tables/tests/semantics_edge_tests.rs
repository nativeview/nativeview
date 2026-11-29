//! Edge cases: structural `test_id` lookups, duplicate DOM ids, `aria-hidden` modals, Unicode
//! case-insensitive matching, and AccName name-from-content recursion.

use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::TestIdExt;
use nve_tables::semantics::{StaticSemanticOracle, topmost_open_modal};
use nve_tables::semantics_query::{SemanticQueryError, SemanticTree, TextMatch};
use nve_tables::tables::{
    Accessibility, AriaRelations, AriaRole, DebugId, Display, InputKind, Layout, Overlay,
    OverlayFlags, OverlayLayer, TextContent, TextInput, Visibility, Visual, register_core_tables,
};

fn labelled_by(ids: &str) -> Option<AriaRelations> {
    Some(AriaRelations {
        labelled_by: ids.to_string(),
        ..Default::default()
    })
}

#[test]
fn test_id_lookup_is_structural_document_order_and_strict_get_reports_errors() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (hidden, invisible, in_closed, first_dup, second_dup, detached) = {
        let mut tx = store.tx();
        let hidden = tx.create();
        tx.edit::<Accessibility>(hidden).hidden(true);
        tx.edit::<DebugId>(hidden).test_id("aria-hidden");
        let invisible = tx.create();
        tx.edit::<Visual>(invisible).visibility(Visibility::Hidden);
        tx.edit::<DebugId>(invisible).test_id("invisible");
        let closed = tx.create();
        tx.edit::<Overlay>(closed)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::NONE);
        let in_closed = tx.create();
        tx.edit::<DebugId>(in_closed).test_id("in-closed");
        tx.set_children(closed, &[in_closed]);
        // Duplicates: the deeper-but-earlier node wins (document pre-order, not NodeId order).
        let wrapper = tx.create();
        let second_dup = tx.create();
        let first_dup = tx.create();
        tx.edit::<DebugId>(first_dup).test_id("dup");
        tx.edit::<DebugId>(second_dup).test_id("dup");
        tx.set_children(wrapper, &[first_dup]);
        let detached = tx.create();
        tx.edit::<DebugId>(detached).test_id("detached");
        tx.set_children(
            NodeId::ROOT,
            &[hidden, invisible, closed, wrapper, second_dup],
        );
        tx.commit_into(&mut changes);
        (
            hidden, invisible, in_closed, first_dup, second_dup, detached,
        )
    };
    let tree = &store;
    assert_eq!(tree.find_by_test_id("aria-hidden"), Some(hidden));
    assert_eq!(tree.find_by_test_id("invisible"), Some(invisible));
    assert_eq!(tree.find_by_test_id("in-closed"), Some(in_closed));
    assert_eq!(tree.find_by_test_id("dup"), Some(first_dup));
    assert_eq!(
        tree.find_by_test_id("detached"),
        None,
        "{detached:?} is not connected"
    );
    assert_eq!(tree.find_by_test_id(""), None);
    assert_eq!(tree.get_by_test_id("invisible"), Ok(invisible));
    assert!(matches!(
        tree.get_by_test_id("dup"),
        Err(SemanticQueryError::MultipleMatches { matches, .. }) if matches == [first_dup, second_dup]
    ));
    assert!(matches!(
        tree.get_by_test_id("missing"),
        Err(SemanticQueryError::NotFound { .. })
    ));
}

#[test]
fn duplicate_dom_ids_resolve_to_first_element_in_tree_order() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let input = {
        let mut tx = store.tx();
        // Created first (lower NodeId) but placed second in the tree.
        let later_in_tree = tx.create();
        tx.edit::<DebugId>(later_in_tree).id("lbl");
        tx.edit::<TextContent>(later_in_tree).text("Second in tree");
        let earlier_in_tree = tx.create();
        tx.edit::<DebugId>(earlier_in_tree).id("lbl");
        tx.edit::<TextContent>(earlier_in_tree)
            .text("First in tree");
        let input = tx.create();
        tx.edit::<TextInput>(input);
        tx.edit::<Accessibility>(input)
            .relations(labelled_by("lbl"));
        // The earlier one sits deeper (inside a wrapper): order is by tree, not depth.
        let wrapper = tx.create();
        tx.set_children(wrapper, &[earlier_in_tree]);
        // A detached duplicate never wins.
        let detached = tx.create();
        tx.edit::<DebugId>(detached).id("lbl");
        tx.edit::<TextContent>(detached).text("Detached");
        tx.set_children(NodeId::ROOT, &[wrapper, later_in_tree, input]);
        tx.commit_into(&mut changes);
        input
    };
    assert_eq!(
        SemanticTree::new(&store).accessible_name(input),
        "First in tree"
    );
}

#[test]
fn aria_hidden_open_modal_keeps_background_inert_and_focus_agrees() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (bg, modal) = {
        let mut tx = store.tx();
        let bg = tx.create();
        tx.edit::<Accessibility>(bg)
            .role(Some(AriaRole::Button))
            .label("Background");
        let modal = tx.create();
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        tx.edit::<Accessibility>(modal).hidden(true);
        let inner = tx.create();
        tx.edit::<Accessibility>(inner)
            .role(Some(AriaRole::Button))
            .label("Inside");
        tx.set_children(modal, &[inner]);
        tx.set_children(NodeId::ROOT, &[bg, modal]);
        tx.commit_into(&mut changes);
        (bg, modal)
    };
    let tree = SemanticTree::new(&store);
    assert_eq!(
        tree.find_by_role(AriaRole::Button, "Background"),
        None,
        "{bg:?} must stay inert"
    );
    assert_eq!(tree.find_by_role(AriaRole::Button, "Inside"), None);
    assert_eq!(
        topmost_open_modal(&store, &StaticSemanticOracle, &mut Vec::new()),
        Some(modal)
    );

    // A display-none modal does not trap anything.
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(modal).display(Display::None);
        tx.commit_into(&mut changes);
    }
    assert_eq!(
        topmost_open_modal(&store, &StaticSemanticOracle, &mut Vec::new()),
        None
    );
    assert_eq!(
        SemanticTree::new(&store).find_by_role(AriaRole::Button, "Background"),
        Some(bg)
    );
}

#[test]
fn ignore_case_matchers_fold_unicode() {
    assert!(TextMatch::IgnoreCase("ÄRGER").matches("ärger"));
    // Simple lowercase mapping, not full case folding: `ß` does not expand to `ss`.
    assert!(!TextMatch::IgnoreCase("straße").matches("STRASSE"));
    assert!(TextMatch::ContainsIgnoreCase("ÜBER").matches("Das ist über alles"));
    assert!(TextMatch::ContainsIgnoreCase("").matches("x"));
    assert!(!TextMatch::ContainsIgnoreCase("Öl").matches("al"));
    assert!(!TextMatch::IgnoreCase("ab").matches("abc"));
    assert!(TextMatch::ContainsIgnoreCase("ΣΟΦ").matches("φιλοσοφία"));
    // Simple case folding: final sigma, micro sign and long s fold with their regular forms.
    assert!(TextMatch::IgnoreCase("ΟΔΟΣ").matches("οδος"));
    assert!(TextMatch::ContainsIgnoreCase("ΟΣ").matches("ο δρόμος"));
    assert!(TextMatch::IgnoreCase("µs").matches("ΜS"));
    assert!(TextMatch::IgnoreCase("ſun").matches("SUN"));
}

#[test]
fn name_from_content_follows_descendant_labelledby_and_embedded_text_values() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (button, outer) = {
        let mut tx = store.tx();
        let ext = tx.create();
        tx.edit::<DebugId>(ext).id("ext");
        tx.edit::<TextContent>(ext).text("External");
        // Button content: a span labelled by `ext` (its own text is replaced) + a text field.
        let button = tx.create();
        tx.edit::<Accessibility>(button)
            .role(Some(AriaRole::Button));
        let span = tx.create();
        tx.edit::<TextContent>(span).text("ignored");
        tx.edit::<Accessibility>(span).relations(labelled_by("ext"));
        let qty = tx.create();
        tx.edit::<TextInput>(qty).value("3");
        let secret = tx.create();
        tx.edit::<TextInput>(secret).secure(true).value("hunter2");
        tx.set_children(button, &[span, qty, secret]);
        // Inside a labelledby traversal, nested references are not followed again.
        let outer = tx.create();
        tx.edit::<TextInput>(outer);
        tx.edit::<Accessibility>(outer)
            .relations(labelled_by("btn"));
        tx.edit::<DebugId>(button).id("btn");
        tx.set_children(NodeId::ROOT, &[ext, button, outer]);
        tx.commit_into(&mut changes);
        (button, outer)
    };
    let tree = SemanticTree::new(&store);
    assert_eq!(tree.accessible_name(button), "External 3");
    assert_eq!(tree.accessible_name(outer), "ignored 3");
}

#[test]
fn password_values_never_reach_accessible_names_even_with_secure_cleared() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (button, labelled, labelled_container) = {
        let mut tx = store.tx();
        // `type="password"` with `secure` cleared (e.g. `secure_text_entry` removed).
        let password = |tx: &mut nve_store::Transaction<'_>| {
            let p = tx.create();
            tx.edit::<TextInput>(p)
                .input_kind(InputKind::Password)
                .secure(false)
                .value("hunter2");
            p
        };
        let button = tx.create();
        tx.edit::<Accessibility>(button)
            .role(Some(AriaRole::Button));
        let nested = password(&mut tx);
        let qty = tx.create();
        tx.edit::<TextInput>(qty).value("3");
        tx.set_children(button, &[nested, qty]);

        // A password field referenced directly by `aria-labelledby`.
        let direct = password(&mut tx);
        tx.edit::<DebugId>(direct).id("pw");
        let labelled = tx.create();
        tx.edit::<Accessibility>(labelled)
            .role(Some(AriaRole::Button))
            .label("fallback")
            .relations(labelled_by("pw"));

        // A container holding a password field, referenced by `aria-labelledby`.
        let container = tx.create();
        tx.edit::<DebugId>(container).id("box");
        tx.edit::<TextContent>(container).text("Secret:");
        let inside = password(&mut tx);
        tx.set_children(container, &[inside]);
        let labelled_container = tx.create();
        tx.edit::<Accessibility>(labelled_container)
            .role(Some(AriaRole::Button))
            .relations(labelled_by("box"));

        tx.set_children(
            NodeId::ROOT,
            &[button, direct, labelled, container, labelled_container],
        );
        tx.commit_into(&mut changes);
        (button, labelled, labelled_container)
    };
    let tree = SemanticTree::new(&store);
    for (id, expected) in [
        (button, "3"),
        (labelled, "fallback"),
        (labelled_container, "Secret:"),
    ] {
        let name = tree.accessible_name(id);
        assert!(
            !name.contains("hunter2"),
            "{id:?} leaked a password: {name:?}"
        );
        assert_eq!(name, expected);
    }
}

#[test]
fn open_modal_under_aria_hidden_ancestor_is_hidden_and_background_stays_inert() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let modal = {
        let mut tx = store.tx();
        let bg = tx.create();
        tx.edit::<Accessibility>(bg)
            .role(Some(AriaRole::Button))
            .label("Background");
        let wrap = tx.create();
        tx.edit::<Accessibility>(wrap).hidden(true);
        let modal = tx.create();
        tx.edit::<Overlay>(modal)
            .layer(OverlayLayer::Modal)
            .options(OverlayFlags::OPEN);
        let inner = tx.create();
        tx.edit::<Accessibility>(inner)
            .role(Some(AriaRole::Button))
            .label("Inside");
        tx.set_children(modal, &[inner]);
        tx.set_children(wrap, &[modal]);
        tx.set_children(NodeId::ROOT, &[bg, wrap]);
        tx.commit_into(&mut changes);
        modal
    };
    let tree = SemanticTree::new(&store);
    assert_eq!(tree.find_by_role(AriaRole::Button, "Inside"), None);
    assert_eq!(tree.find_by_role(AriaRole::Button, "Background"), None);
    assert_eq!(
        topmost_open_modal(&store, &StaticSemanticOracle, &mut Vec::new()),
        Some(modal)
    );
}
