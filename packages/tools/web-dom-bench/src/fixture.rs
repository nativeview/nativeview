//! Store, mount and DOM-assertion helpers shared by the benchmark and the edge-case probe.

use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Transaction};
use nativeview_tables::tables::{register_core_tables, Accessibility, TextContent};
use nativeview_web_html::register_web_html_tables;

pub(crate) type Probe<T = ()> = Result<T, String>;

pub(crate) fn check(ok: bool, what: impl FnOnce() -> String) -> Probe {
    if ok { Ok(()) } else { Err(what()) }
}

pub(crate) fn document() -> Probe<web_sys::Document> {
    web_sys::window().and_then(|w| w.document()).ok_or_else(|| "missing document".to_owned())
}

/// A new `<div>` appended to `<body>` (connected, so focus/scroll/overlay paths run as in an app).
pub(crate) fn append_host() -> Probe<web_sys::Element> {
    let doc = document()?;
    let host = doc.create_element("div").map_err(|_| "create host")?;
    doc.body().ok_or("missing body")?.append_child(&host).map_err(|_| "append host")?;
    Ok(host)
}

pub(crate) fn new_store() -> NodeStore {
    register_core_tables();
    register_web_html_tables();
    NodeStore::new()
}

/// Runs `build` in one transaction (ignoring its result) and returns the change set.
pub(crate) fn transact<R>(store: &mut NodeStore, build: impl FnOnce(&mut Transaction<'_>) -> R) -> ChangeSet {
    let mut tx = store.tx();
    let _ = build(&mut tx);
    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    changes
}

pub(crate) fn commit<R>(web: &mut WebBackend, store: &mut NodeStore, build: impl FnOnce(&mut Transaction<'_>) -> R) -> Probe {
    let changes = transact(store, build);
    web.commit(store, &changes).map(|_| ()).map_err(|e| format!("commit: {e:?}"))
}

pub(crate) fn own_text(store: &NodeStore, id: NodeId) -> &str {
    store.try_row::<TextContent>(id).map_or("", |t| t.text())
}

/// Asserts `el` renders `id`'s own text: the whole `textContent` of a leaf, else exactly one
/// leading text node (none when empty) before the first element child.
pub(crate) fn check_own_text(store: &NodeStore, id: NodeId, el: &web_sys::Element) -> Probe {
    let want = own_text(store, id);
    if store.children(id).is_empty() {
        let got = el.text_content().unwrap_or_default();
        return check(got == want, || format!("{id:?} textContent {got:?} != {want:?}"));
    }
    let first = el.first_child();
    let first_el: Option<web_sys::Node> = el.first_element_child().map(Into::into);
    if want.is_empty() {
        return check(first == first_el, || format!("{id:?} has a stray node before its first element child"));
    }
    let lead = first.ok_or_else(|| format!("{id:?} has no children"))?;
    check(lead.node_type() == web_sys::Node::TEXT_NODE, || format!("{id:?} first child is not a text node"))?;
    let got = lead.node_value().unwrap_or_default();
    check(got == want, || format!("{id:?} leading text {got:?} != {want:?}"))?;
    check(lead.next_sibling() == first_el, || format!("{id:?} has more than one leading text node"))
}

/// Asserts every bench row (children of the mount's root element) against the store.
pub(crate) fn verify_rows(host: &web_sys::Element, store: &NodeStore, rows: &[NodeId]) -> Probe {
    let root = host.first_element_child().ok_or("missing root element")?;
    let mut cur = root.first_element_child();
    for (i, &row) in rows.iter().enumerate() {
        let el = cur.ok_or_else(|| format!("missing row {i}"))?;
        check_own_text(store, row, &el)?;
        if let Some(&child) = store.children(row).first() {
            let child_el = el.first_element_child().ok_or_else(|| format!("row {i} lost its child"))?;
            check_own_text(store, child, &child_el)?;
        }
        let label = store.try_row::<Accessibility>(row).map_or("", |a| a.label());
        let got = el.get_attribute("aria-label").unwrap_or_default();
        check(got == label, || format!("row {i} aria-label {got:?} != {label:?}"))?;
        cur = el.next_element_sibling();
    }
    check(cur.is_none(), || "extra row elements".to_owned())
}
