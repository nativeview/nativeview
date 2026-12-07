//! Tests for `WebTableCaps::DECORATION` (`WebSystemCommitCtx` trailing decoration ownership,
//! child-reconciliation stability, leaf + non-leaf hydration skipping, multi-slot isolation,
//! SSR omission, and automatic cleanup on detach / node removal).

use nativeview_backend_web::{
    WebStoreRenderer, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
#[cfg(all(feature = "ssr", feature = "hydrate", not(target_arch = "wasm32")))]
use nativeview_backend_web::{WebBackend, DECORATION_ATTR};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::TextContent;

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "web.test.deco_a", storage = "sparse")]
struct DecoA {
    #[effect(paint)]
    enabled: bool,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "web.test.deco_b", storage = "sparse")]
struct DecoB {
    #[effect(paint)]
    enabled: bool,
}

struct DecoSysA;
impl WebTableSystem for DecoSysA {
    fn slot(&self) -> TableSlot {
        DecoA::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::DECORATION | WebTableCaps::REMOVE_NODE
    }
    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty: u32,
    ) {
        if store.try_row::<DecoA>(node).is_some_and(|r| r.enabled()) {
            #[cfg(not(target_arch = "wasm32"))]
            ctx.set_decoration_mirror(node, "label[data-nv-haptic]");
        } else {
            ctx.clear_decoration(node);
        }
    }
}

struct DecoSysB;
impl WebTableSystem for DecoSysB {
    fn slot(&self) -> TableSlot {
        DecoB::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::DECORATION
    }
    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty: u32,
    ) {
        if store.try_row::<DecoB>(node).is_some_and(|r| r.enabled()) {
            #[cfg(not(target_arch = "wasm32"))]
            ctx.set_decoration_mirror(node, "span[data-nv-badge]");
        } else {
            ctx.clear_decoration(node);
        }
    }
}

#[test]
fn decoration_survives_child_mutations_and_cleans_up_per_slot_on_detach_and_remove() {
    let mut store = NodeStore::new();
    let mut renderer = WebStoreRenderer::new()
        .with_table_system(DecoSysA)
        .with_table_system(DecoSysB);
    let mut changes = ChangeSet::default();

    // Create host node with both decorations + child A.
    let (host, c1, c2) = {
        let mut tx = store.tx();
        let host = tx.create();
        let c1 = tx.create();
        let c2 = tx.create();
        tx.edit::<TextContent>(c1).text("first");
        tx.edit::<TextContent>(c2).text("second");
        tx.edit::<DecoA>(host).enabled(true);
        tx.edit::<DecoB>(host).enabled(true);
        tx.set_children(host, &[c1]);
        tx.set_children(NodeId::ROOT, &[host]);
        tx.commit_into(&mut changes);
        (host, c1, c2)
    };
    renderer.commit(&store, &changes).unwrap();
    assert!(renderer.has_plugin_decorations(host));
    assert_eq!(
        renderer.plugin_decoration_tags(host),
        vec!["label[data-nv-haptic]", "span[data-nv-badge]"]
    );

    // Mutate children (append, reorder, clear): decorations MUST survive intact.
    for next_children in [&[c1, c2][..], &[c2, c1][..], &[][..], &[c1][..]] {
        let mut tx = store.tx();
        tx.set_children(host, next_children);
        tx.commit_into(&mut changes);
        renderer.commit(&store, &changes).unwrap();
        assert_eq!(
            renderer.plugin_decoration_tags(host),
            vec!["label[data-nv-haptic]", "span[data-nv-badge]"],
            "decorations must survive child reconciliation"
        );
    }

    // Detaching DecoA cleans up ONLY DecoA's decoration, preserving DecoB's.
    {
        let mut tx = store.tx();
        tx.detach::<DecoA>(host);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert_eq!(renderer.plugin_decoration_tags(host), vec!["span[data-nv-badge]"]);

    // Removing host clears remaining decoration state cleanly.
    {
        let mut tx = store.tx();
        tx.remove(host);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).unwrap();
    assert!(!renderer.has_plugin_decorations(host));
    assert!(renderer.plugin_decoration_tags(host).is_empty());
}

#[cfg(all(feature = "ssr", feature = "hydrate", not(target_arch = "wasm32")))]
#[test]
fn hydration_skips_data_nv_decoration_on_both_leaf_and_non_leaf_elements_and_ssr_omits_it() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (leaf_btn, parent_btn, label_child) = {
        let mut tx = store.tx();
        let leaf_btn = tx.create();
        let parent_btn = tx.create();
        let label_child = tx.create();
        tx.edit::<DecoA>(leaf_btn).enabled(true);
        tx.edit::<DecoA>(parent_btn).enabled(true);
        tx.edit::<TextContent>(label_child).text("Tap me");
        tx.set_children(parent_btn, &[label_child]);
        tx.set_children(NodeId::ROOT, &[leaf_btn, parent_btn]);
        tx.commit_into(&mut changes);
        (leaf_btn, parent_btn, label_child)
    };

    // 1. SSR output never contains `data-nv-decoration`.
    let mut ssr_backend = WebBackend::new();
    ssr_backend.register_table_system(DecoSysA);
    ssr_backend.commit(&store, &changes).unwrap();
    let ssr_html = ssr_backend.render_ssr_document(&store, &Default::default());
    assert!(
        !ssr_html.contains(DECORATION_ATTR),
        "SSR HTML must never emit `{DECORATION_ATTR}`: {ssr_html}"
    );

    // 2. Inject trailing `data-nv-decoration` children into BOTH a leaf and a non-leaf element
    //    in the SSR HTML and verify positional hydration skips both with 0 mismatches.
    let deco_html = format!(
        r#"<label {DECORATION_ATTR} aria-hidden="true"><input type="checkbox" switch tabindex="-1"></label>"#
    );
    let leaf_marker = format!(r#"data-nv-id="{}" class="nv"></div>"#, leaf_btn.raw());
    assert!(ssr_html.contains(&leaf_marker), "expected leaf marker in {ssr_html}");
    let mut mutated = ssr_html.replacen(
        &leaf_marker,
        &format!(r#"data-nv-id="{}" class="nv">{deco_html}</div>"#, leaf_btn.raw()),
        1,
    );
    let child_close = format!(r#"data-nv-id="{}" class="nv">Tap me</span>"#, label_child.raw());
    assert!(mutated.contains(&child_close), "expected child marker in {mutated}");
    mutated = mutated.replacen(&child_close, &format!("{child_close}{deco_html}"), 1);

    let mut hydrated = WebBackend::hydrate_from_streaming_html(&mutated);
    hydrated.register_table_system(DecoSysA);
    hydrated.commit(&store, &changes).unwrap();
    let report = hydrated.hydration_report();
    assert!(
        report.is_clean(),
        "hydration must ignore `{DECORATION_ATTR}` on both leaf and non-leaf elements: {:?}",
        report.mismatches
    );
    assert!(hydrated.renderer().has_plugin_decorations(leaf_btn));
    assert!(hydrated.renderer().has_plugin_decorations(parent_btn));
}
