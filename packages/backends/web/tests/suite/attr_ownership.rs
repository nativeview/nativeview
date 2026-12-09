//! Disjoint attribute ownership in SSR: a name a plugin emits is the plugin's, so the core copy of
//! that name (`data-slot`, `tabindex`, ARIA, `disabled`) is dropped instead of duplicated (the live
//! sync skips the same names; `packages/tools/web-dom-bench` checks both against each other).

use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{register_core_tables, Accessibility, DebugId, DragDrop, Interaction};

struct OwningPlugin;

impl WebTableSystem for OwningPlugin {
    fn slot(&self) -> TableSlot {
        DragDrop::slot()
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        out.push_str(" data-slot=\"plugin-slot\" TabIndex=\"5\" aria-label=\"plugin &quot;label&quot;\" disabled");
    }
}

#[test]
fn plugin_emitted_names_replace_the_core_copy() {
    register_core_tables();
    let mut store = NodeStore::new();
    let node = {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        let node = tx.create();
        tx.edit::<DragDrop>(node);
        tx.edit::<DebugId>(node).slot("core-slot").test_id("kept");
        tx.edit::<Accessibility>(node).label("core label").hint("kept hint");
        tx.edit::<Interaction>(node).focusable(true).disabled(true);
        tx.set_children(NodeId::ROOT, &[node]);
        let mut changes = nativeview_store::ChangeSet::default();
        tx.commit_into(&mut changes);
        node
    };
    let mut web = WebBackend::new();
    web.register_table_system(OwningPlugin);
    let html = web.render_ssr(&store).html;
    let open = format!("data-nv-id=\"{}\"", node.raw());
    let start = html.find(&open).expect("node rendered");
    let tag = &html[start..start + html[start..].find('>').expect("tag end")];
    for (needle, count) in [
        ("data-slot=", 1),
        ("data-slot=\"plugin-slot\"", 1),
        ("tabindex=", 1),
        ("TabIndex=\"5\"", 1),
        ("aria-label=", 1),
        ("disabled", 2), // the plugin's `disabled` + the core's `aria-disabled="true"`
        ("data-testid=\"kept\"", 1),
        ("aria-description=\"kept hint\"", 1),
    ] {
        let mut found = 0usize;
        let mut rest = tag.as_bytes();
        let nb = needle.as_bytes();
        while rest.len() >= nb.len() {
            if rest[..nb.len()].eq_ignore_ascii_case(nb) {
                found += 1;
                rest = &rest[nb.len()..];
            } else {
                rest = &rest[1..];
            }
        }
        assert_eq!(found, count, "{needle} in {tag}");
    }
}

#[test]
fn ssr_emits_data_slot_cleanly_and_escapes_unsafe_values() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = nativeview_store::ChangeSet::default();
    let (plain, empty, xss) = {
        let mut tx = store.tx();
        let _ = tx.create_at(NodeId::ROOT);
        let p = tx.create();
        let e = tx.create();
        let x = tx.create();
        tx.set_children(NodeId::ROOT, &[p, e, x]);
        tx.edit::<DebugId>(p).slot("button-root");
        tx.edit::<DebugId>(e).slot("");
        tx.edit::<DebugId>(x).slot("btn\" onclick=\"alert(1)\" <script> & '\0");
        tx.commit_into(&mut changes);
        (p, e, x)
    };

    let web = WebBackend::new();
    let html = web.render_ssr(&store).html;

    let tag_for = |id: NodeId| {
        let needle = format!("data-nv-id=\"{}\"", id.raw());
        html.split('<')
            .find(|seg| seg.contains(&needle))
            .and_then(|seg| seg.split('>').next())
            .unwrap_or_else(|| panic!("missing element for {needle}: {html}"))
            .to_owned()
    };

    let plain_tag = tag_for(plain);
    assert!(plain_tag.contains(" data-slot=\"button-root\""), "missing data-slot in {plain_tag}");
    assert!(!plain_tag.contains(" slot=\""), "must not emit HTML shadow-DOM slot attr in {plain_tag}");

    let empty_tag = tag_for(empty);
    assert!(!empty_tag.contains("data-slot"), "empty slot must be omitted in {empty_tag}");
    assert!(!empty_tag.contains(" slot="), "empty slot must not emit slot in {empty_tag}");

    let xss_tag = tag_for(xss);
    assert!(
        xss_tag.contains(
            " data-slot=\"btn&quot; onclick=&quot;alert(1)&quot; &lt;script&gt; &amp; &#39;\u{FFFD}\""
        ),
        "unsafe data-slot payload must be attribute-escaped: {xss_tag}"
    );
    assert!(!xss_tag.contains("onclick=\"alert"), "must never break out of attribute: {xss_tag}");
}
