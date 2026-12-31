//! Zero-allocation & behavioral verification for slot-indexed [`WebTableRegistry`] dispatch,
//! dense `NodeIndex`/slot storage, `id_scope` propagation, and structural CSS hooks
//! (`[INV:zero-overhead-component-dispatch]`).

use std::hint::black_box;
use std::sync::Mutex;

use nativeview_backend_web::{
    ResolvedNodeStyle, WebBackend, WebStoreRenderer, WebSystemCommitCtx, WebTableCaps,
    WebTableSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Accessibility, Visual};

use nativeview_test_support::count_allocs;

static SERIAL: Mutex<()> = Mutex::new(());

#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug0", storage = "sparse")] #[allow(dead_code)] struct WPlug0 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug1", storage = "sparse")] #[allow(dead_code)] struct WPlug1 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug2", storage = "sparse")] #[allow(dead_code)] struct WPlug2 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug3", storage = "sparse")] #[allow(dead_code)] struct WPlug3 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug4", storage = "sparse")] #[allow(dead_code)] struct WPlug4 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug5", storage = "sparse")] #[allow(dead_code)] struct WPlug5 { #[effect(paint)] val: u32 }
#[derive(NvTable)] #[nv_table(name = "nv.test.m1_web.plug6", storage = "sparse")] #[allow(dead_code)] struct WPlug6 { #[effect(paint)] val: u32 }

struct SimpleWebSys(TableSlot);
impl WebTableSystem for SimpleWebSys {
    fn slot(&self) -> TableSlot { self.0 }
    fn capabilities(&self) -> WebTableCaps { WebTableCaps::SSR_ATTRS }
    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        out.push_str(" data-p=\"1\"");
    }
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, node: NodeId, _dirty_words: u32) {
        ctx.set_attr(node, "data-steady", "ok");
    }
}

#[derive(NvTable)]
#[nv_table(name = "nv.test.m1_web.tag_low", storage = "sparse")]
#[allow(dead_code)]
struct WTagLow {
    #[effect(realize)]
    flag: bool,
}
struct WTagLowSys;
impl WebTableSystem for WTagLowSys {
    fn slot(&self) -> TableSlot { WTagLow::slot() }
    fn priority(&self) -> u8 { 110 }
    fn capabilities(&self) -> WebTableCaps { WebTableCaps::TAG }
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { Some("article") }
}

#[derive(NvTable)]
#[nv_table(name = "nv.test.m1_web.tag_high", storage = "sparse")]
#[allow(dead_code)]
struct WTagHigh {
    #[effect(realize)]
    flag: bool,
}
struct WTagHighSys;
impl WebTableSystem for WTagHighSys {
    fn slot(&self) -> TableSlot { WTagHigh::slot() }
    fn priority(&self) -> u8 { 140 }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STRUCTURAL_CSS | WebTableCaps::STYLE
    }
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> { Some("section") }
    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut String) {
        if let Some(s) = id_scope {
            out.push_str(" data-scope=\"");
            out.push_str(s);
            out.push('"');
        }
    }
    fn write_structural_css(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut String) {
        out.push_str("--nv-struct-hook:");
        out.push_str(id_scope.unwrap_or("root"));
        out.push(';');
    }
    fn resolve_style(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
        if let Some(s) = id_scope {
            out.push_class_rule(format!("sc-{s}"), "--sc:1;".to_owned());
        }
    }
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, node: NodeId, _dirty_words: u32) {
        if let Some(scope) = ctx.id_scope() {
            ctx.set_attr(node, "data-commit-scope", scope);
        }
    }
}

#[derive(NvTable)]
#[nv_table(name = "nv.test.m1_web.watched", storage = "sparse")]
#[allow(dead_code)]
struct WWatched {
    #[effect(paint)]
    v: u32,
}
struct WWatchedSys;
impl WebTableSystem for WWatchedSys {
    fn slot(&self) -> TableSlot { WWatched::slot() }
    fn priority(&self) -> u8 { 120 }
    fn capabilities(&self) -> WebTableCaps { WebTableCaps::NONE }
    fn watched_slots(&self) -> TableSet { TableSet(Accessibility::slot().bit()) }
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
        let has_a11y = store.has::<Accessibility>(node);
        ctx.set_attr(node, "data-has-a11y", if has_a11y { "1" } else { "0" });
    }
}

fn register_ten(backend: &mut WebBackend) {
    backend
        .register_table_system(SimpleWebSys(WPlug0::slot()))
        .register_table_system(SimpleWebSys(WPlug1::slot()))
        .register_table_system(SimpleWebSys(WPlug2::slot()))
        .register_table_system(SimpleWebSys(WPlug3::slot()))
        .register_table_system(SimpleWebSys(WPlug4::slot()))
        .register_table_system(SimpleWebSys(WPlug5::slot()))
        .register_table_system(SimpleWebSys(WPlug6::slot()))
        .register_table_system(WTagLowSys)
        .register_table_system(WTagHighSys)
        .register_table_system(WWatchedSys);
}

#[test]
fn web_ten_plugins_warm_commit_zero_allocs_priority_id_scope_and_structural_css() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());

    // Positive control: CountingAlloc must detect a real heap allocation.
    let (_, probe) = count_allocs(|| {
        let b = black_box(Box::new([7u64; 16]));
        black_box(b);
    });
    assert!(probe >= 1, "CountingAlloc positive probe must observe >= 1 alloc");

    let mut backend = WebBackend::new().with_id_scope("isl1");
    register_ten(&mut backend);
    assert_eq!(backend.table_registry().len(), 10);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (plain_n, multi_n, plug_n, watch_n) = {
        let mut tx = store.tx();
        let plain = tx.create();
        let multi = tx.create();
        let plug = tx.create();
        let watch = tx.create();
        tx.set_children(NodeId::ROOT, &[plain, multi, plug, watch]);
        tx.edit::<Visual>(plain).opacity(1.0);
        // Attach both WTagLow (prio 110) and WTagHigh (prio 140) -> WTagHigh ("section") must win.
        tx.edit::<WTagLow>(multi).flag(true);
        tx.edit::<WTagHigh>(multi).flag(true);
        tx.edit::<WPlug0>(plug).val(1);
        tx.edit::<WWatched>(watch).v(1);
        tx.commit_into(&mut changes);
        (plain, multi, plug, watch)
    };

    backend.commit(&store, &changes).expect("initial commit");

    // Priority order + id_scope + structural CSS hook in SSR & commit ctx.
    let ssr = backend.render_ssr(&store);
    assert!(ssr.html.contains("<section data-nv-id="), "higher priority tag must win: {}", ssr.html);
    assert!(ssr.html.contains("data-scope=\"isl1\""), "id_scope must flow to SSR plugin attrs: {}", ssr.html);
    assert!(ssr.style_css.contains("--nv-struct-hook:isl1;"), "structural CSS decl hook must hash into stylesheet: {}", ssr.style_css);
    assert!(ssr.style_css.contains(".sc-isl1{--sc:1;}"), "id_scope must flow to resolve_style: {}", ssr.style_css);
    assert!(
        backend
            .renderer()
            .plugin_attrs(multi_n)
            .iter()
            .any(|(k, v)| k == "data-commit-scope" && v == "isl1"),
        "id_scope must flow to WebSystemCommitCtx"
    );

    // Watched-slot dispatch via bitmask (Accessibility -> WWatchedSys).
    {
        let mut tx = store.tx();
        tx.edit::<Accessibility>(watch_n).label("ok");
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("watched commit");
    assert!(
        backend
            .renderer()
            .plugin_attrs(watch_n)
            .iter()
            .any(|(k, v)| k == "data-has-a11y" && v == "1")
    );

    // Prime steady-state composite update on `plain_n` and unchanged data-attr write on `plug_n`.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(plain_n).opacity(0.8);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("prime composite");

    // Steady-state composite commit with 10 registered plugins must allocate 0 times.
    let (_, composite_allocs) = count_allocs(|| {
        for i in 0..8 {
            let mut tx = store.tx();
            tx.edit::<Visual>(plain_n).opacity(if i % 2 == 0 { 0.7 } else { 0.8 });
            tx.commit_into(&mut changes);
            backend.commit(&store, &changes).expect("warm composite commit");
        }
    });
    assert_eq!(composite_allocs, 0, "warm composite WebBackend::commit with 10 plugins must allocate 0 times");
    assert!(backend.composite_fast_lane_hits() >= 9);

    // Steady-state unchanged plugin data-* attr commit with dense NodeIndex slot storage -> 0 allocs.
    let mut renderer = WebStoreRenderer::new();
    renderer.register_table_system(SimpleWebSys(WPlug0::slot()));
    {
        let mut tx = store.tx();
        tx.edit::<WPlug0>(plug_n).val(2);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("prime renderer commit");
    let (_, steady_plug_allocs) = count_allocs(|| {
        for i in 0..8u32 {
            let mut tx = store.tx();
            tx.edit::<WPlug0>(plug_n).val(10 + i);
            tx.commit_into(&mut changes);
            renderer.commit(&store, &changes).expect("steady plugin commit");
        }
    });
    assert_eq!(steady_plug_allocs, 0, "steady-state unchanged data-* plugin commit must allocate 0 times");
}

#[test]
fn web_registry_out_of_range_slot_replacement_and_stateless_remove_skip() {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;
    use nativeview_backend_web::WebTableRegistry;

    let reg = WebTableRegistry::new();
    assert!(!reg.contains(TableSlot::NONE));
    assert_eq!(reg.watchers_of(TableSlot::NONE), 0);
    assert!(!reg.contains(TableSlot(128)));
    assert_eq!(reg.watchers_of(TableSlot(128)), 0);

    struct BroadWebSys(Arc<AtomicU32>);
    impl WebTableSystem for BroadWebSys {
        fn slot(&self) -> TableSlot { WPlug0::slot() }
        fn priority(&self) -> u8 { 150 }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::ALL }
        fn owns_children(&self) -> bool { true }
        fn watched_slots(&self) -> TableSet { TableSet(Accessibility::slot().bit()) }
        fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct NarrowWebSys(Arc<AtomicU32>);
    impl WebTableSystem for NarrowWebSys {
        fn slot(&self) -> TableSlot { WPlug0::slot() }
        fn priority(&self) -> u8 { 50 }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::SSR_ATTRS }
        fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, _node: NodeId) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let broad_rm = Arc::new(AtomicU32::new(0));
    let narrow_rm = Arc::new(AtomicU32::new(0));
    let bit = WPlug0::slot().bit();

    let mut renderer = WebStoreRenderer::new();
    renderer.register_table_system(SimpleWebSys(WPlug1::slot())); // default priority 100
    renderer.register_table_system(BroadWebSys(Arc::clone(&broad_rm)));
    assert_eq!(renderer.registry().order_slots(), &[WPlug0::slot(), WPlug1::slot()]);
    assert_eq!(renderer.registry().tag_providers_mask() & bit, bit);
    assert_eq!(renderer.registry().inline_css_mask() & bit, bit);
    assert_eq!(renderer.registry().ssr_attrs_mask() & bit, bit);
    assert_eq!(renderer.registry().ssr_inner_mask() & bit, bit);
    assert_eq!(renderer.registry().style_providers_mask() & bit, bit);
    assert_eq!(renderer.registry().class_tokens_mask() & bit, bit);
    assert_eq!(renderer.registry().structural_css_mask() & bit, bit);
    assert_eq!(renderer.registry().remove_node_mask() & bit, bit);
    assert_eq!(renderer.registry().watchers_of(Accessibility::slot()) & bit, bit);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n1 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<WPlug0>(n).val(1);
        tx.commit_into(&mut changes);
        n
    };
    renderer.commit(&store, &changes).expect("commit broad");
    assert!(renderer.registry().owns_children(&store, n1));
    {
        let mut tx = store.tx();
        tx.remove(n1);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("remove broad");
    assert_eq!(broad_rm.load(Ordering::Relaxed), 1, "REMOVE_NODE plugin runs on remove");

    // Re-register WPlug0 with narrower caps & lower priority -> stale masks/watchers clear & order updates.
    renderer.register_table_system(NarrowWebSys(Arc::clone(&narrow_rm)));
    assert_eq!(renderer.registry().len(), 2);
    assert_eq!(renderer.registry().order_slots(), &[WPlug1::slot(), WPlug0::slot()]);
    assert_eq!(renderer.registry().tag_providers_mask() & bit, 0);
    assert_eq!(renderer.registry().inline_css_mask() & bit, 0);
    assert_eq!(renderer.registry().ssr_attrs_mask() & bit, bit);
    assert_eq!(renderer.registry().ssr_inner_mask() & bit, 0);
    assert_eq!(renderer.registry().style_providers_mask() & bit, 0);
    assert_eq!(renderer.registry().class_tokens_mask() & bit, 0);
    assert_eq!(renderer.registry().structural_css_mask() & bit, 0);
    assert_eq!(renderer.registry().remove_node_mask() & bit, 0);
    assert_eq!(renderer.registry().watchers_of(Accessibility::slot()) & bit, 0);
    assert!(!renderer.registry().contains(TableSlot::NONE));
    assert_eq!(renderer.registry().watchers_of(TableSlot::NONE), 0);

    let n2 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<WPlug0>(n).val(2);
        tx.commit_into(&mut changes);
        n
    };
    renderer.commit(&store, &changes).expect("commit narrow");
    assert!(!renderer.registry().owns_children(&store, n2));
    {
        let mut tx = store.tx();
        tx.remove(n2);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("remove narrow");
    assert_eq!(narrow_rm.load(Ordering::Relaxed), 0, "stateless plugin skipped on remove_node");
}

#[test]
#[should_panic(expected = "out of range")]
fn web_registry_register_panics_on_out_of_range_slot() {
    struct BadWebSlotSys;
    impl WebTableSystem for BadWebSlotSys {
        fn slot(&self) -> TableSlot { TableSlot(128) }
    }
    let mut reg = nativeview_backend_web::WebTableRegistry::new();
    reg.register(BadWebSlotSys);
}

#[test]
fn web_dense_slot_store_generation_reuse_has_zero_stale_attr_or_html_leak() {
    struct FullMirrorSys;
    impl WebTableSystem for FullMirrorSys {
        fn slot(&self) -> TableSlot { WPlug2::slot() }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::NONE }
        fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, _dirty_words: u32) {
            if let Some(row) = store.try_row::<WPlug2>(node) {
                ctx.set_attr(node, "data-gen", &row.val().to_string());
                ctx.set_inner_html(node, format!("<span>{}</span>", row.val()));
            }
        }
    }

    let mut renderer = WebStoreRenderer::new().with_table_system(FullMirrorSys);
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let n1 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<WPlug2>(n).val(1);
        tx.commit_into(&mut changes);
        n
    };
    renderer.commit(&store, &changes).expect("commit n1");
    assert_eq!(renderer.plugin_attrs(n1), &[("data-gen".to_owned(), "1".to_owned())]);
    assert_eq!(renderer.plugin_inner_html(n1), Some("<span>1</span>"));

    // Remove n1 and immediately allocate n2 at the recycled NodeIndex with bumped generation.
    {
        let mut tx = store.tx();
        tx.remove(n1);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("remove n1");
    assert!(renderer.plugin_attrs(n1).is_empty());
    assert!(renderer.plugin_inner_html(n1).is_none());

    let n2 = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    assert_eq!(n2.node_index(), n1.node_index(), "NodeStore must recycle NodeIndex");
    assert_ne!(n2, n1, "recycled NodeId must carry bumped generation");
    renderer.commit(&store, &changes).expect("commit plain n2");
    assert!(renderer.plugin_attrs(n2).is_empty(), "zero stale attr leak onto recycled index");
    assert!(renderer.plugin_inner_html(n2).is_none(), "zero stale innerHTML leak onto recycled index");

    // Attaching WPlug2 onto n2 writes fresh state without resurrecting n1.
    {
        let mut tx = store.tx();
        tx.edit::<WPlug2>(n2).val(9);
        tx.commit_into(&mut changes);
    }
    renderer.commit(&store, &changes).expect("commit plugin n2");
    assert_eq!(renderer.plugin_attrs(n2), &[("data-gen".to_owned(), "9".to_owned())]);
    assert_eq!(renderer.plugin_inner_html(n2), Some("<span>9</span>"));
    assert!(renderer.plugin_attrs(n1).is_empty(), "old generation n1 must remain empty");
    assert!(renderer.plugin_inner_html(n1).is_none());
}

#[test]
fn is_safe_web_url_is_zero_alloc_on_normal_urls() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, allocs) = count_allocs(|| {
        assert!(nativeview_backend_web::is_safe_web_url(black_box("https://example.com/docs")));
        assert!(nativeview_backend_web::is_safe_web_url(black_box("http://localhost:8080/a")));
        assert!(nativeview_backend_web::is_safe_web_url(black_box("mailto:hi@example.com")));
        assert!(nativeview_backend_web::is_safe_web_url(black_box("/docs/start")));
        assert!(nativeview_backend_web::is_safe_web_url(black_box("  https://example.com  ")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("javascript:alert(1)")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("data:text/html,<script>")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("data:image/svg+xml,<svg>")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("vbscript:msgbox(1)")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("file:///etc/passwd")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("//evil.com")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("/\\evil.com")));
        assert!(!nativeview_backend_web::is_safe_web_url(black_box("   ")));
    });
    assert_eq!(allocs, 0, "is_safe_web_url must perform 0 heap allocations on non-smuggled URLs");
    // Control-char-smuggled URLs fall back to Cow::Owned and are still rejected.
    assert!(!nativeview_backend_web::is_safe_web_url("java\tscript:alert(1)"));
    assert!(!nativeview_backend_web::is_safe_web_url("java\nscript:alert(1)"));
}

#[test]
fn is_safe_resource_url_is_zero_alloc() {
    use nativeview_backend_web::sanitize::is_safe_resource_url;

    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, allocs) = count_allocs(|| {
        assert!(is_safe_resource_url(black_box("https://example.com/docs"), false));
        assert!(is_safe_resource_url(black_box("https://bücher.example/a"), false));
        assert!(is_safe_resource_url(black_box("http://[::1]:8080/a"), false));
        assert!(is_safe_resource_url(black_box("  /docs/start?q=a:b  "), false));
        assert!(is_safe_resource_url(black_box("data:image/png;base64,AAAA"), true));
        assert!(!is_safe_resource_url(black_box("data:image/png;base64,AAAA"), false));
        assert!(!is_safe_resource_url(black_box("data:image/png;"), true));
        assert!(!is_safe_resource_url(black_box("data:image/svg+xml,<svg>"), true));
        assert!(!is_safe_resource_url(black_box("//evil.example/a"), false));
        assert!(!is_safe_resource_url(black_box("\t//evil.example/a"), false));
        assert!(!is_safe_resource_url(black_box("\u{00A0}https://cdn.example/f"), false));
        assert!(!is_safe_resource_url(black_box("https://"), false));
        assert!(!is_safe_resource_url(black_box("https://user:pass@evil.example/a"), false));
        assert!(!is_safe_resource_url(black_box("https://a@b@evil.example/a"), false));
        assert!(!is_safe_resource_url(black_box("https://[:]/"), false));
        assert!(!is_safe_resource_url(black_box("https://[2001::db8::1]/"), false));
        assert!(!is_safe_resource_url(black_box("https://<script>/x"), false));
        assert!(!is_safe_resource_url(black_box("https://\u{200B}/a"), false));
        assert!(!is_safe_resource_url(black_box("https://exa mple.com"), false));
        assert!(!is_safe_resource_url(black_box("javascript:alert(1)"), false));
        assert!(!is_safe_resource_url(black_box("java\tscript:alert(1)"), false));
        assert!(!is_safe_resource_url(black_box("/bad\u{0085}path"), false));
        assert!(!is_safe_resource_url(black_box("   "), false));
    });
    assert_eq!(allocs, 0, "is_safe_resource_url must perform 0 heap allocations on all inputs");
}

#[test]
fn web_registry_tracked_events_mask_registers_replaces_and_updates_dynamically() {
    struct EventTrackedSys(TableSlot, u8);
    impl WebTableSystem for EventTrackedSys {
        fn slot(&self) -> TableSlot { self.0 }
        fn capabilities(&self) -> WebTableCaps { WebTableCaps::NONE }
        fn tracked_events_word(&self) -> Option<u8> { Some(self.1) }
    }

    let mut reg = nativeview_backend_web::WebTableRegistry::new();
    let bit3 = WPlug3::slot().bit();
    let bit4 = WPlug4::slot().bit();
    assert_eq!(reg.tracked_events_mask(), 0);

    // Registering a system with tracked_events_word() sets its slot bit.
    reg.register(EventTrackedSys(WPlug3::slot(), 0));
    assert_eq!(reg.tracked_events_mask() & bit3, bit3);

    // Replacing the slot with a non-event system clears its bit.
    reg.register(SimpleWebSys(WPlug3::slot()));
    assert_eq!(reg.tracked_events_mask() & bit3, 0);

    // Dynamic post-init registration on a live WebBackend updates tracked_events_mask().
    let mut backend = WebBackend::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<WPlug4>(n).val(1);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial commit");
    assert_eq!(backend.table_registry().tracked_events_mask(), 0);

    backend.register_table_system(EventTrackedSys(WPlug4::slot(), 0));
    assert_eq!(backend.table_registry().tracked_events_mask() & bit4, bit4);

    {
        let mut tx = store.tx();
        tx.edit::<WPlug4>(n).val(2);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("post-registration commit");
    assert_eq!(backend.table_registry().tracked_events_mask() & bit4, bit4);

    backend.register_table_system(SimpleWebSys(WPlug4::slot()));
    assert_eq!(backend.table_registry().tracked_events_mask() & bit4, 0);
}
