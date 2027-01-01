//! `ssr_style_overrides`: restyling a base SSR render into another appearance by content class,
//! per node when a shared base class diverges, and refusing structurally different trees.

use nativeview_backend_web::ssr_variants::{ssr_style_overrides, write_scoped_overrides, SsrVariantMismatch};
use nativeview_backend_web::{ResolvedNodeStyle, WebBackend, WebTableRegistry, WebTableSystem};
use nativeview_tables::tables::{DebugId, Visual};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba, TableSlot};

/// Root with one child per background; equal colors share one SSR content class.
fn tree(backgrounds: &[(u8, u8, u8)]) -> NodeStore {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let nodes: Vec<NodeId> = backgrounds.iter().map(|_| tx.create()).collect();
    tx.set_children(NodeId::ROOT, &nodes);
    for (&n, &(r, g, b)) in nodes.iter().zip(backgrounds) {
        tx.edit::<Visual>(n).background(Rgba::rgb(r, g, b)).border_radius(4.0);
    }
    tx.commit_into(&mut changes);
    store
}

const DARK: (u8, u8, u8) = (9, 9, 11);
const LIGHT: (u8, u8, u8) = (246, 246, 248);
const ACCENT: (u8, u8, u8) = (79, 70, 229);

#[test]
fn identical_appearances_need_no_overrides() {
    let base = tree(&[DARK, ACCENT]);
    let reg = WebTableRegistry::new();
    assert_eq!(ssr_style_overrides(&base, &tree(&[DARK, ACCENT]), &reg), Ok(Vec::new()));
}

#[test]
fn nodes_sharing_a_class_are_restyled_by_that_class_once() {
    let base = tree(&[DARK, DARK, ACCENT]);
    let reg = WebTableRegistry::new();
    let rules = ssr_style_overrides(&base, &tree(&[LIGHT, LIGHT, ACCENT]), &reg).expect("same tree");
    assert_eq!(rules.len(), 1, "{rules:?}");
    let struct_sel = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => ".n",
        nativeview_backend_web::CssClassNaming::Compact => "._n",
    };
    assert!(rules[0].selector.starts_with(struct_sel), "{rules:?}");
    assert!(rules[0].declarations.contains("background:#f6f6f8"), "{rules:?}");

    // The selector is the very class the base SSR HTML carries on both nodes.
    let html = WebBackend::new().render_ssr(&base).html;
    assert_eq!(html.matches(&rules[0].selector[1..]).count(), 2, "{html}");
}

#[test]
fn a_shared_base_class_that_diverges_falls_back_to_node_ids() {
    // Both nodes are DARK in the base, but only the first changes in the variant.
    let base = tree(&[DARK, DARK]);
    let reg = WebTableRegistry::new();
    let rules = ssr_style_overrides(&base, &tree(&[LIGHT, DARK]), &reg).expect("same tree");
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert!(rules[0].selector.starts_with("[data-nv-id=\""), "{rules:?}");
    let html = WebBackend::new().render_ssr(&base).html;
    let attr = &rules[0].selector[1..rules[0].selector.len() - 1];
    assert!(html.contains(attr), "{attr} missing from {html}");
}

#[test]
fn properties_only_the_base_declares_go_back_to_the_layer_before() {
    let reg = WebTableRegistry::new();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    tx.edit::<Visual>(n).background(Rgba::rgb(DARK.0, DARK.1, DARK.2)).border_radius(4.0);
    tx.commit_into(&mut changes);
    let rules = ssr_style_overrides(&store, &tree(&[]), &reg).err();
    assert!(rules.is_some(), "different trees are rejected");

    // Same tree; the variant drops the radius.
    let mut variant = NodeStore::new();
    let mut tx = variant.tx();
    let v = tx.create();
    tx.set_children(NodeId::ROOT, &[v]);
    tx.edit::<Visual>(v).background(Rgba::rgb(LIGHT.0, LIGHT.1, LIGHT.2));
    tx.commit_into(&mut changes);
    let rules = ssr_style_overrides(&store, &variant, &reg).expect("same tree");
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert!(rules[0].declarations.contains("border-radius:revert-layer;"), "{rules:?}");
    assert!(rules[0].declarations.contains("background:#f6f6f8"), "{rules:?}");
}

#[test]
fn overrides_carry_only_the_changed_properties() {
    let reg = WebTableRegistry::new();
    let rules = ssr_style_overrides(&tree(&[DARK]), &tree(&[LIGHT]), &reg).expect("same tree");
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert_eq!(rules[0].declarations, "background:#f6f6f8;", "the unchanged radius stays on the base class");
}

#[test]
fn structurally_different_variants_are_rejected() {
    let base = tree(&[DARK, DARK]);
    let reg = WebTableRegistry::new();
    assert_eq!(ssr_style_overrides(&base, &tree(&[DARK]), &reg), Err(SsrVariantMismatch { node: NodeId::ROOT }));
}

#[test]
fn scoped_output_prefixes_every_selector_and_merges_equal_declarations() {
    let base = tree(&[DARK, ACCENT]);
    let reg = WebTableRegistry::new();
    let rules = ssr_style_overrides(&base, &tree(&[LIGHT, LIGHT]), &reg).expect("same tree");
    assert_eq!(rules.len(), 2);
    let mut css = String::new();
    write_scoped_overrides(&rules, ".x", &mut css);
    assert_eq!(css.matches('{').count(), 2, "equal declarations share one rule in the layer: {css}");
    let struct_sel = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => "html:where(.x) .n",
        nativeview_backend_web::CssClassNaming::Compact => "html:where(.x) ._n",
    };
    assert_eq!(css.matches(struct_sel).count(), 2, "{css}");
}

#[test]
fn plugin_class_rules_diff_when_structural_rule_is_absent_or_unchanged() {
    struct TintPlugin;
    impl WebTableSystem for TintPlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
            let Some(row) = store.try_row::<DebugId>(node) else { return };
            let val = row.slot();
            if !val.is_empty() {
                out.push_hashed_class_rule("nv-plug-", format!("accent-color:{val};"));
            }
        }
    }

    let make = |tint_bare: &str, tint_styled: &str| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let bare = tx.create();
        let styled = tx.create();
        tx.set_children(NodeId::ROOT, &[bare, styled]);
        tx.edit::<DebugId>(bare).slot(tint_bare);
        tx.edit::<DebugId>(styled).slot(tint_styled);
        tx.edit::<Visual>(styled).border_radius(6.0);
        tx.commit_into(&mut ChangeSet::default());
        s
    };

    let mut reg = WebTableRegistry::new();
    reg.register(TintPlugin);

    // 1. Both bare (no structural_rule) and styled (unchanged structural_rule) diff plugin class_rules.
    let dark = make("#38bdf8", "#4ade80");
    let light = make("#0284c7", "#16a34a");
    let rules = ssr_style_overrides(&dark, &light, &reg).expect("same tree");
    assert_eq!(rules.len(), 2, "{rules:?}");
    let plug_sel = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => ".nv-plug-",
        nativeview_backend_web::CssClassNaming::Compact => "._p",
    };
    assert!(
        rules.iter().any(|r| r.selector.starts_with(plug_sel) && r.declarations == "accent-color:#0284c7;"),
        "bare plugin node without structural_rule must emit class override: {rules:?}"
    );
    assert!(
        rules.iter().any(|r| r.selector.contains(plug_sel) && r.declarations == "accent-color:#16a34a;"),
        "styled node with unchanged structural_rule must emit plugin diff only: {rules:?}"
    );

    // 2. Plugin rule present in base, absent in variant -> `:revert-layer;`.
    let cleared = make("", "");
    let unset_rules = ssr_style_overrides(&dark, &cleared, &reg).expect("same tree");
    assert_eq!(unset_rules.len(), 2, "{unset_rules:?}");
    assert!(unset_rules.iter().all(|r| r.declarations == "accent-color:revert-layer;"), "{unset_rules:?}");

    // 3. Plugin rule absent in base (no classes at all on `bare`), added in variant -> `[data-nv-id]`.
    let added = ssr_style_overrides(&cleared, &light, &reg).expect("same tree");
    assert_eq!(added.len(), 2, "{added:?}");
    assert!(
        added.iter().any(|r| r.selector.starts_with("[data-nv-id=\"") && r.declarations == "accent-color:#0284c7;"),
        "classless base node gaining plugin class must fall back to [data-nv-id]: {added:?}"
    );
}

#[test]
fn subset_class_collisions_fall_back_to_node_ids_and_order_after_class_rules() {
    struct TintPlugin;
    impl WebTableSystem for TintPlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
            let Some(row) = store.try_row::<DebugId>(node) else { return };
            let val = row.slot();
            if !val.is_empty() {
                // Intentionally omit trailing `;` to exercise `;` separator hardening.
                out.push_hashed_class_rule("nv-plug-", format!("--nv-plug-tint:{val}"));
            }
        }
    }

    let make = |bg1: (u8, u8, u8), bg2: (u8, u8, u8), tint2: &str| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let plain = tx.create();
        let with_plug = tx.create();
        tx.set_children(NodeId::ROOT, &[plain, with_plug]);
        tx.edit::<Visual>(plain).background(Rgba::rgb(bg1.0, bg1.1, bg1.2));
        tx.edit::<Visual>(with_plug).background(Rgba::rgb(bg2.0, bg2.1, bg2.2));
        tx.edit::<DebugId>(with_plug).slot(tint2);
        tx.commit_into(&mut ChangeSet::default());
        s
    };

    let mut reg = WebTableRegistry::new();
    reg.register(TintPlugin);

    // 1. Plain node has `.n111`, plugin node has `.n111.nv-plug-xxx`. Only plain changes bg:
    //    emitting `.n111 { background:#f6f6f8; }` would clobber `with_plug`, so plain must fall back to `[data-nv-id]`.
    let base = make(DARK, DARK, "#38bdf8");
    let variant_only_plain = make(LIGHT, DARK, "#38bdf8");
    let rules = ssr_style_overrides(&base, &variant_only_plain, &reg).expect("same tree");
    assert_eq!(rules.len(), 1, "{rules:?}");
    assert!(rules[0].selector.starts_with("[data-nv-id=\""), "must not clobber superset node: {rules:?}");
    assert_eq!(rules[0].declarations, "background:#f6f6f8;");

    // 2. Plain changes bg to LIGHT; plugin node keeps DARK bg and changes tint -> plain falls back to `[data-nv-id]`,
    //    plugin node keeps its compound `.n111.nv-plug-xxx`, and `write_scoped_overrides` emits `[data-nv-id]` AFTER class rules.
    let variant_diverge = make(LIGHT, DARK, "#0284c7");
    let rules2 = ssr_style_overrides(&base, &variant_diverge, &reg).expect("same tree");
    assert_eq!(rules2.len(), 2, "{rules2:?}");
    let plug_sel = match nativeview_backend_web::CssClassNaming::default() {
        nativeview_backend_web::CssClassNaming::Readable => ".nv-plug-",
        nativeview_backend_web::CssClassNaming::Compact => "._p",
    };
    assert!(rules2[0].selector.contains(plug_sel), "class rule first: {rules2:?}");
    assert_eq!(rules2[0].declarations, "--nv-plug-tint:#0284c7;");
    assert!(rules2[1].selector.starts_with("[data-nv-id=\""), "node id fallback second: {rules2:?}");
    assert_eq!(rules2[1].declarations, "background:#f6f6f8;");

    let mut css = String::new();
    write_scoped_overrides(&rules2, ".x", &mut css);
    let class_pos = css.find(plug_sel).expect("class selector");
    let id_pos = css.find("[data-nv-id=").expect("id selector");
    assert!(class_pos < id_pos, "write_scoped_overrides must emit class rules before [data-nv-id]: {css}");

    // 3. Compatible shared override: BOTH change bg to LIGHT, plugin node also changes tint ->
    //    plain `.n111` stays a class rule (zero clobber) and `.n111.nv-plug-xxx` updates tint+bg.
    let variant_compat = make(LIGHT, LIGHT, "#0284c7");
    let rules3 = ssr_style_overrides(&base, &variant_compat, &reg).expect("same tree");
    assert!(
        rules3.iter().all(|r| r.selector.starts_with('.')),
        "compatible shared bg override keeps compact class selectors: {rules3:?}"
    );
}

#[test]
fn web_ssr_emits_user_select_and_webkit_prefix_only_when_non_auto() {
    use nativeview_tables::tables::{TextContent, Typography, UserSelect};
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let n_auto = tx.create();
    let n_text = tx.create();
    let n_none = tx.create();
    let n_all = tx.create();
    let n_unset = tx.create();
    tx.set_children(NodeId::ROOT, &[n_auto, n_text, n_none, n_all, n_unset]);
    for (n, us, label) in [
        (n_auto, UserSelect::Auto, "auto"),
        (n_text, UserSelect::Text, "text"),
        (n_none, UserSelect::None, "none"),
        (n_all, UserSelect::All, "all"),
    ] {
        tx.edit::<TextContent>(n).text(label);
        tx.edit::<Typography>(n).user_select(us);
    }
    tx.edit::<TextContent>(n_unset).text("unset");
    tx.edit::<Typography>(n_unset).font_size(14.0);
    tx.commit_into(&mut changes);

    let out = WebBackend::new().render_ssr(&store);
    assert!(
        out.style_css.contains("user-select:auto;-webkit-user-select:auto;"),
        "explicit UserSelect::Auto must emit CSS to override inherited ancestor user-select: {}",
        out.style_css
    );
    assert!(
        out.style_css.contains("user-select:text;-webkit-user-select:text;"),
        "style_css: {}",
        out.style_css
    );
    assert!(
        out.style_css.contains("user-select:none;-webkit-user-select:none;"),
        "style_css: {}",
        out.style_css
    );
    assert!(
        out.style_css.contains("user-select:all;-webkit-user-select:all;"),
        "style_css: {}",
        out.style_css
    );
    // Unset node must NOT emit `user-select:` (explicit auto pair appears once, not twice).
    assert_eq!(
        out.style_css.matches("user-select:auto;-webkit-user-select:auto;").count(),
        1,
        "unset node must omit user-select: {}",
        out.style_css
    );
    assert!(
        out.style_css.contains("{font-size:14px;}"),
        "unset node must emit only font-size without user-select: {}",
        out.style_css
    );

    let raw_html = nativeview_backend_web::WebStoreRenderer::new().render_ssr(&store, NodeId::ROOT);
    assert!(raw_html.contains("user-select:auto;-webkit-user-select:auto;"), "html: {raw_html}");
    assert!(raw_html.contains("user-select:text;-webkit-user-select:text;"), "html: {raw_html}");
    assert!(raw_html.contains("user-select:none;-webkit-user-select:none;"), "html: {raw_html}");
    assert!(raw_html.contains("user-select:all;-webkit-user-select:all;"), "html: {raw_html}");
    assert_eq!(
        raw_html.matches("user-select:auto;-webkit-user-select:auto;").count(),
        1,
        "unset node must omit user-select in raw SSR HTML: {raw_html}"
    );
}

#[test]
fn nested_css_blocks_never_leak_or_corrupt_ssr_style_overrides() {
    struct NestedRulePlugin;
    impl WebTableSystem for NestedRulePlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn resolve_style(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut ResolvedNodeStyle) {
            let Some(row) = store.try_row::<DebugId>(node) else { return };
            let val = row.slot();
            if !val.is_empty() {
                out.push_hashed_class_rule(
                    "nv-nst-",
                    format!("--nv-nested-fg:{val};& .tip{{opacity:0;pointer-events:none;}}& .band:is(:hover,:focus-within) .tip{{opacity:1;}}"),
                );
            }
        }
    }

    let make = |fg: &str| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<DebugId>(n).slot(fg);
        tx.commit_into(&mut ChangeSet::default());
        s
    };

    let mut reg = WebTableRegistry::new();
    reg.register(NestedRulePlugin);

    let dark = make("#38bdf8");
    let light = make("#0284c7");
    let cleared = make("");

    let diff = ssr_style_overrides(&dark, &light, &reg).expect("matching tree");
    assert_eq!(diff.len(), 1, "{diff:?}");
    assert_eq!(diff[0].declarations, "--nv-nested-fg:#0284c7;");

    let unset = ssr_style_overrides(&dark, &cleared, &reg).expect("matching tree");
    assert_eq!(unset.len(), 1, "{unset:?}");
    assert_eq!(unset[0].declarations, "--nv-nested-fg:revert-layer;");
    assert!(
        !unset[0].declarations.contains('{') && !unset[0].declarations.contains("pointer-events"),
        "nested blocks must never leak into overrides: {:?}",
        unset[0].declarations
    );
}

#[test]
fn round_trip_base_plus_overrides_equals_variant_for_every_node() {
    use std::collections::BTreeMap;

    use nativeview_backend_web::ssr_variants::{
        ssr_style_overrides_with_naming, SsrStyleOverride,
    };
    use nativeview_backend_web::CssClassNaming;

    struct TintPlugin;
    impl WebTableSystem for TintPlugin {
        fn slot(&self) -> TableSlot {
            DebugId::slot()
        }
        fn resolve_style(
            &self,
            store: &NodeStore,
            node: NodeId,
            _id_scope: Option<&str>,
            out: &mut ResolvedNodeStyle,
        ) {
            let Some(row) = store.try_row::<DebugId>(node) else { return };
            let val = row.slot();
            if !val.is_empty() {
                out.push_hashed_class_rule(
                    "nv-rt-",
                    format!("--nv-rt-tint:{val};& .nested{{opacity:0;}}"),
                );
            }
        }
    }

    fn parse_top_decls(css: &str) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        let bytes = css.as_bytes();
        let (mut depth, mut start, mut quote) = (0usize, 0usize, 0u8);
        for (i, &b) in bytes.iter().enumerate() {
            if quote != 0 {
                if b == quote && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
                    quote = 0;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = b,
                b'{' => depth += 1,
                b'}' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 {
                        start = i + 1;
                    }
                }
                b';' if depth == 0 => {
                    if let Some((p, v)) = css[start..i].split_once(':') {
                        let p = p.trim();
                        if !p.is_empty() {
                            out.insert(p.to_owned(), v.trim().to_owned());
                        }
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        if depth == 0 && start < bytes.len()
            && let Some((p, v)) = css[start..].split_once(':')
        {
            let p = p.trim();
            if !p.is_empty() {
                out.insert(p.to_owned(), v.trim().to_owned());
            }
        }
        out
    }

    fn extract_node_classes_and_decls(
        store: &NodeStore,
        naming: CssClassNaming,
    ) -> BTreeMap<NodeId, (Vec<String>, BTreeMap<String, String>)> {
        let mut rules_by_class: BTreeMap<String, String> = BTreeMap::new();
        let mut html_by_node: BTreeMap<NodeId, (Vec<String>, BTreeMap<String, String>)> = BTreeMap::new();

        // Use the public SSR output to read every class stylesheet rule and every node's classes.
        let mut backend = WebBackend::new();
        backend.set_css_class_naming(naming);
        backend.table_registry_mut().register(TintPlugin);
        let ssr = backend.render_ssr(store);
        // Walk top-level balanced CSS blocks inside `@layer nv-s { ... }` directly so decimal
        // values like `0.5` inside skipped rules never fool a `.` scan.
        fn parse_class_rules(css: &str, out: &mut BTreeMap<String, String>) {
            let bytes = css.as_bytes();
            let mut i = 0usize;
            let mut quote = 0u8;
            while i < bytes.len() {
                let start = i;
                let mut open = None;
                while i < bytes.len() {
                    let b = bytes[i];
                    if quote != 0 {
                        if b == quote && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
                            quote = 0;
                        }
                        i += 1;
                        continue;
                    }
                    match b {
                        b'"' | b'\'' => quote = b,
                        b'{' => {
                            open = Some(i);
                            i += 1;
                            break;
                        }
                        b';' => {
                            i += 1;
                            break;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                let Some(brace) = open else { continue };
                let prelude = css[start..brace].trim();
                let body_start = i;
                let mut depth = 1usize;
                while i < bytes.len() && depth > 0 {
                    let b = bytes[i];
                    if quote != 0 {
                        if b == quote && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') {
                            quote = 0;
                        }
                        i += 1;
                        continue;
                    }
                    match b {
                        b'"' | b'\'' => quote = b,
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                if depth != 0 {
                    break;
                }
                let body = &css[body_start..i - 1];
                if prelude.starts_with("@layer") {
                    parse_class_rules(body, out);
                } else if !prelude.starts_with('@') {
                    for sel in prelude.split(',') {
                        let s = sel.trim();
                        if let Some(cls) = s.strip_prefix('.')
                            && !cls.is_empty()
                            && !cls.contains(['.', ' ', '>', ',', ':', '@', '[', '{', '}'])
                        {
                            out.insert(cls.to_owned(), body.to_owned());
                        }
                    }
                }
            }
        }
        parse_class_rules(&ssr.style_css, &mut rules_by_class);

        // Parse each element's `data-nv-id="N"` and `class="..."` from the rendered HTML.
        let mut h = ssr.html.as_str();
        while let Some(pos) = h.find("data-nv-id=\"") {
            h = &h[pos + "data-nv-id=\"".len()..];
            let Some(id_end) = h.find('"') else { break };
            let raw_id: u32 = h[..id_end].parse().expect("numeric data-nv-id");
            let tag_end = h.find('>').unwrap_or(h.len());
            let tag_tail = &h[id_end + 1..tag_end];
            let classes = if let Some(cpos) = tag_tail.find("class=\"") {
                let after = &tag_tail[cpos + "class=\"".len()..];
                let cend = after.find('"').unwrap_or(after.len());
                after[..cend]
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect()
            } else {
                Vec::new()
            };
            let inline = tag_tail.split_once("style=\"").and_then(|(_, style)| style.split_once('"'));
            let inline = inline.map_or_else(BTreeMap::new, |(style, _)| parse_top_decls(style));
            html_by_node.insert(NodeId::from_raw(raw_id).expect("valid node id"), (classes, inline));
            h = &h[tag_end..];
        }

        let mut out = BTreeMap::new();
        for (node, (classes, inline)) in html_by_node {
            let mut decls = BTreeMap::new();
            for cls in &classes {
                if let Some(body) = rules_by_class.get(cls) {
                    decls.extend(parse_top_decls(body));
                }
            }
            decls.extend(inline);
            out.insert(node, (classes, decls));
        }
        out
    }

    fn selector_matches(sel: &str, node: NodeId, classes: &[String]) -> bool {
        if let Some(rest) = sel.strip_prefix("[data-nv-id=\"")
            && let Some(id_str) = rest.strip_suffix("\"]")
        {
            return id_str.parse::<u32>().ok() == Some(node.raw());
        }
        if let Some(cls_chain) = sel.strip_prefix('.') {
            return cls_chain
                .split('.')
                .all(|c| classes.iter().any(|present| present == c));
        }
        false
    }

    fn apply_overrides(
        base_map: &BTreeMap<NodeId, (Vec<String>, BTreeMap<String, String>)>,
        rules: &[SsrStyleOverride],
    ) -> BTreeMap<NodeId, BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        for (&node, (classes, decls)) in base_map {
            let mut merged = decls.clone();
            // Apply class rules first, then `[data-nv-id]` fallbacks (mirroring CSS cascade order).
            for is_id_pass in [false, true] {
                for rule in rules {
                    let is_id = rule.selector.starts_with("[data-nv-id=");
                    if is_id != is_id_pass {
                        continue;
                    }
                    if selector_matches(&rule.selector, node, classes) {
                        for (prop, val) in parse_top_decls(&rule.declarations) {
                            if val == "revert-layer" {
                                merged.remove(&prop);
                            } else {
                                merged.insert(prop, val.trim_end_matches("!important").to_owned());
                            }
                        }
                    }
                }
            }
            out.insert(node, merged);
        }
        out
    }

    // Build base + variant exercising:
    //  n0, n1: shared base class, uniform change -> class override
    //  n2, n3: shared base class, diverging change + property dropped -> `[data-nv-id]` + `:revert-layer;`
    //  n4:     subset class + plugin class collision
    //  n5:     classless in base, gains style + plugin in variant -> `[data-nv-id]`
    let build = |variant: bool| {
        let mut s = NodeStore::new();
        let mut tx = s.tx();
        let nodes: Vec<NodeId> = (0..6).map(|_| tx.create()).collect();
        tx.set_children(NodeId::ROOT, &nodes);
        if !variant {
            for &n in &[nodes[0], nodes[1]] {
                tx.edit::<Visual>(n).background(Rgba::rgb(DARK.0, DARK.1, DARK.2)).border_radius(4.0);
            }
            tx.edit::<Visual>(nodes[2])
                .background(Rgba::rgb(ACCENT.0, ACCENT.1, ACCENT.2))
                .border_radius(8.0)
                .opacity(0.5);
            tx.edit::<Visual>(nodes[3])
                .background(Rgba::rgb(ACCENT.0, ACCENT.1, ACCENT.2))
                .border_radius(8.0)
                .opacity(0.5);
            tx.edit::<Visual>(nodes[4]).background(Rgba::rgb(DARK.0, DARK.1, DARK.2)).border_radius(4.0);
            tx.edit::<DebugId>(nodes[4]).slot("#38bdf8");
            // nodes[5]: intentionally classless in base
        } else {
            for &n in &[nodes[0], nodes[1]] {
                tx.edit::<Visual>(n).background(Rgba::rgb(LIGHT.0, LIGHT.1, LIGHT.2)).border_radius(4.0);
            }
            // n2 drops border_radius & switches bg + opacity; n3 stays identical to base
            tx.edit::<Visual>(nodes[2])
                .background(Rgba::rgb(LIGHT.0, LIGHT.1, LIGHT.2))
                .opacity(0.75);
            tx.edit::<Visual>(nodes[3])
                .background(Rgba::rgb(ACCENT.0, ACCENT.1, ACCENT.2))
                .border_radius(8.0)
                .opacity(0.5);
            // n4 keeps DARK bg (collides with n0/n1 base class!) and changes plugin tint
            tx.edit::<Visual>(nodes[4]).background(Rgba::rgb(DARK.0, DARK.1, DARK.2)).border_radius(4.0);
            tx.edit::<DebugId>(nodes[4]).slot("#0284c7");
            // n5 gains both visual and plugin declarations
            tx.edit::<Visual>(nodes[5]).background(Rgba::rgb(LIGHT.0, LIGHT.1, LIGHT.2));
            tx.edit::<DebugId>(nodes[5]).slot("#16a34a");
        }
        tx.commit_into(&mut ChangeSet::default());
        s
    };

    let mut reg = WebTableRegistry::new();
    reg.register(TintPlugin);
    let base = build(false);
    let variant = build(true);

    for naming in [CssClassNaming::Readable, CssClassNaming::Compact] {
        let rules = ssr_style_overrides_with_naming(&base, &variant, &reg, naming)
            .expect("matching trees");
        let base_map = extract_node_classes_and_decls(&base, naming);
        let variant_map: BTreeMap<NodeId, BTreeMap<String, String>> =
            extract_node_classes_and_decls(&variant, naming)
                .into_iter()
                .map(|(id, (_, d))| (id, d))
                .collect();
        let applied = apply_overrides(&base_map, &rules);
        assert_eq!(
            applied, variant_map,
            "base + overrides must equal variant for every node ({naming:?}), rules={rules:?}"
        );
    }
}
