//! Edge cases: structural `test_id` lookups, duplicate DOM ids, `aria-hidden` modals, Unicode
//! case-insensitive matching, and AccName name-from-content recursion.

use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::{TestIdError, TestIdExt};
use nativeview_engine::semantics::{StaticSemanticOracle, topmost_open_modal};
use nativeview_engine::semantics_query::{SemanticTree, TextMatch};
use nativeview_tables::tables::{
    Accessibility, AriaRelations, AriaRole, DebugId, Display, Layout, Overlay, OverlayFlags,
    OverlayLayer, TextContent, Visibility, Visual, register_core_tables,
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
        Err(TestIdError::MultipleMatches { matches, .. }) if matches == [first_dup, second_dup]
    ));
    assert!(matches!(
        tree.get_by_test_id("missing"),
        Err(TestIdError::NotFound { .. })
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
        tx.edit::<Accessibility>(input)
            .role(Some(AriaRole::TextBox))
            .relations(labelled_by("lbl").as_ref());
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
        tx.edit::<Accessibility>(span).relations(labelled_by("ext").as_ref());
        let qty = tx.create();
        tx.edit::<TextContent>(qty).text("3");
        tx.set_children(button, &[span, qty]);
        // Inside a labelledby traversal, nested references are not followed again.
        let outer = tx.create();
        tx.edit::<Accessibility>(outer)
            .role(Some(AriaRole::TextBox))
            .relations(labelled_by("btn").as_ref());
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

#[test]
fn open_overlay_inside_paragraph_never_joins_its_text_or_accessible_name() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (para, link, card, card_text) = {
        let mut tx = store.tx();
        let [p, before, link, label, card, card_text, after] = [(); 7].map(|_| tx.create());
        tx.set_children(NodeId::ROOT, &[p]);
        tx.set_children(p, &[before, link, after]);
        tx.set_children(link, &[label, card]);
        tx.set_children(card, &[card_text]);
        tx.edit::<TextContent>(p).text("");
        tx.edit::<TextContent>(before).text("and ");
        tx.edit::<Accessibility>(link).role(Some(AriaRole::Link));
        tx.edit::<TextContent>(label).text("MemoryCameraBackend");
        tx.edit::<TextContent>(after).text(", without");
        tx.edit::<Overlay>(card).layer(OverlayLayer::Popover).options(OverlayFlags::OPEN);
        tx.edit::<Accessibility>(card).role(Some(AriaRole::Tooltip));
        tx.edit::<TextContent>(card_text).text("Quick doc");
        tx.commit_into(&mut changes);
        (p, link, card, card_text)
    };
    let tree = SemanticTree::new(&store);
    assert_eq!(tree.find_by_text("and MemoryCameraBackend, without"), Some(para));
    assert_eq!(tree.find_by_text(TextMatch::Contains("Quick")), Some(card_text));
    assert_eq!(tree.accessible_name(link), "MemoryCameraBackend");
    assert_eq!(tree.accessible_name(card), "Quick doc", "the card still names itself");

    // Without the overlay table the card's content is ordinary inline content again.
    let mut tx = store.tx();
    tx.detach::<Overlay>(card);
    tx.commit_into(&mut changes);
    let tree = SemanticTree::new(&store);
    assert_eq!(tree.find_by_text("and MemoryCameraBackendQuick doc, without"), Some(para));
    assert_eq!(tree.accessible_name(link), "MemoryCameraBackendQuick doc");
}

#[test]
fn visit_by_role_2000_nodes_with_aria_labelledby_allocates_zero_bytes() {
    use core::hint::black_box;
    use core::ops::ControlFlow;
    use nativeview_engine::semantics::SemanticScratch;
    use nativeview_engine::semantics_query::{RoleQuery, SemanticTree, TextMatch};
    use nativeview_tables::tables::{
        Accessibility, AriaRelations, AriaRole, DebugId, Display, Layout as LayoutTable, TextContent,
    };
    use nativeview_test_support::count_allocs;

    register_core_tables();

    let (_, probe_allocs) = count_allocs(|| black_box(vec![42u8; 64]));
    assert!(
        probe_allocs >= 1,
        "CountingAlloc positive control probe must record real allocations"
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let target_btn = {
        let mut tx = store.tx();
        let mut children = Vec::with_capacity(2_000);
        let mut target = NodeId::NULL;
        for i in 0..2_000usize {
            let n = tx.create();
            if i % 10 == 0 {
                tx.edit::<DebugId>(n).id(&format!("lbl-{i}"));
                tx.edit::<LayoutTable>(n).display(Display::None);
                tx.edit::<TextContent>(n).text(&format!("Action Label {i}"));
            } else if i % 10 == 1 {
                let lbl_ref = format!("lbl-{}", i - 1);
                tx.edit::<Accessibility>(n)
                    .role(Some(AriaRole::Button))
                    .relations(Some(&AriaRelations {
                        labelled_by: lbl_ref,
                        ..Default::default()
                    }));
                if i == 1_991 {
                    target = n;
                }
            } else {
                tx.edit::<TextContent>(n).text("Filler text");
            }
            children.push(n);
        }
        tx.set_children(NodeId::ROOT, &children);
        tx.commit_into(&mut changes);
        target
    };
    assert!(!target_btn.is_null());

    let mut scratch = SemanticScratch::new();
    let query = RoleQuery::new(AriaRole::Button).name(TextMatch::Exact("Action Label 1990"));
    let mut warmed = None;
    SemanticTree::new(&store).visit_by_role(query, &mut scratch, |id| {
        warmed = Some(id);
        ControlFlow::Break(())
    });
    assert_eq!(warmed, Some(target_btn));

    let (matched, allocs) = count_allocs(|| {
        let mut found = None;
        for _ in 0..8 {
            found = None;
            SemanticTree::new(black_box(&store)).visit_by_role(
                black_box(query),
                &mut scratch,
                |id| {
                    found = Some(id);
                    ControlFlow::Break(())
                },
            );
        }
        found
    });
    assert_eq!(matched, Some(target_btn));
    assert_eq!(
        allocs, 0,
        "steady-state visit_by_role over 2,000 nodes with aria-labelledby must allocate 0 bytes"
    );
}
