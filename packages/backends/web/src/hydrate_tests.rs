//! Crate-internal hydration invariants (echo-suppression baselines, replay filtering) that need
//! `pub(crate)` backend state.

use nve_engine::StoreBackend;
use nve_store::{ChangeSet, NodeId, NodeStore};

use crate::WebBackend;
use nve_test_support::web_fixtures::SELECT_BASE_CASES;
use crate::hydrate_native_parse::parse_ssr_html_tree;

/// The headless parser derives every shared [`SELECT_BASE_CASES`] base value exactly as browsers
/// do (the live Chrome `nve_probe_select_hydration` E2E runs the same table).
#[test]
fn headless_select_base_value_matches_the_shared_browser_parity_table() {
    for case in SELECT_BASE_CASES {
        let html = format!(
            "<div data-nve-id=\"1\"><select data-nve-id=\"2\" {}>{}</select></div>",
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

/// A dirty adopted `<input>` keeps the user's pre-hydration value through the deferred commit;
/// the echo baseline must follow the 3-way resolved value, so typing the server value back
/// afterwards is a real edit (`TextChange`), not a swallowed echo.
#[test]
fn deferred_hydrated_control_keeps_echo_baseline_on_resolved_local_value() {
    let build = |store: &mut NodeStore, value: &str| {
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let input = tx.create();
        tx.set_children(NodeId::ROOT, &[input]);
        tx.edit::<nve_tables::tables::TextInput>(input).value(value);
        tx.commit_into(&mut changes);
        (input, changes)
    };
    let mut server_store = NodeStore::new();
    let (input, changes) = build(&mut server_store, "draft");
    let mut server = WebBackend::new();
    server.commit(&server_store, &changes).unwrap();
    let ssr = server.render_ssr(&server_store);

    let mut client = WebBackend::hydrate_from_ssr(&ssr);
    client.set_hydrated_dom_control_value(input, "user-edited");
    let mut client_store = NodeStore::new();
    let (client_input, changes) = build(&mut client_store, "draft");
    client.commit(&client_store, &changes).unwrap();
    assert_eq!(client.hydration_report().reconciled_dirty_controls, 1);
    assert_eq!(client.native_dom_control_value(client_input), Some("user-edited"));

    let mut sync = client.input_sync.borrow_mut();
    assert_eq!(
        sync.on_input_event(client_input, "user-edited".into(), false),
        None,
        "the reconciled local value is the baseline: re-reporting it is an echo"
    );
    assert_eq!(
        sync.on_input_event(client_input, "draft".into(), false),
        Some("draft".into()),
        "editing back to the server value must emit TextChange"
    );
}

#[test]
fn ssr_plugin_inner_html_emits_xxh64_hash_and_skips_redundant_writes() {
    use nve_store::{NveTable, TableSlot};
    use nve_tables::tables::DebugId;

    use crate::table_system::{should_write_inner_html, WebTableSystem};

    struct RawHtmlPlugin;
    impl WebTableSystem for RawHtmlPlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn write_ssr_inner(&self, store: &NodeStore, node: NodeId, out: &mut String) -> bool {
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
    let expected_hex = format!("{:016x}", nve_abi::xxh64(inner.as_bytes(), 0));
    let expected_attr = format!("data-nve-html-hash=\"{expected_hex}\"");
    assert!(ssr.html.contains(&expected_attr), "missing {expected_attr} in {}", ssr.html);
    assert!(ssr.html.contains(inner), "{}", ssr.html);

    // 1. Adopted SSR element with matching XXH64 hash skips DOM clobber on first commit.
    assert!(!should_write_inner_html(false, None, Some(&expected_hex), inner));
    // 2. Mismatching or malformed hash writes new inner HTML.
    assert!(should_write_inner_html(false, None, Some("0000000000000000"), inner));
    assert!(should_write_inner_html(false, None, Some("not-hex"), inner));
    assert!(should_write_inner_html(false, None, None, inner));
    // 3. Steady-state matching Rust mirror skips DOM write; changed HTML writes.
    assert!(!should_write_inner_html(false, Some(inner), None, inner));
    assert!(should_write_inner_html(false, Some(inner), None, "<span>changed</span>"));
    // 4. Retagged fresh element ALWAYS writes even when mirror or hash matched previously.
    assert!(should_write_inner_html(true, Some(inner), Some(&expected_hex), inner));
}
