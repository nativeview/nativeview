//! Equivalent inputs can share one applied style. Different inputs must be independent,
//! even if they happen to produce identical CSS.

use nativeview_backend_web::{
    ResolvedNodeStyle, StyleSheetCache, WebTableCaps, WebTableRegistry, WebTableSystem,
    css::CssClassNaming,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, RowPatch, TableSlot};
use nativeview_tables::interaction::{InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    DebugId, DragDrop, Interaction, Responsive, ResponsiveRules, StateRules, TextContent,
    Typography, VerticalAlign, Visual,
};
use nativeview_tables::{CursorKind, StylePatchExt};
use nativeview_test_support::count_allocs;
use std::rc::Rc;

struct Provider {
    share: bool,
    tone: &'static str,
}

impl WebTableSystem for Provider {
    fn slot(&self) -> TableSlot {
        DragDrop::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        let hooks = WebTableCaps::STYLE | WebTableCaps::STRUCTURAL_CSS;
        if self.share {
            hooks | WebTableCaps::STYLE_BY_ROW
        } else {
            hooks
        }
    }
    fn write_structural_css(
        &self,
        store: &NodeStore,
        id: NodeId,
        _: Option<&str>,
        out: &mut String,
    ) {
        if store.row::<DragDrop>(id).draggable() {
            out.push_str("--drag:1;");
        }
    }
    fn resolve_style(
        &self,
        _: &NodeStore,
        _: NodeId,
        _: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        out.push_keyframes("pulse".into(), "to{opacity:0}".into());
        out.push_hashed_class_rule("nv-tone-", format!("color:{};", self.tone));
    }
}

fn layers() -> (NodeStore, [NodeId; 5]) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ids = std::array::from_fn(|i| {
        let id = tx.create();
        tx.edit::<TextContent>(id).text(&format!("row {i}"));
        tx.edit::<DebugId>(id).test_id(&format!("test{i}"));
        tx.edit::<Visual>(id).background(Rgba::WHITE).opacity(0.9);
        tx.edit::<Interaction>(id)
            .cursor(CursorKind::Pointer)
            .state_rules(Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                RowPatch::new().opacity(if i == 2 { 0.1 } else { 0.2 }),
            )])));
        tx.edit::<Responsive>(id)
            .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule::new(
                MediaQuery::min_width(if i == 3 { 700 } else { 900 }),
                RowPatch::new().opacity(0.5),
            )])));
        tx.edit::<DragDrop>(id).draggable(i == 4);
        id
    });
    tx.set_children(NodeId::ROOT, &ids);
    tx.commit_into(&mut ChangeSet::default());
    (store, ids)
}

#[test]
fn layered_hits_share_rules_without_allocation_and_miss_on_each_dependency() {
    let (store, [a, b, state, media, plugin]) = layers();
    let mut sheet = StyleSheetCache::new().with_class_naming(CssClassNaming::Readable);
    let mut systems = WebTableRegistry::new();
    systems.register(Provider {
        share: true,
        tone: "red",
    });
    let first = sheet.resolve_node(&store, a, &systems);
    let mark = sheet.watermark();
    let (twin, allocs) = count_allocs(|| sheet.resolve_node(&store, b, &systems));
    assert_eq!(allocs, 0);
    assert!(Rc::ptr_eq(&first, &twin));
    assert!(first.compositor_in_stylesheet);
    assert_eq!(sheet.watermark(), mark);
    for id in [state, media, plugin] {
        assert_ne!(
            first.classes,
            sheet.resolve_node(&store, id, &systems).classes
        );
    }
    let no_plugin = sheet.resolve_node_with_active(&store, a, &systems, 0);
    assert_ne!(first.classes, no_plugin.classes);
    let (css, _) = sheet.serialize_css();
    assert_eq!(css.matches("@keyframes pulse").count(), 1);
    assert!(css.contains("--drag:1;"));
    let mut other = WebTableRegistry::new();
    other.register(Provider {
        share: true,
        tone: "blue",
    });
    let blue = sheet.resolve_node(&store, a, &other);
    assert_ne!(first.classes, blue.classes);
    other.register(Provider {
        share: true,
        tone: "green",
    });
    assert_ne!(blue.classes, sheet.resolve_node(&store, a, &other).classes);
    sheet.set_class_naming(CssClassNaming::Compact);
    assert_ne!(
        first.classes,
        sheet.resolve_node(&store, a, &systems).classes
    );
    sheet.clear();
    assert!(sheet.serialize_css().0.is_empty());
    sheet.resolve_node(&store, b, &systems);
    assert!(sheet.serialize_css().0.contains("@keyframes pulse"));
}

#[test]
#[cfg(feature = "ssr")]
fn memoized_and_uncached_providers_emit_identical_ssr_bytes() {
    use nativeview_backend_web::WebBackend;
    let (store, _) = layers();
    for naming in [CssClassNaming::Readable, CssClassNaming::Compact] {
        let render = |share| {
            let mut web = WebBackend::new();
            web.register_table_system(Provider { share, tone: "red" });
            web.set_css_class_naming(naming);
            web.render_ssr(&store)
        };
        let baseline = render(false);
        let cached = render(true);
        assert_eq!(baseline.html, cached.html);
        assert_eq!(baseline.style_css, cached.style_css);
        assert_eq!(baseline.rule_hashes, cached.rule_hashes);
    }
}

#[test]
fn ancestor_scope_store_and_resource_namespace_are_part_of_identity() {
    let mut cache = StyleSheetCache::new();
    let systems = WebTableRegistry::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ids = [12., 24.].map(|size| {
        let parent = tx.create();
        let id = tx.create();
        tx.edit::<Typography>(parent).font_size(size);
        tx.edit::<Typography>(id)
            .font_size(10.)
            .vertical_align(VerticalAlign::Super);
        tx.set_children(parent, &[id]);
        id
    });
    let anchor = tx.create();
    tx.edit::<Responsive>(anchor).anchor_name("menu");
    tx.commit_into(&mut ChangeSet::default());
    let a = cache.resolve_node(&store, ids[0], &systems);
    let b = cache.resolve_node(&store, ids[1], &systems);
    assert_ne!(a.classes, b.classes);
    let unscoped = cache.resolve_node(&store, anchor, &systems);
    cache.set_id_scope(Some("island".into()));
    assert_ne!(
        unscoped.classes,
        cache.resolve_node(&store, anchor, &systems).classes
    );
    let mut previous = None;
    for opacity in [0.25, 0.75] {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let id = tx.create();
        tx.edit::<Interaction>(id)
            .state_rules(Some(&StateRules::new(vec![StateStyleRule::new(
                InteractionState::HOVER,
                RowPatch::new().opacity(opacity),
            )])));
        tx.commit_into(&mut ChangeSet::default());
        let next = cache.resolve_node(&store, id, &systems);
        assert_ne!(previous.as_ref(), Some(&next.classes));
        previous = Some(next.classes.clone());
    }
}

#[test]
fn churn_is_per_node_even_when_the_first_three_styles_are_all_hits() {
    let mut store = NodeStore::new();
    let systems = WebTableRegistry::new();
    let mut sheet = StyleSheetCache::new();
    let mut tx = store.tx();
    let target = tx.create();
    tx.commit_into(&mut ChangeSet::default());
    for step in 0..4 {
        let mut tx = store.tx();
        let donor = tx.create();
        for id in [target, donor] {
            tx.edit::<Visual>(id).background(Rgba::rgb(20, 30, step));
        }
        tx.commit_into(&mut ChangeSet::default());
        if step < 3 {
            let known = sheet.resolve_node(&store, donor, &systems);
            let hit = sheet.resolve_node(&store, target, &systems);
            assert!(Rc::ptr_eq(&known, &hit));
        } else {
            assert!(
                !sheet
                    .resolve_node(&store, target, &systems)
                    .inline_fallback
                    .is_empty()
            );
            let admitted = sheet.resolve_node(&store, donor, &systems);
            let retry = sheet.resolve_node(&store, target, &systems);
            assert!(retry.inline_fallback.is_empty());
            assert_eq!(admitted.classes, retry.classes);
        }
    }
}

#[test]
fn eviction_rebuilds_classes_without_reemitting_css() {
    let systems = WebTableRegistry::new();
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let ids: Vec<_> = (0..512)
        .map(|i| {
            let id = tx.create();
            tx.edit::<Visual>(id)
                .background(Rgba::rgb(i as u8, (i >> 8) as u8, 41));
            id
        })
        .collect();
    tx.commit_into(&mut ChangeSet::default());
    let mut sheet = StyleSheetCache::new();
    let first = sheet.resolve_node(&store, ids[0], &systems);
    for &id in &ids[1..] {
        sheet.resolve_node(&store, id, &systems);
    }
    let mark = sheet.watermark();
    let rebuilt = sheet.resolve_node(&store, ids[0], &systems);
    assert!(!Rc::ptr_eq(&first, &rebuilt));
    assert_eq!(rebuilt.classes, first.classes);
    assert_eq!(sheet.watermark(), mark);
}

#[test]
fn semantic_bindings_and_external_class_tokens_distinguish_equal_rows() {
    use nativeview_store::{SEMANTIC_COLOR_COUNT, SemanticColorBindings, SemanticColorSlot};
    struct Tokens;
    impl WebTableSystem for Tokens {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn capabilities(&self) -> WebTableCaps {
            WebTableCaps::CLASS_TOKENS | WebTableCaps::STYLE_BY_ROW
        }
        fn class_tokens<'a>(&self, store: &'a NodeStore, id: NodeId) -> &'a str {
            store.row::<DebugId>(id).test_id()
        }
    }
    let mut systems = WebTableRegistry::new();
    systems.register(Tokens);
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    tx.set_root_token_palette([nativeview_abi::ColorRgba::WHITE; SEMANTIC_COLOR_COUNT]);
    let long = "x".repeat(8192);
    let [a, b, c, huge] = [(1, "one"), (2, "one"), (1, "two"), (1, &long)].map(|(role, token)| {
        let id = tx.create();
        tx.edit::<Visual>(id).background(Rgba::WHITE);
        tx.edit::<DebugId>(id).test_id(token);
        tx.set_semantic_colors(
            id,
            SemanticColorBindings {
                background: SemanticColorSlot::role(role),
                ..Default::default()
            },
        );
        id
    });
    tx.commit_into(&mut ChangeSet::default());
    let mut sheet = StyleSheetCache::new();
    let base = sheet.resolve_node(&store, a, &systems);
    assert_ne!(
        base.classes,
        sheet.resolve_node(&store, b, &systems).classes
    );
    let alternate = sheet.resolve_node(&store, c, &systems);
    assert!(alternate.classes.ends_with(" two"));
    assert!(base.classes.ends_with(" one"));
    let uncached = sheet.resolve_node(&store, huge, &systems);
    assert!(uncached.classes.ends_with(&long));
    assert!(!Rc::ptr_eq(
        &uncached,
        &sheet.resolve_node(&store, huge, &systems)
    ));
    assert!(Rc::ptr_eq(&base, &sheet.resolve_node(&store, a, &systems)));
}
