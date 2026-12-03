//! Zero-allocation & behavioral verification for slot-indexed [`WebTableRegistry`] dispatch,
//! dense `NodeIndex`/slot storage, `id_scope` propagation, and structural CSS hooks
//! (`[INV:zero-overhead-component-dispatch]`).

use std::hint::black_box;
use std::sync::Mutex;

use nve_backend_web::{
    ResolvedNodeStyle, WebBackend, WebStoreRenderer, WebSystemCommitCtx, WebTableCaps,
    WebTableSystem,
};
use nve_engine::StoreBackend;
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable, TableSet, TableSlot};
use nve_tables::tables::{Accessibility, Visual};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

static SERIAL: Mutex<()> = Mutex::new(());

#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug0", storage = "sparse")] #[allow(dead_code)] struct WPlug0 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug1", storage = "sparse")] #[allow(dead_code)] struct WPlug1 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug2", storage = "sparse")] #[allow(dead_code)] struct WPlug2 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug3", storage = "sparse")] #[allow(dead_code)] struct WPlug3 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug4", storage = "sparse")] #[allow(dead_code)] struct WPlug4 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug5", storage = "sparse")] #[allow(dead_code)] struct WPlug5 { #[effect(paint)] val: u32 }
#[derive(NveTable)] #[nve_table(name = "nve.test.m1_web.plug6", storage = "sparse")] #[allow(dead_code)] struct WPlug6 { #[effect(paint)] val: u32 }

struct SimpleWebSys(TableSlot);
impl WebTableSystem for SimpleWebSys {
    fn slot(&self) -> TableSlot { self.0 }
    fn capabilities(&self) -> WebTableCaps { WebTableCaps::SSR_ATTRS }
    fn write_ssr_attrs(&self, _store: &NodeStore, _node: NodeId, out: &mut String) {
        out.push_str(" data-p=\"1\"");
    }
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, _store: &NodeStore, node: NodeId, _dirty_words: u32) {
        ctx.set_attr(node, "data-steady", "ok");
    }
}

#[derive(NveTable)]
#[nve_table(name = "nve.test.m1_web.tag_low", storage = "sparse")]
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

#[derive(NveTable)]
#[nve_table(name = "nve.test.m1_web.tag_high", storage = "sparse")]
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
    fn write_ssr_attrs_scoped(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut String) {
        if let Some(s) = id_scope {
            out.push_str(" data-scope=\"");
            out.push_str(s);
            out.push('"');
        }
    }
    fn write_structural_css(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut String) {
        out.push_str("--nve-struct-hook:");
        out.push_str(id_scope.unwrap_or("root"));
        out.push(';');
    }
    fn resolve_style_scoped(&self, _store: &NodeStore, _node: NodeId, id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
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

#[derive(NveTable)]
#[nve_table(name = "nve.test.m1_web.watched", storage = "sparse")]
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
    assert!(ssr.html.contains("<section data-nve-id="), "higher priority tag must win: {}", ssr.html);
    assert!(ssr.html.contains("data-scope=\"isl1\""), "id_scope must flow to SSR plugin attrs: {}", ssr.html);
    assert!(ssr.style_css.contains("--nve-struct-hook:isl1;"), "structural CSS decl hook must hash into stylesheet: {}", ssr.style_css);
    assert!(ssr.style_css.contains(".sc-isl1{--sc:1;}"), "id_scope must flow to resolve_style_scoped: {}", ssr.style_css);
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
