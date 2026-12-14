//! Attribute-only classes and dynamically generated rules may happen to use the same name.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use nativeview_backend_web::{
    ResolvedNodeStyle, WebBackend, WebTableCaps, WebTableSystem,
    stylesheet::resolve_store_node_style,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Accessibility, DebugId};

struct Classes(u8);

impl WebTableSystem for Classes {
    fn slot(&self) -> TableSlot {
        DebugId::slot()
    }
    fn priority(&self) -> u8 {
        self.0
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::CLASS_TOKENS
    }
    fn class_tokens<'a>(&self, store: &'a NodeStore, id: NodeId) -> &'a str {
        store.try_row::<DebugId>(id).expect("active row").test_id()
    }
}

struct Rule(Arc<AtomicUsize>);

impl WebTableSystem for Rule {
    fn slot(&self) -> TableSlot {
        Accessibility::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::STYLE
    }
    fn resolve_style(
        &self,
        _: &NodeStore,
        _: NodeId,
        _: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        self.0.fetch_add(1, Ordering::Relaxed);
        out.push_class_rule("card".into(), "opacity:0.8;".into());
    }
}

fn fixture(priority: u8) -> (NodeStore, NodeId, WebBackend, Arc<AtomicUsize>) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<DebugId>(node).test_id("card panel card");
    tx.edit::<Accessibility>(node).label("Card");
    tx.commit_into(&mut ChangeSet::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let mut web = WebBackend::new();
    web.register_table_system(Classes(priority))
        .register_table_system(Rule(calls.clone()));
    (store, node, web, calls)
}

#[test]
fn fragments_skip_rule_providers() {
    let (store, node, web, calls) = fixture(105);
    let html = web.renderer().render_ssr(&store, node);
    assert_eq!(calls.load(Ordering::Relaxed), 0, "{html}");
    assert!(html.contains(r#"class="card panel""#), "{html}");
}

#[test]
fn rejecting_a_rule_keeps_the_app_token() {
    for priority in [95, 105] {
        let (store, node, web, _) = fixture(priority);
        let style =
            resolve_store_node_style(&store, node, web.renderer().registry(), false, |_| false);
        assert!(style.class_rules.is_empty());
        assert_eq!(style.classes, "nv card panel");
    }
}

#[test]
fn accepting_a_rule_deduplicates_the_app_token() {
    for priority in [105, 95] {
        let (store, node, web, _) = fixture(priority);
        let style =
            resolve_store_node_style(&store, node, web.renderer().registry(), true, |_| false);
        assert_eq!(style.class_rules.len(), 1);
        assert_eq!(style.classes, "nv card panel");
    }
}

#[cfg(feature = "ssr")]
#[test]
fn cached_and_new_rules_share_one_token_with_the_app_on_every_render_path() {
    let (store, node, web, calls) = fixture(105);
    let known = resolve_store_node_style(&store, node, web.renderer().registry(), false, |c| {
        c == "card"
    });
    assert_eq!(known.classes, "nv card panel");
    assert_eq!(known.class_rules, [("card".into(), "opacity:0.8;".into())]);
    let ssr = web.render_ssr(&store);
    assert_eq!(ssr.html.matches(r#"class="nv card panel""#).count(), 1);
    assert_eq!(ssr.style_css.matches(".card{opacity:0.8;}").count(), 1);
    assert_eq!(ssr.rule_hashes, ["card"]);
    assert_eq!(
        web.render_ssr_streaming_shell(&store).expect("shell").ssr,
        ssr
    );
    assert_eq!(calls.load(Ordering::Relaxed), 3);
}

#[test]
fn multiple_token_sources_follow_priority_even_when_one_also_contributes_rules() {
    struct Both;
    impl WebTableSystem for Both {
        fn slot(&self) -> TableSlot {
            Accessibility::slot()
        }
        fn capabilities(&self) -> WebTableCaps {
            WebTableCaps::CLASS_TOKENS | WebTableCaps::STYLE
        }
        fn class_tokens<'a>(&self, _: &'a NodeStore, _: NodeId) -> &'a str {
            "muted panel"
        }
        fn resolve_style(
            &self,
            _: &NodeStore,
            _: NodeId,
            _: Option<&str>,
            out: &mut ResolvedNodeStyle,
        ) {
            out.push_base_class_rule("reset", "margin:0;");
            out.push_base_class_rule("muted", "color:gray;");
            out.push_class_rule("card".into(), "opacity:0.8;".into());
            out.push_at_rule("used", "@keyframes used{}");
            out.push_at_rule("dropped", "@keyframes dropped{}");
        }
    }
    for (priority, expected) in [(95, "muted panel card"), (105, "card panel muted")] {
        let (store, node, mut web, _) = fixture(priority);
        web.register_table_system(Both);
        let fragment = web.renderer().render_ssr(&store, node);
        assert!(
            fragment.contains(&format!(r#"class="{expected}""#)),
            "{fragment}"
        );
        let style =
            resolve_store_node_style(&store, node, web.renderer().registry(), false, |key| {
                matches!(key, "reset" | "used")
            });
        assert_eq!(style.classes, format!("nv reset {expected}"));
        assert_eq!(style.base_class_rules.len(), 1);
        assert!(style.class_rules.is_empty());
        assert_eq!(style.keyframes_rules.len(), 1);
        assert_eq!(style.keyframes_rules[0].0, "used");
        let all =
            resolve_store_node_style(&store, node, web.renderer().registry(), true, |_| false);
        assert_eq!(all.classes, "nv reset muted card panel");
    }
}

#[test]
fn short_class_lists_and_inactive_providers_need_no_scratch_allocations() {
    use nativeview_backend_web::WebTableRegistry;
    use nativeview_test_support::count_allocs;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let active = tx.create();
    let plain = tx.create();
    tx.edit::<DebugId>(active).test_id("a b a");
    tx.commit_into(&mut ChangeSet::default());
    let empty = WebTableRegistry::new();
    let mut systems = WebTableRegistry::new();
    systems.register(Classes(105));
    let resolve = |node, registry: &WebTableRegistry| {
        resolve_store_node_style(&store, node, registry, true, |_| false)
    };
    // A standalone test process initializes table descriptors on first use.
    // Compare steady-state resolution regardless of test order.
    drop(resolve(plain, &empty));
    drop(resolve(active, &systems));
    let (_, baseline) = count_allocs(|| resolve(plain, &empty));
    let (_, inactive) = count_allocs(|| resolve(plain, &systems));
    let (style, short) = count_allocs(|| resolve(active, &systems));
    assert_eq!(style.classes, "nv a b");
    assert_eq!(inactive, baseline);
    assert_eq!(
        short, baseline,
        "short classes fit the renderer's existing string"
    );
}

#[test]
fn a_full_sheet_rejects_the_rule_without_losing_or_registering_its_app_token() {
    use nativeview_backend_web::{StyleSheetCache, stylesheet::MAX_DYNAMIC_RULES};

    let (store, node, web, _) = fixture(105);
    let mut sheet = StyleSheetCache::new();
    let seeds: Vec<_> = (0..MAX_DYNAMIC_RULES)
        .map(|i| format!("seed-{i}"))
        .collect();
    sheet.seed_ssr_hashes(seeds.iter().map(String::as_str));
    let before = sheet.watermark();
    let style = sheet.resolve_node(&store, node, web.renderer().registry());
    assert_eq!(style.classes, "nv card panel");
    assert!(style.inline_fallback.is_empty());
    assert_eq!(sheet.rule_count(), MAX_DYNAMIC_RULES);
    assert!(!sheet.knows_structural("card"));
    assert_eq!(sheet.watermark(), before);
}

#[test]
fn a_style_only_plugin_adds_no_work_or_allocations_to_fragments() {
    use nativeview_test_support::count_allocs;

    let (store, node, _, calls) = fixture(105);
    let mut web = WebBackend::new();
    // Exclude the first-use descriptor registrations from the baseline.
    drop(web.renderer().render_ssr(&store, node));
    let baseline = count_allocs(|| web.renderer().render_ssr(&store, node));
    web.register_table_system(Rule(calls.clone()));
    let plugin = count_allocs(|| web.renderer().render_ssr(&store, node));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_eq!(plugin, baseline);
}
