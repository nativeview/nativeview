//! Tests for toggleable [`CssClassNaming`] (`Readable` in debug, `Compact` in release, runtime
//! overrides, plugin namespace separation, streaming SSR, variants, and cross-mode hydration).

use std::collections::HashSet;

use nativeview_backend_web::css::{format_content_class_with, format_plugin_class, CssClassNaming};
use nativeview_backend_web::ssr_variants::ssr_style_overrides_with_naming;
use nativeview_backend_web::state_css::format_cursor_rule_with;
use nativeview_backend_web::{
    ResolvedNodeStyle, WebBackend, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, RowPatch, TableSlot};
use nativeview_tables::container::{ContainerQuery, ContainerRule, ContainerRules};
use nativeview_tables::interaction::{CursorKind, InteractionState, StateStyleRule};
use nativeview_tables::media::{MediaQuery, ResponsiveRule};
use nativeview_tables::tables::{
    ContainerType, DebugId, Interaction, Layout, Responsive, ResponsiveRules, StateRules, Visual,
};
use nativeview_tables::StylePatchExt;

struct PluginStyleStub(&'static str);

impl WebTableSystem for PluginStyleStub {
    fn slot(&self) -> TableSlot {
        DebugId::slot()
    }
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::STYLE
    }
    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        let Some(dbg) = store.try_row::<DebugId>(node) else {
            return;
        };
        let slot = dbg.slot();
        if !slot.is_empty() {
            out.push_hashed_class_rule(self.0, format!("--test-accent:{slot};"));
        }
    }
}

fn build_rich_store(bg: Rgba, plugin_accent: &str) -> (NodeStore, ChangeSet) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let parent = tx.create();
    let child = tx.create();
    tx.set_children(NodeId::ROOT, &[parent]);
    tx.set_children(parent, &[child]);

    tx.edit::<Layout>(parent).container_type(ContainerType::InlineSize);
    tx.edit::<Visual>(child).background(bg);
    tx.edit::<DebugId>(child).slot(plugin_accent);
    tx.edit::<Interaction>(child)
        .cursor(CursorKind::Pointer)
        .state_rules(Some(&StateRules::new(vec![StateStyleRule::new(
            InteractionState::HOVER,
            RowPatch::new().opacity(0.8),
        )])));
    tx.edit::<Responsive>(child)
        .rules(Some(&ResponsiveRules::new(vec![ResponsiveRule::new(
            MediaQuery::min_width(900),
            RowPatch::new().opacity(0.6),
        )])))
        .container_rules(Some(&ContainerRules::new(vec![ContainerRule::new(
            ContainerQuery::min_width(480),
            RowPatch::new().opacity(0.75),
        )])));
    tx.commit_into(&mut changes);
    (store, changes)
}

#[test]
fn default_matches_build_profile_and_parse_handles_aliases() {
    let expected = if cfg!(debug_assertions) {
        CssClassNaming::Readable
    } else {
        CssClassNaming::Compact
    };
    assert_eq!(CssClassNaming::default(), expected);
    assert_eq!(WebBackend::new().css_class_naming(), expected);

    for raw in ["readable", "READABLE", "dev", " Dev "] {
        assert_eq!(CssClassNaming::parse(raw), Some(CssClassNaming::Readable), "{raw}");
    }
    for raw in ["compact", "COMPACT", "short", "prod", " PROD "] {
        assert_eq!(CssClassNaming::parse(raw), Some(CssClassNaming::Compact), "{raw}");
    }
    for raw in ["", "   ", "verbose", "min"] {
        assert_eq!(CssClassNaming::parse(raw), None, "{raw}");
    }
}

#[test]
fn cursor_rules_cover_all_kinds_uniquely_in_both_modes() {
    let all = [
        CursorKind::Default,
        CursorKind::Pointer,
        CursorKind::Text,
        CursorKind::Grab,
        CursorKind::Grabbing,
        CursorKind::NotAllowed,
        CursorKind::ColResize,
        CursorKind::RowResize,
        CursorKind::Move,
        CursorKind::Crosshair,
        CursorKind::Progress,
        CursorKind::Wait,
        CursorKind::Copy,
        CursorKind::Alias,
    ];
    assert!(format_cursor_rule_with(CursorKind::Auto, CssClassNaming::Readable).is_none());
    assert!(format_cursor_rule_with(CursorKind::Auto, CssClassNaming::Compact).is_none());

    let mut readable_seen = HashSet::new();
    let mut compact_seen = HashSet::new();
    for kind in all {
        let (r_cls, r_decl) =
            format_cursor_rule_with(kind, CssClassNaming::Readable).expect("readable cursor");
        let (c_cls, c_decl) =
            format_cursor_rule_with(kind, CssClassNaming::Compact).expect("compact cursor");
        assert_eq!(r_decl, c_decl);
        assert!(r_cls.starts_with("nv-c-"), "{r_cls}");
        assert!(c_cls.starts_with("_c") && c_cls.len() == 3, "{c_cls}");
        assert!(readable_seen.insert(r_cls), "duplicate readable cursor: {r_cls}");
        assert!(compact_seen.insert(c_cls), "duplicate compact cursor: {c_cls}");
    }
}

#[test]
fn compact_hashes_are_fixed_base62_and_preserve_plugin_namespaces() {
    let r = format_content_class_with(CssClassNaming::Readable, "nv-s-", "_s", &[b"opacity:0.5;"]);
    let c = format_content_class_with(CssClassNaming::Compact, "nv-s-", "_s", &[b"opacity:0.5;"]);
    assert_eq!(r.len(), "nv-s-".len() + 8, "{r}");
    assert_eq!(c.len(), "_s".len() + 6, "{c}");
    assert!(c.starts_with("_s"), "{c}");
    assert!(c[2..].bytes().all(|b| b.is_ascii_alphanumeric()), "{c}");

    // Deterministic across calls.
    assert_eq!(
        c,
        format_content_class_with(CssClassNaming::Compact, "nv-s-", "_s", &[b"opacity:0.5;"])
    );

    // Distinct plugin readable prefixes with identical declarations never alias in Compact mode.
    let p_svg = format_plugin_class(CssClassNaming::Compact, "nv-svg-", &[b"color:red;"]);
    let p_prg = format_plugin_class(CssClassNaming::Compact, "nv-p-", &[b"color:red;"]);
    assert!(p_svg.starts_with("_p") && p_svg.len() == 8, "{p_svg}");
    assert!(p_prg.starts_with("_p") && p_prg.len() == 8, "{p_prg}");
    assert_ne!(p_svg, p_prg);
}

#[test]
fn runtime_toggle_emits_shorter_compact_classes_across_all_families() {
    let (store, _) = build_rich_store(Rgba::rgb(15, 23, 42), "#38bdf8");

    let mut readable_web = WebBackend::new().with_css_class_naming(CssClassNaming::Readable);
    readable_web.register_table_system(PluginStyleStub("nv-plug-"));
    let r_ssr = readable_web.render_ssr(&store);

    let mut compact_web = WebBackend::new().with_css_class_naming(CssClassNaming::Compact);
    compact_web.register_table_system(PluginStyleStub("nv-plug-"));
    let c_ssr = compact_web.render_ssr(&store);

    assert_eq!(r_ssr.rule_hashes.len(), c_ssr.rule_hashes.len());
    assert!(
        c_ssr.html.len() < r_ssr.html.len(),
        "compact HTML ({}) should be shorter than readable ({})",
        c_ssr.html.len(),
        r_ssr.html.len()
    );
    assert!(
        c_ssr.style_css.len() < r_ssr.style_css.len(),
        "compact CSS ({}) should be shorter than readable ({})",
        c_ssr.style_css.len(),
        r_ssr.style_css.len()
    );

    // Readable emits verbose tokens; Compact emits short `_` tokens across every category.
    for prefix in ["nv-c-pointer", "nv-s-", "nv-m-", "nv-cq-", "nv-plug-"] {
        assert!(r_ssr.html.contains(prefix), "readable missing {prefix}: {}", r_ssr.html);
        assert!(!c_ssr.html.contains(prefix), "compact leaked {prefix}: {}", c_ssr.html);
    }
    for prefix in ["_c1", "_n", "_s", "_m", "_q", "_p"] {
        assert!(c_ssr.html.contains(prefix), "compact missing {prefix}: {}", c_ssr.html);
        assert!(c_ssr.style_css.contains(&format!(".{prefix}")), "compact CSS missing .{prefix}: {}", c_ssr.style_css);
    }
}

#[test]
fn ssr_variants_and_streaming_respect_explicit_compact_naming() {
    let (dark, _) = build_rich_store(Rgba::rgb(15, 23, 42), "#38bdf8");
    let (light, _) = build_rich_store(Rgba::rgb(248, 250, 252), "#0284c7");

    let mut web = WebBackend::new().with_css_class_naming(CssClassNaming::Compact);
    web.register_table_system(PluginStyleStub("nv-plug-"));
    let ssr = web.render_ssr(&dark);

    let mut reg = WebTableRegistry::new();
    reg.register(PluginStyleStub("nv-plug-"));
    let overrides =
        ssr_style_overrides_with_naming(&dark, &light, &reg, CssClassNaming::Compact).expect("same tree");
    assert!(!overrides.is_empty());
    for ov in &overrides {
        assert!(!ov.selector.contains("nv-plug-"), "compact override leaked readable prefix: {ov:?}");
        // Every class selector emitted by `ssr_style_overrides_with_naming` must exist on the Compact SSR HTML.
        for cls in ov.selector.split('.').filter(|s| !s.is_empty()) {
            assert!(ssr.html.contains(cls), "override class {cls} missing from SSR HTML: {}", ssr.html);
        }
    }

    // Streaming SSR shell + delta inherit backend's Compact naming with zero duplicate rules.
    let mut shell = web.render_ssr_streaming_shell(&dark).expect("streaming shell");
    assert_eq!(shell.style_tracker.class_naming(), CssClassNaming::Compact);
    assert!(shell.ssr.html.contains("_c1") && !shell.ssr.html.contains("nv-c-pointer"));
    let delta = web.render_ssr_subtree_delta(&dark, NodeId::ROOT, &mut shell.style_tracker);
    assert!(delta.rule_hashes.is_empty(), "already-sent compact rules must not be re-emitted: {:?}", delta.rule_hashes);
}

/// Native headless hydration simulator only (`hydrate/native.rs`); wasm32 hydrates a live DOM
/// through `WebBackend::hydrate_into`.
#[cfg(all(not(target_arch = "wasm32"), feature = "hydrate", feature = "ssr"))]
#[test]
fn hydration_auto_infers_naming_from_ssr_hashes_unless_overridden() {
    use nativeview_backend_web::StyleSheetCache;
    use nativeview_engine::StoreBackend;

    let (store, changes) = build_rich_store(Rgba::rgb(15, 23, 42), "#38bdf8");

    // 1. Server renders Compact; default client (Readable in debug) hydrates and infers Compact.
    let mut server = WebBackend::new().with_css_class_naming(CssClassNaming::Compact);
    server.register_table_system(PluginStyleStub("nv-plug-"));
    let compact_ssr = server.render_ssr(&store);

    let mut client = WebBackend::hydrate_from_ssr(&compact_ssr);
    client.register_table_system(PluginStyleStub("nv-plug-"));
    assert_eq!(client.css_class_naming(), CssClassNaming::Compact);
    let seeded_count = client.stylesheet().rule_count();
    client.commit(&store, &changes).expect("hydrate commit");
    // Resolving every node on the client adds zero duplicate rules because the inferred Compact
    // hashes match the seeded SSR hashes 1:1.
    let mut resolve_check = StyleSheetCache::new();
    resolve_check.seed_ssr_hashes(compact_ssr.rule_hashes.iter().map(String::as_str));
    assert_eq!(resolve_check.class_naming(), CssClassNaming::Compact);
    let before = resolve_check.rule_count();
    for id in [NodeId::ROOT, store.children(NodeId::ROOT)[0], store.children(store.children(NodeId::ROOT)[0])[0]] {
        resolve_check.resolve_node(&store, id, client.table_registry());
    }
    assert_eq!(resolve_check.rule_count(), before, "zero new rules when hydration infers Compact");
    assert_eq!(client.stylesheet().rule_count(), seeded_count);

    // 2. Reverse direction: server renders Readable; un-overridden cache infers Readable even if
    //    default were Compact.
    let mut r_server = WebBackend::new().with_css_class_naming(CssClassNaming::Readable);
    r_server.register_table_system(PluginStyleStub("nv-plug-"));
    let readable_ssr = r_server.render_ssr(&store);
    let mut r_cache = StyleSheetCache::new();
    r_cache.seed_ssr_hashes(readable_ssr.rule_hashes.iter().map(String::as_str));
    assert_eq!(r_cache.class_naming(), CssClassNaming::Readable);

    // 3. Explicit override is NEVER clobbered by `seed_ssr_hashes`.
    let mut explicit = StyleSheetCache::new().with_class_naming(CssClassNaming::Readable);
    explicit.seed_ssr_hashes(compact_ssr.rule_hashes.iter().map(String::as_str));
    assert_eq!(explicit.class_naming(), CssClassNaming::Readable);

    // 4. Static shared class `nv-ch` alone does not flip an explicit or default naming mode.
    let mut static_only = StyleSheetCache::new();
    let initial = static_only.class_naming();
    static_only.seed_ssr_hashes(["nv-ch"]);
    assert_eq!(static_only.class_naming(), initial);
}
