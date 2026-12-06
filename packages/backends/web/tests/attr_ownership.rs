//! Disjoint attribute ownership in SSR: a name a plugin emits is the plugin's, so the core copy of
//! that name (`slot`, `tabindex`, ARIA, `disabled`) is dropped instead of duplicated (the live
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
        out.push_str(" slot=\"plugin-slot\" TabIndex=\"5\" aria-label=\"plugin &quot;label&quot;\" disabled");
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
        ("slot=", 1),
        ("slot=\"plugin-slot\"", 1),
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
