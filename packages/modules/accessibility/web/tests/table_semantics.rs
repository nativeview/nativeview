//! Web DOM & SSR tests for [`TableSemanticsWebSystem`] (`nativeview-accessibility-web`), covering
//! full 7-attribute SSR/DOM parity, dirty-word-gated mutations and clearing, node detach/remove,
//! zero-plugin graceful degradation, and `CountingAlloc` zero-alloc guarantees.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Mutex;

use nativeview_accessibility::{
    ALL_TABLE_SEMANTICS_ATTRS, AriaSortDirection, AriaTableIndex, TableSemantics,
};
use nativeview_accessibility_web::{
    install_accessibility_web, register_accessibility_web_tables, TableSemanticsWebSystem,
};
use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableSystem};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{register_core_tables, Accessibility, AriaRole, TextContent};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

static ALLOC_SERIAL: Mutex<()> = Mutex::new(());

fn plugin_attr(web: &WebBackend, id: NodeId, name: &str) -> Option<String> {
    web.renderer()
        .plugin_attrs(id)
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

#[test]
fn table_semantics_attrs_emit_identically_in_visitor_mirror_and_ssr_without_accessibility_row() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (full, defaults) = {
        let mut tx = store.tx();
        let full = tx.create();
        tx.edit::<TableSemantics>(full)
            .row_count(12)
            .col_count(5)
            .row_index(AriaTableIndex(3))
            .col_index(AriaTableIndex(2))
            .row_span(2)
            .col_span(4)
            .sort(Some(AriaSortDirection::Descending));

        let defaults = tx.create();
        tx.edit::<TableSemantics>(defaults)
            .row_count(0)
            .col_count(0)
            .row_index(AriaTableIndex::UNSET)
            .col_index(AriaTableIndex::UNSET)
            .row_span(1)
            .col_span(0)
            .sort(None);

        tx.set_children(NodeId::ROOT, &[full, defaults]);
        tx.commit_into(&mut changes);
        (full, defaults)
    };

    let mut visited = BTreeMap::new();
    store
        .try_row::<TableSemantics>(full)
        .expect("full row")
        .visit_aria_attrs(|name, val| {
            visited.insert(name, val.to_owned());
        });
    assert_eq!(visited.len(), ALL_TABLE_SEMANTICS_ATTRS.len());
    for (k, v) in [
        ("aria-rowcount", "12"),
        ("aria-colcount", "5"),
        ("aria-rowindex", "3"),
        ("aria-colindex", "2"),
        ("aria-rowspan", "2"),
        ("aria-colspan", "4"),
        ("aria-sort", "descending"),
    ] {
        assert_eq!(visited.get(k).map(String::as_str), Some(v), "mismatch for {k}");
    }

    let mut empty_visited = Vec::new();
    store
        .try_row::<TableSemantics>(defaults)
        .expect("defaults row")
        .visit_aria_attrs(|k, v| empty_visited.push((k, v.to_owned())));
    assert!(
        empty_visited.is_empty(),
        "0/1/None defaults must omit attrs: {empty_visited:?}"
    );

    let mut backend = WebBackend::new();
    install_accessibility_web(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    assert_eq!(backend.renderer().plugin_attrs(full).len(), ALL_TABLE_SEMANTICS_ATTRS.len());
    for (k, v) in &visited {
        assert_eq!(plugin_attr(&backend, full, k).as_deref(), Some(v.as_str()));
    }
    assert!(
        backend.renderer().plugin_attrs(defaults).is_empty(),
        "default TableSemantics row must emit zero mirror attrs"
    );

    let ssr = backend.render_ssr(&store);
    for (k, v) in &visited {
        let needle = format!("{k}=\"{v}\"");
        assert!(
            ssr.html.contains(&needle),
            "missing {needle} in SSR:\n{}",
            ssr.html
        );
    }
}

#[test]
fn table_semantics_dirty_word_mutations_clearing_detach_and_remove() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let cell = {
        let mut tx = store.tx();
        let cell = tx.create();
        tx.set_children(NodeId::ROOT, &[cell]);
        tx.edit::<TableSemantics>(cell)
            .row_count(10)
            .col_count(4)
            .row_index(AriaTableIndex(2))
            .col_index(AriaTableIndex(3))
            .row_span(2)
            .col_span(3)
            .sort(Some(AriaSortDirection::Ascending));
        tx.commit_into(&mut changes);
        cell
    };

    let mut web = WebBackend::new();
    register_accessibility_web_tables(web.table_registry_mut());
    web.commit(&store, &changes).expect("initial commit");

    assert_eq!(plugin_attr(&web, cell, "aria-rowcount").as_deref(), Some("10"));
    assert_eq!(plugin_attr(&web, cell, "aria-colcount").as_deref(), Some("4"));
    assert_eq!(plugin_attr(&web, cell, "aria-rowindex").as_deref(), Some("2"));
    assert_eq!(plugin_attr(&web, cell, "aria-colindex").as_deref(), Some("3"));
    assert_eq!(plugin_attr(&web, cell, "aria-rowspan").as_deref(), Some("2"));
    assert_eq!(plugin_attr(&web, cell, "aria-colspan").as_deref(), Some("3"));
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("ascending"));

    // Mutate only sort -> updates aria-sort while leaving unrelated words untouched.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell)
            .sort(Some(AriaSortDirection::Other));
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("sort mutation");
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("other"));
    assert_eq!(plugin_attr(&web, cell, "aria-rowcount").as_deref(), Some("10"));

    // Explicit AriaSortDirection::None still emits aria-sort="none"; None removes it.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell)
            .sort(Some(AriaSortDirection::None));
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("sort=none");
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("none"));

    // Clear spans (<= 1), counts/indices (0), and sort (None) -> removes every attr.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell)
            .row_count(0)
            .col_count(0)
            .row_index(AriaTableIndex::UNSET)
            .col_index(AriaTableIndex::UNSET)
            .row_span(1)
            .col_span(0)
            .sort(None);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("clear fields");
    assert!(
        web.renderer().plugin_attrs(cell).is_empty(),
        "clearing all fields must remove all 7 mirror attrs: {:?}",
        web.renderer().plugin_attrs(cell)
    );

    // Re-populate then detach TableSemantics -> removes every attr cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell)
            .row_index(AriaTableIndex(5))
            .col_span(2)
            .sort(Some(AriaSortDirection::Descending));
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("re-populate");
    assert_eq!(plugin_attr(&web, cell, "aria-rowindex").as_deref(), Some("5"));
    assert_eq!(plugin_attr(&web, cell, "aria-colspan").as_deref(), Some("2"));
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("descending"));

    {
        let mut tx = store.tx();
        tx.detach::<TableSemantics>(cell);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("detach");
    assert!(web.renderer().plugin_attrs(cell).is_empty());

    // Re-attach then remove node -> remove_node leaves zero stale mirror attrs.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell).row_count(8);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("re-attach");
    assert_eq!(plugin_attr(&web, cell, "aria-rowcount").as_deref(), Some("8"));

    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(cell);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("remove node");
    assert!(web.renderer().plugin_attrs(cell).is_empty());
}

#[test]
fn web_backend_without_table_semantics_web_system_degrades_gracefully() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let cell = {
        let mut tx = store.tx();
        let cell = tx.create();
        tx.set_children(NodeId::ROOT, &[cell]);
        tx.edit::<Accessibility>(cell).role(Some(AriaRole::ColumnHeader));
        tx.edit::<TableSemantics>(cell)
            .row_index(AriaTableIndex(1))
            .col_index(AriaTableIndex(2))
            .col_span(2)
            .sort(Some(AriaSortDirection::Ascending));
        tx.edit::<TextContent>(cell).text("Name");
        tx.commit_into(&mut changes);
        cell
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes)
        .expect("commit without TableSemanticsWebSystem");
    assert!(web.renderer().plugin_attrs(cell).is_empty());
    let ssr = web.render_ssr(&store).html;
    assert!(ssr.contains("role=\"columnheader\""), "core ARIA still renders: {ssr}");
    assert!(ssr.contains("Name"), "text content still renders: {ssr}");
    for attr in ALL_TABLE_SEMANTICS_ATTRS {
        assert!(
            !ssr.contains(attr),
            "unregistered TableSemantics must not emit `{attr}`: {ssr}"
        );
    }
}

#[test]
fn table_semantics_web_system_write_ssr_attrs_is_zero_alloc_on_preallocated_buffer() {
    let _guard = ALLOC_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let v = black_box(vec![1u8; 64]);
        assert_eq!(v.len(), 64);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 alloc");

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (full, plain) = {
        let mut tx = store.tx();
        let full = tx.create();
        let plain = tx.create();
        tx.set_children(NodeId::ROOT, &[full, plain]);
        tx.edit::<TableSemantics>(full)
            .row_count(100)
            .col_count(8)
            .row_index(AriaTableIndex(42))
            .col_index(AriaTableIndex(3))
            .row_span(2)
            .col_span(4)
            .sort(Some(AriaSortDirection::Ascending));
        tx.commit_into(&mut changes);
        (full, plain)
    };

    let mut buf = String::with_capacity(512);
    let sys = TableSemanticsWebSystem::new();
    let (_, allocs) = count_allocs(|| {
        for id in [full, plain] {
            buf.clear();
            sys.write_ssr_attrs(&store, id, None, &mut buf);
            black_box(buf.len());
        }
    });
    assert_eq!(
        allocs, 0,
        "TableSemanticsWebSystem::write_ssr_attrs must perform 0 heap allocations into a preallocated buffer"
    );

    buf.clear();
    sys.write_ssr_attrs(&store, full, None, &mut buf);
    for needle in [
        "aria-rowcount=\"100\"",
        "aria-colcount=\"8\"",
        "aria-rowindex=\"42\"",
        "aria-colindex=\"3\"",
        "aria-rowspan=\"2\"",
        "aria-colspan=\"4\"",
        "aria-sort=\"ascending\"",
    ] {
        assert!(buf.contains(needle), "missing {needle} in buf={buf}");
    }
}

#[test]
fn table_semantics_dirty_word_gating_skipped_changeset_and_sync_all_masks() {
    assert_eq!(
        TableSemanticsWebSystem::new().capabilities(),
        WebTableCaps::SSR_ATTRS,
        "stateless TableSemanticsWebSystem must not opt into REMOVE_NODE"
    );

    register_core_tables();
    let mut store = NodeStore::new();
    let mut init = ChangeSet::default();
    let cell = {
        let mut tx = store.tx();
        let cell = tx.create();
        tx.set_children(NodeId::ROOT, &[cell]);
        tx.edit::<TableSemantics>(cell)
            .row_count(10)
            .col_count(4)
            .row_index(AriaTableIndex(2))
            .col_index(AriaTableIndex(3))
            .row_span(2)
            .col_span(3)
            .sort(Some(AriaSortDirection::Ascending));
        tx.commit_into(&mut init);
        cell
    };

    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    web.commit(&store, &init).expect("initial commit");
    assert_eq!(plugin_attr(&web, cell, "aria-rowcount").as_deref(), Some("10"));
    assert_eq!(plugin_attr(&web, cell, "aria-colspan").as_deref(), Some("3"));
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("ascending"));

    // Mutate `row_count` and `col_span` in the store WITHOUT committing that ChangeSet to `web`.
    // A subsequent `sort`-only commit must only rewrite `aria-sort` (proving dirty-word gating).
    let mut skipped = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell).row_count(99).col_span(5);
        tx.commit_into(&mut skipped);
    }

    let mut sort_cs = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell)
            .sort(Some(AriaSortDirection::Descending));
        tx.commit_into(&mut sort_cs);
    }
    web.commit(&store, &sort_cs).expect("sort-only commit");
    assert_eq!(plugin_attr(&web, cell, "aria-sort").as_deref(), Some("descending"));
    assert_eq!(
        plugin_attr(&web, cell, "aria-rowcount").as_deref(),
        Some("10"),
        "sort-only commit must not rewrite unrelated aria-rowcount word"
    );
    assert_eq!(
        plugin_attr(&web, cell, "aria-colspan").as_deref(),
        Some("3"),
        "sort-only commit must not rewrite unrelated aria-colspan word"
    );

    // `dirty_words == 0` triggers sync_all, flushing the previously skipped words.
    let mut zero_mask_cs = sort_cs.clone();
    let ts_slot = TableSemantics::slot();
    let tc = zero_mask_cs
        .tables
        .iter_mut()
        .find(|t| t.slot == ts_slot)
        .expect("TableSemantics TableChanges");
    tc.masks.fill(0);
    web.commit(&store, &zero_mask_cs).expect("dirty_words == 0 full sync");
    assert_eq!(plugin_attr(&web, cell, "aria-rowcount").as_deref(), Some("99"));
    assert_eq!(plugin_attr(&web, cell, "aria-colspan").as_deref(), Some("5"));

    // Mutate `col_count` and `row_span` in another skipped ChangeSet, then verify `u32::MAX` syncs all.
    {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell).col_count(12).row_span(4);
        tx.commit_into(&mut skipped);
    }
    let mut max_mask_cs = sort_cs;
    let tc_max = max_mask_cs
        .tables
        .iter_mut()
        .find(|t| t.slot == ts_slot)
        .expect("TableSemantics TableChanges");
    tc_max.masks.fill(u32::MAX);
    web.commit(&store, &max_mask_cs).expect("dirty_words == u32::MAX full sync");
    assert_eq!(plugin_attr(&web, cell, "aria-colcount").as_deref(), Some("12"));
    assert_eq!(plugin_attr(&web, cell, "aria-rowspan").as_deref(), Some("4"));
}

#[test]
fn table_semantics_web_system_warm_dirty_commit_is_zero_alloc() {
    let _guard = ALLOC_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let cell = {
        let mut tx = store.tx();
        let cell = tx.create();
        tx.set_children(NodeId::ROOT, &[cell]);
        tx.edit::<TableSemantics>(cell)
            .row_count(64)
            .col_count(6)
            .row_index(AriaTableIndex(1))
            .col_index(AriaTableIndex(1))
            .sort(Some(AriaSortDirection::Descending));
        tx.commit_into(&mut changes);
        cell
    };

    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    web.commit(&store, &changes).expect("initial commit");

    // Prime steady-state buffers (ChangeSet + mirror String capacity on `aria-sort`).
    for dir in [AriaSortDirection::Ascending, AriaSortDirection::Descending] {
        let mut tx = store.tx();
        tx.edit::<TableSemantics>(cell).sort(Some(dir));
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("prime commit");
    }

    let (_, allocs) = count_allocs(|| {
        for i in 0..8u32 {
            let dir = if i % 2 == 0 {
                AriaSortDirection::Ascending
            } else {
                AriaSortDirection::Descending
            };
            {
                let mut tx = store.tx();
                tx.edit::<TableSemantics>(cell).sort(Some(dir));
                tx.commit_into(&mut changes);
            }
            let applied = web.commit(&store, &changes).expect("warm dirty commit");
            black_box(applied);
        }
    });
    assert_eq!(
        allocs, 0,
        "warm dirty-word TableSemanticsWebSystem commit must perform 0 heap allocations"
    );
}
