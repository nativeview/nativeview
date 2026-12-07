//! Web DOM & SSR tests for [`SetSemanticsWebSystem`] (`nativeview-accessibility-web`), covering
//! SSR/DOM parity, dirty-word-gated mutations and clearing (`pos=0` / `size=0`), node detach/remove,
//! zero-plugin graceful degradation, and `CountingAlloc` zero-alloc guarantees.

use std::collections::BTreeMap;
use std::hint::black_box;
use std::sync::Mutex;

use nativeview_accessibility::{ALL_SET_SEMANTICS_ATTRS, SetSemantics};
use nativeview_accessibility_web::{
    install_accessibility_web, register_accessibility_web_tables, SetSemanticsWebSystem,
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
fn set_semantics_attrs_emit_identically_in_visitor_mirror_and_ssr_without_accessibility_row() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (full, defaults) = {
        let mut tx = store.tx();
        let full = tx.create();
        tx.edit::<SetSemantics>(full).pos_in_set(3).set_size(12);

        let defaults = tx.create();
        tx.edit::<SetSemantics>(defaults).pos_in_set(0).set_size(0);

        tx.set_children(NodeId::ROOT, &[full, defaults]);
        tx.commit_into(&mut changes);
        (full, defaults)
    };

    let mut visited = BTreeMap::new();
    store
        .try_row::<SetSemantics>(full)
        .expect("full row")
        .visit_aria_attrs(|name, val| {
            visited.insert(name, val.to_owned());
        });
    assert_eq!(visited.len(), ALL_SET_SEMANTICS_ATTRS.len());
    assert_eq!(visited.get("aria-posinset").map(String::as_str), Some("3"));
    assert_eq!(visited.get("aria-setsize").map(String::as_str), Some("12"));

    let mut empty_visited = Vec::new();
    store
        .try_row::<SetSemantics>(defaults)
        .expect("defaults row")
        .visit_aria_attrs(|k, v| empty_visited.push((k, v.to_owned())));
    assert!(
        empty_visited.is_empty(),
        "0 defaults must omit attrs: {empty_visited:?}"
    );

    let mut backend = WebBackend::new();
    install_accessibility_web(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    assert_eq!(
        backend.renderer().plugin_attrs(full).len(),
        ALL_SET_SEMANTICS_ATTRS.len()
    );
    assert_eq!(plugin_attr(&backend, full, "aria-posinset").as_deref(), Some("3"));
    assert_eq!(plugin_attr(&backend, full, "aria-setsize").as_deref(), Some("12"));
    assert!(
        backend.renderer().plugin_attrs(defaults).is_empty(),
        "default SetSemantics row must emit zero mirror attrs"
    );

    let ssr = backend.render_ssr(&store);
    assert!(ssr.html.contains("aria-posinset=\"3\""), "missing aria-posinset in SSR:\n{}", ssr.html);
    assert!(ssr.html.contains("aria-setsize=\"12\""), "missing aria-setsize in SSR:\n{}", ssr.html);
}

#[test]
fn set_semantics_dirty_word_mutations_clearing_detach_and_remove() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let item = tx.create();
        tx.set_children(NodeId::ROOT, &[item]);
        tx.edit::<SetSemantics>(item).pos_in_set(2).set_size(9);
        tx.commit_into(&mut changes);
        item
    };

    let mut web = WebBackend::new();
    register_accessibility_web_tables(web.table_registry_mut());
    web.commit(&store, &changes).expect("initial commit");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("2"));
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("9"));

    // Mutate only pos_in_set -> updates aria-posinset while leaving aria-setsize intact.
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(4);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("pos mutation");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("4"));
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("9"));

    // Clear pos=0 / size=0 -> removes both attrs cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(0).set_size(0);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("clear fields");
    assert!(
        web.renderer().plugin_attrs(item).is_empty(),
        "clearing pos=0/size=0 must remove all mirror attrs: {:?}",
        web.renderer().plugin_attrs(item)
    );

    // Re-populate then tx.detach::<SetSemantics> -> removes both attrs cleanly.
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(5).set_size(11);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("re-populate");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("5"));
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("11"));

    {
        let mut tx = store.tx();
        tx.detach::<SetSemantics>(item);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("detach");
    assert!(web.renderer().plugin_attrs(item).is_empty());

    // Re-attach then remove node -> zero stale mirror attrs.
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(1).set_size(3);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("re-attach");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("1"));

    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(item);
        tx.commit_into(&mut changes);
    }
    web.commit(&store, &changes).expect("remove node");
    assert!(web.renderer().plugin_attrs(item).is_empty());
}

#[test]
fn web_backend_without_set_semantics_web_system_degrades_gracefully() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let item = tx.create();
        tx.set_children(NodeId::ROOT, &[item]);
        tx.edit::<Accessibility>(item).role(Some(AriaRole::TreeItem));
        tx.edit::<SetSemantics>(item).pos_in_set(2).set_size(5);
        tx.edit::<TextContent>(item).text("src");
        tx.commit_into(&mut changes);
        item
    };

    let mut web = WebBackend::new();
    web.commit(&store, &changes)
        .expect("commit without SetSemanticsWebSystem");
    assert!(web.renderer().plugin_attrs(item).is_empty());
    let ssr = web.render_ssr(&store).html;
    assert!(ssr.contains("role=\"treeitem\""), "core ARIA still renders: {ssr}");
    assert!(ssr.contains("src"), "text content still renders: {ssr}");
    for attr in ALL_SET_SEMANTICS_ATTRS {
        assert!(
            !ssr.contains(attr),
            "unregistered SetSemantics must not emit `{attr}`: {ssr}"
        );
    }
}

#[test]
fn set_semantics_web_system_write_ssr_attrs_is_zero_alloc_on_preallocated_buffer() {
    let _guard = ALLOC_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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
        tx.edit::<SetSemantics>(full).pos_in_set(42).set_size(100);
        tx.commit_into(&mut changes);
        (full, plain)
    };

    let mut buf = String::with_capacity(256);
    let sys = SetSemanticsWebSystem::new();
    let (_, allocs) = count_allocs(|| {
        for id in [full, plain] {
            buf.clear();
            sys.write_ssr_attrs(&store, id, None, &mut buf);
            black_box(buf.len());
        }
    });
    assert_eq!(
        allocs, 0,
        "SetSemanticsWebSystem::write_ssr_attrs must perform 0 heap allocations into a preallocated buffer"
    );

    buf.clear();
    sys.write_ssr_attrs(&store, full, None, &mut buf);
    assert!(buf.contains("aria-posinset=\"42\""), "missing aria-posinset in buf={buf}");
    assert!(buf.contains("aria-setsize=\"100\""), "missing aria-setsize in buf={buf}");
}

#[test]
fn set_semantics_dirty_word_gating_skipped_changeset_and_sync_all_masks() {
    assert_eq!(
        SetSemanticsWebSystem::new().capabilities(),
        WebTableCaps::SSR_ATTRS,
        "stateless SetSemanticsWebSystem must not opt into REMOVE_NODE"
    );

    register_core_tables();
    let mut store = NodeStore::new();
    let mut init = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let item = tx.create();
        tx.set_children(NodeId::ROOT, &[item]);
        tx.edit::<SetSemantics>(item).pos_in_set(1).set_size(10);
        tx.commit_into(&mut init);
        item
    };

    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    web.commit(&store, &init).expect("initial commit");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("1"));
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("10"));

    // Mutate `set_size` WITHOUT committing to `web`, then commit a `pos_in_set`-only ChangeSet.
    let mut skipped = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).set_size(50);
        tx.commit_into(&mut skipped);
    }

    let mut pos_cs = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(2);
        tx.commit_into(&mut pos_cs);
    }
    web.commit(&store, &pos_cs).expect("pos-only commit");
    assert_eq!(plugin_attr(&web, item, "aria-posinset").as_deref(), Some("2"));
    assert_eq!(
        plugin_attr(&web, item, "aria-setsize").as_deref(),
        Some("10"),
        "pos-only commit must not rewrite unrelated aria-setsize word"
    );

    // `dirty_words == 0` triggers sync_all, flushing the skipped `set_size`.
    let mut zero_mask_cs = pos_cs.clone();
    let ss_slot = SetSemantics::slot();
    zero_mask_cs
        .tables
        .iter_mut()
        .find(|t| t.slot == ss_slot)
        .expect("SetSemantics TableChanges")
        .masks
        .fill(0);
    web.commit(&store, &zero_mask_cs).expect("dirty_words == 0 full sync");
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("50"));

    // Mutate `set_size` again in a skipped ChangeSet and verify `u32::MAX` syncs all.
    {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).set_size(75);
        tx.commit_into(&mut skipped);
    }
    let mut max_mask_cs = pos_cs;
    max_mask_cs
        .tables
        .iter_mut()
        .find(|t| t.slot == ss_slot)
        .expect("SetSemantics TableChanges")
        .masks
        .fill(u32::MAX);
    web.commit(&store, &max_mask_cs).expect("dirty_words == u32::MAX full sync");
    assert_eq!(plugin_attr(&web, item, "aria-setsize").as_deref(), Some("75"));
}

#[test]
fn set_semantics_web_system_warm_dirty_commit_is_zero_alloc() {
    let _guard = ALLOC_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let item = {
        let mut tx = store.tx();
        let item = tx.create();
        tx.set_children(NodeId::ROOT, &[item]);
        tx.edit::<SetSemantics>(item).pos_in_set(1).set_size(64);
        tx.commit_into(&mut changes);
        item
    };

    let mut web = WebBackend::new();
    install_accessibility_web(&mut web);
    web.commit(&store, &changes).expect("initial commit");

    // Prime steady-state buffers (ChangeSet + mirror String capacity on `aria-posinset`).
    for pos in [10u32, 20u32] {
        let mut tx = store.tx();
        tx.edit::<SetSemantics>(item).pos_in_set(pos);
        tx.commit_into(&mut changes);
        web.commit(&store, &changes).expect("prime commit");
    }

    let (_, allocs) = count_allocs(|| {
        for i in 0..8u32 {
            let pos = if i % 2 == 0 { 11 } else { 22 };
            {
                let mut tx = store.tx();
                tx.edit::<SetSemantics>(item).pos_in_set(pos);
                tx.commit_into(&mut changes);
            }
            let applied = web.commit(&store, &changes).expect("warm dirty commit");
            black_box(applied);
        }
    });
    assert_eq!(
        allocs, 0,
        "warm dirty-word SetSemanticsWebSystem commit must perform 0 heap allocations"
    );
}
