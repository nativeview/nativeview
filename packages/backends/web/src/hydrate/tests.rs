//! Crate-internal hydration invariants (echo-suppression baselines, replay filtering) that need
//! `pub(crate)` backend state.

use nativeview_store::{ChangeSet, NodeId, NodeStore};

use crate::WebBackend;
use nativeview_test_support::web_fixtures::SELECT_BASE_CASES;
use crate::hydrate_native_parse::parse_ssr_html_tree;

/// The headless parser derives every shared [`SELECT_BASE_CASES`] base value exactly as browsers
/// do (the live Chrome `nv_probe_select_hydration` E2E runs the same table).
#[test]
fn headless_select_base_value_matches_the_shared_browser_parity_table() {
    for case in SELECT_BASE_CASES {
        let html = format!(
            "<div data-nv-id=\"1\"><select data-nv-id=\"2\" {}>{}</select></div>",
            case.attrs, case.options
        );
        let tree = parse_ssr_html_tree(&html);
        let select = tree
            .arena
            .iter()
            .find(|n| n.tag == "select")
            .expect("select parsed");
        assert_eq!(
            select.base_control_value.as_deref(),
            Some(case.expected),
            "{case:?}"
        );
        assert_eq!(
            select.live_control_value.as_deref(),
            Some(case.expected),
            "{case:?}"
        );
    }
}

#[test]
fn ssr_plugin_inner_html_emits_xxh64_hash_and_skips_redundant_writes() {
    use nativeview_store::{NvTable, TableSlot};
    use nativeview_tables::tables::DebugId;

    use crate::table_system::{parse_ssr_inner_hash, should_write_inner_html, WebTableSystem};

    struct RawHtmlPlugin;
    impl WebTableSystem for RawHtmlPlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) -> bool {
            let Some(row) = store.try_row::<DebugId>(node) else {
                return false;
            };
            if row.slot().is_empty() {
                return false;
            }
            out.push_str(row.slot());
            true
        }
    }

    let inner = "<button type=\"button\">Keep Focus</button>";
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let host = tx.create();
    tx.set_children(NodeId::ROOT, &[host]);
    tx.edit::<DebugId>(host).slot(inner);
    tx.commit_into(&mut ChangeSet::default());

    let mut web = WebBackend::new();
    web.register_table_system(RawHtmlPlugin);
    let ssr = web.render_ssr(&store);
    let expected_hex = format!("{:016x}", nativeview_abi::xxh64(inner.as_bytes(), 0));
    let expected_attr = format!("data-nv-html-hash=\"{expected_hex}\"");
    assert!(ssr.html.contains(&expected_attr), "missing {expected_attr} in {}", ssr.html);
    assert!(ssr.html.contains(inner), "{}", ssr.html);

    let expected = parse_ssr_inner_hash(&expected_hex);
    // 1. Adopted SSR element with matching XXH64 hash skips DOM clobber on first commit.
    assert!(!should_write_inner_html(false, None, Some(expected), inner));
    // 2. Mismatching or malformed hash writes new inner HTML.
    assert!(should_write_inner_html(false, None, Some(parse_ssr_inner_hash("0000000000000000")), inner));
    assert!(should_write_inner_html(false, None, Some(parse_ssr_inner_hash("not-hex")), inner));
    assert!(should_write_inner_html(false, None, None, inner));
    // 3. Steady-state matching Rust mirror skips DOM write; changed HTML writes.
    assert!(!should_write_inner_html(false, Some(inner), None, inner));
    assert!(should_write_inner_html(false, Some(inner), None, "<span>changed</span>"));
    // 4. Retagged fresh element ALWAYS writes even when mirror or hash matched previously.
    assert!(should_write_inner_html(true, Some(inner), Some(expected), inner));
}

#[test]
fn reconcile_control_value_covers_all_three_way_prefer_local_cases() {
    use super::reconcile_control_value;

    // 1. Clean: neither local nor incoming diverged from SSR base.
    assert_eq!(reconcile_control_value("init", "init", "init"), ("init", false));
    // 2. LocalOnlyDirty: user typed before hydration; preserve local & emit upstream.
    assert_eq!(reconcile_control_value("init", "typed", "init"), ("typed", true));
    // 3. IncomingOnly: client updated default while user did not touch DOM.
    assert_eq!(reconcile_control_value("init", "init", "client"), ("client", false));
    // 4. Converged: both sides moved to the same value; no upstream event needed.
    assert_eq!(reconcile_control_value("init", "same", "same"), ("same", false));
    // 5. Conflict (PreferLocal): both diverged differently; user input wins & emits upstream.
    assert_eq!(reconcile_control_value("init", "typed", "client"), ("typed", true));
}

#[test]
fn custom_element_adoption_matches_only_whole_server_tokens() {
    let classes = "nv n01234567 card sm:w-1/2 bientôt 🟢";
    let hash = nativeview_abi::xxh64(classes.as_bytes(), 0);
    assert_eq!(super::server_class_prefix(classes, hash), Some(classes));
    for separator in [' ', '\t', '\n', '\x0c', '\r'] {
        assert_eq!(
            super::server_class_prefix(&format!("{classes}{separator}hydrated local"), hash),
            Some(classes),
            "separator {separator:?}",
        );
    }
    for suffix in ["-extra", "\x0bhydrated", "\u{a0}hydrated"] {
        assert_eq!(super::server_class_prefix(&format!("{classes}{suffix}"), hash), None);
    }
    assert_eq!(super::server_class_prefix("nv card different", hash), None);
}

#[test]
fn server_plugin_children_cannot_supply_a_client_identity() {
    let tree = parse_ssr_html_tree(
        r#"<div data-nv-id="1" data-nv-html-hash="0000000000000001"><div data-nv-id="2">raw</div></div>"#,
    );
    let root = tree.root_idx.unwrap();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let child = tx.create();
    tx.set_children(NodeId::ROOT, &[child]);
    tx.commit_into(&mut ChangeSet::default());
    let mut report = super::HydrationReport::default();
    let pairing = super::pair_ssr_dom(&tree, root, &store, WebBackend::new().table_registry(), None, &mut report);
    assert_eq!(pairing.released, [root]);
    assert_eq!(pairing.adopted, [(NodeId::ROOT, root)]);
    assert_eq!(report.replaced_nodes, 1);
    assert_eq!(report.mismatches[0].node_id, child);
}
