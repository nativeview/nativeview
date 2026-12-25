//! Appearance variants for static SSR.
//!
//! A static page is rendered once (the *base* appearance), but its first paint must already match
//! the visitor's appearance (light/dark, increased contrast) before the client hydrates. Rendering
//! the same tree again under another appearance and diffing each node's resolved structural
//! declarations yields override rules that hosts emit unlayered (so they beat the base
//! `@layer nv-s` rules) inside the matching `@media` condition. Hydration is unaffected: the
//! overrides only restyle, and tags and node ids stay identical.
//!
//! Semantic token palettes (`:root` and `[data-nv-theme]` `--nv-*` custom properties) are diffed
//! the same way, so `var(--nv-*)` colors also match the variant before hydration.
//!
//! Hover/focus state rules and responsive patches keep their base colors until hydration.

use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_store::{NodeId, NodeStore};

use crate::css::CssClassNaming;
use crate::css::tokens::format_token_palette_rules;
use crate::stylesheet::{SnapshotMemo, resolve_store_node_style_with_naming};
use crate::table_system::WebTableRegistry;

/// One override rule: a selector matching SSR-rendered nodes (`.n1a2b3c4d` content class, or
/// `[data-nv-id="N"]` when nodes sharing a base class diverge) and the declarations they take
/// under the variant appearance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrStyleOverride {
    /// CSS selector targeting nodes whose appearance diverges under this variant.
    pub selector: String,
    /// CSS declarations applied under the variant media query.
    pub declarations: String,
}

/// The variant tree is not the base tree (different children at `node`), so node-keyed overrides
/// would restyle the wrong elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SsrVariantMismatch {
    /// First [`NodeId`] whose structure diverged between base and variant renders.
    pub node: NodeId,
}

impl std::fmt::Display for SsrVariantMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SSR appearance variant diverges structurally at node {}",
            self.node.raw()
        )
    }
}

impl std::error::Error for SsrVariantMismatch {}

/// Byte-offset span `(prop_start, prop_end, val_start, val_end)` into a declaration string,
/// allowing reusable `Vec` scratch buffers with zero per-node allocations or lifetime issues.
type DeclSpan = (usize, usize, usize, usize);

/// Parses top-level `(property, value)` declaration spans into `out`, skipping nested `{ ... }`
/// blocks so CSS Nesting rules (`& .child{...}`) are never split on inner `;` or turned into `:unset;`.
fn parse_decl_spans(decls: &str, out: &mut Vec<DeclSpan>) {
    out.clear();
    let (bytes, mut depth, mut start, mut quote) = (decls.as_bytes(), 0usize, 0usize, 0u8);
    let push_slice = |out: &mut Vec<DeclSpan>, from: usize, to: usize| {
        if let Some(rel_colon) = decls[from..to].find(':') {
            let colon = from + rel_colon;
            let raw_p = &decls[from..colon];
            let trimmed = raw_p.trim();
            if !trimmed.is_empty() {
                let lead = raw_p.len() - raw_p.trim_start().len();
                let p_start = from + lead;
                let p_end = p_start + trimmed.len();
                out.push((p_start, p_end, colon + 1, to));
            }
        }
    };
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
                push_slice(out, start, i);
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth == 0 && start < bytes.len() {
        push_slice(out, start, bytes.len());
    }
}

#[inline]
fn last_decl_in<'a>(src: &'a str, spans: &[DeclSpan], prop: &str) -> Option<&'a str> {
    spans
        .iter()
        .rev()
        .find(|&&(ps, pe, _, _)| &src[ps..pe] == prop)
        .map(|&(_, _, vs, ve)| &src[vs..ve])
}

/// Only what the variant changes: its effective properties differing from `base` (last-wins when
/// a plugin class rule overrides a structural declaration), plus `prop:unset` for properties only
/// `base` declares.
fn override_declarations_with_scratch(
    base: &str,
    variant: &str,
    base_spans: &mut Vec<DeclSpan>,
    var_spans: &mut Vec<DeclSpan>,
    seen: &mut Vec<(usize, usize)>,
) -> String {
    if base == variant {
        return String::new();
    }
    parse_decl_spans(base, base_spans);
    parse_decl_spans(variant, var_spans);
    let mut out = String::new();
    seen.clear();
    for &(ps, pe, _, _) in var_spans.iter() {
        let prop = &variant[ps..pe];
        if !seen.iter().any(|&(s, e)| &variant[s..e] == prop) {
            seen.push((ps, pe));
            if let Some(value) = last_decl_in(variant, var_spans, prop)
                && last_decl_in(base, base_spans, prop) != Some(value)
            {
                out.extend([prop, ":", value, ";"]);
            }
        }
    }
    seen.clear();
    for &(ps, pe, _, _) in base_spans.iter() {
        let prop = &base[ps..pe];
        if !seen.iter().any(|&(s, e)| &base[s..e] == prop)
            && last_decl_in(variant, var_spans, prop).is_none()
        {
            seen.push((ps, pe));
            out.extend([prop, ":unset;"]);
        }
    }
    out
}

fn node_style_rules(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    naming: CssClassNaming,
) -> (Vec<String>, String) {
    let resolved =
        resolve_store_node_style_with_naming(store, id, systems, true, None, naming, |_| true);
    let mut classes = Vec::new();
    let mut decls = String::new();
    let base_rules = resolved
        .base_class_rules
        .into_iter()
        .map(|(c, d)| (c.into_owned(), d.into_owned()));
    for (cls, d) in base_rules
        .chain(resolved.structural_rule)
        .chain(resolved.class_rules)
    {
        if !classes.contains(&cls) {
            classes.push(cls);
        }
        if !d.is_empty() {
            if !decls.is_empty() && !decls.ends_with(';') && !decls.ends_with('}') {
                decls.push(';');
            }
            decls.push_str(&d);
        }
    }
    (classes, decls)
}

fn node_style_decls(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    naming: CssClassNaming,
) -> String {
    let resolved =
        resolve_store_node_style_with_naming(store, id, systems, true, None, naming, |_| true);
    let mut decls = String::new();
    let mut append = |d: &str| {
        if !d.is_empty() {
            if !decls.is_empty() && !decls.ends_with(';') && !decls.ends_with('}') {
                decls.push(';');
            }
            decls.push_str(d);
        }
    };
    for (_, d) in &resolved.base_class_rules {
        append(d.as_ref());
    }
    if let Some((_, d)) = &resolved.structural_rule {
        append(d.as_str());
    }
    for (_, d) in &resolved.class_rules {
        append(d.as_str());
    }
    decls
}

/// Token palette overrides (`:root` / `[data-nv-theme="…"]` `--nv-*` declarations) restyling
/// `base`'s palettes into `variant`'s, per selector.
fn palette_overrides(
    base: &[(String, String)],
    variant: &NodeStore,
    out: &mut Vec<SsrStyleOverride>,
) {
    let variant = format_token_palette_rules(variant, None);
    let (mut base_spans, mut var_spans, mut seen) = (Vec::new(), Vec::new(), Vec::new());
    let lookup = |rules: &[(String, String)], sel: &str| {
        rules
            .iter()
            .find(|(s, _)| s == sel)
            .map_or(String::new(), |(_, d)| d.clone())
    };
    let selectors = variant.iter().map(|(s, _)| s).chain(
        base.iter()
            .map(|(s, _)| s)
            .filter(|s| !variant.iter().any(|(v, _)| v == *s)),
    );
    for selector in selectors {
        let declarations = override_declarations_with_scratch(
            &lookup(base, selector),
            &lookup(&variant, selector),
            &mut base_spans,
            &mut var_spans,
            &mut seen,
        );
        if !declarations.is_empty() {
            out.push(SsrStyleOverride {
                selector: selector.clone(),
                declarations,
            });
        }
    }
}

fn finalize_overrides(
    by_classes: BTreeMap<Vec<String>, Vec<(NodeId, String)>>,
    mut by_node: Vec<(NodeId, String)>,
) -> Vec<SsrStyleOverride> {
    let buckets: Vec<_> = by_classes.into_iter().collect();
    let mut class_to_buckets: HashMap<&str, Vec<usize>> = HashMap::default();
    for (idx, (classes, _)) in buckets.iter().enumerate() {
        for cls in classes {
            class_to_buckets.entry(cls.as_str()).or_default().push(idx);
        }
    }

    let mut first_parsed = Vec::new();
    let mut other_parsed = Vec::new();
    let mut out = Vec::new();
    for (idx, (classes, nodes)) in buckets.iter().enumerate() {
        if !nodes.iter().any(|(_, d)| !d.is_empty()) {
            continue;
        }
        let first = &nodes[0].1;
        let same = !first.is_empty() && nodes.iter().all(|(_, d)| d == first);
        let safe = if same {
            parse_decl_spans(first, &mut first_parsed);
            class_to_buckets
                .get(classes[0].as_str())
                .into_iter()
                .flatten()
                .all(|&other| {
                    let (oc, on) = &buckets[other];
                    other == idx
                        || oc.len() < classes.len()
                        || !classes.iter().all(|c| oc.contains(c))
                        || on.iter().all(|(_, nd)| {
                            parse_decl_spans(nd, &mut other_parsed);
                            first_parsed.iter().all(|&(ps, pe, vs, ve)| {
                                last_decl_in(nd, &other_parsed, &first[ps..pe])
                                    == Some(&first[vs..ve])
                            })
                        })
                })
        } else {
            false
        };
        if safe {
            out.push(SsrStyleOverride {
                selector: format!(".{}", classes.join(".")),
                declarations: first.clone(),
            });
        } else {
            by_node.extend(nodes.iter().filter(|(_, d)| !d.is_empty()).cloned());
        }
    }
    by_node.sort_by_key(|(id, _)| id.raw());
    out.extend(
        by_node
            .into_iter()
            .map(|(id, declarations)| SsrStyleOverride {
                selector: format!("[data-nv-id=\"{}\"]", id.raw()),
                declarations,
            }),
    );
    out
}

struct BaseNode {
    id: NodeId,
    children: usize,
    style: Rc<BaseStyle>,
}

struct BaseStyle {
    classes: Vec<String>,
    declarations: String,
}

/// Pre-resolved base-appearance node styles for diffing one [`NodeStore`] against multiple
/// variant appearances without recomputing the base style rules on every variant. It does not
/// borrow the base store, so the same surface can switch its appearance and be diffed again.
/// A switch may mount parts of the page anew, under new ids, so nodes are matched by their place
/// in the tree.
pub struct SsrBaseStyleSnapshot<'a> {
    systems: &'a WebTableRegistry,
    naming: CssClassNaming,
    nodes: Vec<BaseNode>,
    palettes: Vec<(String, String)>,
}

impl<'a> SsrBaseStyleSnapshot<'a> {
    /// Resolves and caches every node's base classes and declarations in DFS traversal order.
    pub fn new(base: &NodeStore, systems: &'a WebTableRegistry, naming: CssClassNaming) -> Self {
        let mut nodes = Vec::new();
        let mut styles = SnapshotMemo::new();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            let children = base.children(id);
            stack.extend_from_slice(children);
            let style = styles.resolve(base, id, systems, || {
                let (classes, declarations) = node_style_rules(base, id, systems, naming);
                BaseStyle { classes, declarations }
            });
            nodes.push(BaseNode { id, children: children.len(), style });
        }
        Self {
            systems,
            naming,
            nodes,
            palettes: format_token_palette_rules(base, None),
        }
    }

    /// Computes override rules that restyle the base into `variant` using the cached base rules.
    pub fn overrides_for(
        &self,
        variant: &NodeStore,
    ) -> Result<Vec<SsrStyleOverride>, SsrVariantMismatch> {
        let mut by_classes: BTreeMap<Vec<String>, Vec<(NodeId, String)>> = BTreeMap::new();
        let mut by_node: Vec<(NodeId, String)> = Vec::new();
        let mut base_scratch = Vec::new();
        let mut var_scratch = Vec::new();
        let mut seen_scratch = Vec::new();

        let mut styles = SnapshotMemo::new();
        // Differences by the addresses of the two styles, which the entry keeps alive.
        let mut diffs: HashMap<(*const BaseStyle, *const String), (Rc<String>, String)> =
            HashMap::default();
        // Walks `variant` in the order `new` walked the base.
        let mut stack = vec![NodeId::ROOT];
        for BaseNode { id, children, style } in &self.nodes {
            let variant_id = stack.pop().ok_or(SsrVariantMismatch { node: *id })?;
            let variant_children = variant.children(variant_id);
            if variant_children.len() != *children {
                return Err(SsrVariantMismatch { node: *id });
            }
            stack.extend_from_slice(variant_children);
            let variant_style = styles.resolve(variant, variant_id, self.systems, || {
                node_style_decls(variant, variant_id, self.systems, self.naming)
            });
            let (_, diff) = diffs
                .entry((Rc::as_ptr(style), Rc::as_ptr(&variant_style)))
                .or_insert_with(|| {
                    let diff = override_declarations_with_scratch(
                        &style.declarations,
                        &variant_style,
                        &mut base_scratch,
                        &mut var_scratch,
                        &mut seen_scratch,
                    );
                    (variant_style, diff)
                });
            let diff = diff.clone();
            let classes = &style.classes;
            if !classes.is_empty() {
                if let Some(bucket) = by_classes.get_mut(classes) {
                    bucket.push((*id, diff));
                } else {
                    by_classes.insert(classes.clone(), vec![(*id, diff)]);
                }
            } else if !diff.is_empty() {
                by_node.push((*id, diff));
            }
        }

        let mut out = finalize_overrides(by_classes, by_node);
        palette_overrides(&self.palettes, variant, &mut out);
        Ok(out)
    }
}

/// Override rules that restyle `base`'s SSR output into `variant`'s appearance across both core
/// structural rules and `WebTableSystem::resolve_style` class rules, using [`CssClassNaming::default`].
pub fn ssr_style_overrides(
    base: &NodeStore,
    variant: &NodeStore,
    systems: &WebTableRegistry,
) -> Result<Vec<SsrStyleOverride>, SsrVariantMismatch> {
    ssr_style_overrides_with_naming(base, variant, systems, CssClassNaming::default())
}

/// Same as [`ssr_style_overrides`] with an explicit [`CssClassNaming`] mode matching the SSR
/// pass that produced `base`'s HTML.
pub fn ssr_style_overrides_with_naming(
    base: &NodeStore,
    variant: &NodeStore,
    systems: &WebTableRegistry,
    naming: CssClassNaming,
) -> Result<Vec<SsrStyleOverride>, SsrVariantMismatch> {
    SsrBaseStyleSnapshot::new(base, systems, naming).overrides_for(variant)
}

/// Writes `rules` as CSS with every selector prefixed by `scope` (e.g. `html[data-theme-mode="light"]`),
/// merging identical declarations while emitting `[data-nv-id]` fallbacks strictly after class rules.
/// A `:root` palette rule binds to the scope element itself (`<scope>:root`), so `scope` must
/// match the document element for it to apply.
pub fn write_scoped_overrides(rules: &[SsrStyleOverride], scope: &str, out: &mut String) {
    let mut by_decls: BTreeMap<(bool, &str), Vec<&str>> = BTreeMap::new();
    for rule in rules {
        let is_id = rule.selector.starts_with("[data-nv-id=");
        by_decls
            .entry((is_id, &rule.declarations))
            .or_default()
            .push(&rule.selector);
    }
    for ((_, decls), selectors) in by_decls {
        for (i, sel) in selectors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let combinator = if *sel == ":root" { "" } else { " " };
            out.extend([scope, combinator, sel]);
        }
        out.extend(["{", decls, "}"]);
    }
}

#[cfg(test)]
mod snapshot_tests {
    use nativeview_abi::ColorRgba;
    use nativeview_store::{ChangeSet, Rgba};
    use nativeview_abi::SemanticColor;
    use nativeview_tables::tables::{Typography, Visual};

    use super::*;

    fn build_store(bg: Rgba, fg: Rgba, second_fg: Rgba) -> NodeStore {
        let mut store = NodeStore::new();
        {
            let mut changes = ChangeSet::default();
            let mut tx = store.tx();
            tx.edit::<Visual>(NodeId::ROOT).background(bg);
            let c1 = tx.create();
            let c2 = tx.create();
            tx.set_children(NodeId::ROOT, &[c1, c2]);
            tx.edit::<Typography>(c1).color(fg);
            tx.edit::<Typography>(c2).color(second_fg);
            tx.commit_into(&mut changes);
        }
        store
    }

    #[test]
    fn base_style_snapshot_matches_direct_overrides_for_multiple_variants() {
        let systems = WebTableRegistry::new();
        let base = build_store(
            Rgba::rgb(10, 10, 12),
            Rgba::rgb(240, 240, 240),
            Rgba::rgb(240, 240, 240),
        );
        let light = build_store(
            Rgba::rgb(255, 255, 255),
            Rgba::rgb(20, 20, 22),
            Rgba::rgb(20, 20, 22),
        );
        let diverged = build_store(
            Rgba::rgb(250, 250, 250),
            Rgba::rgb(15, 15, 15),
            Rgba::rgb(80, 80, 90),
        );

        let snap = SsrBaseStyleSnapshot::new(&base, &systems, CssClassNaming::default());
        for variant in [&light, &diverged] {
            let direct = ssr_style_overrides_with_naming(
                &base,
                variant,
                &systems,
                CssClassNaming::default(),
            );
            let cached = snap.overrides_for(variant);
            assert_eq!(cached, direct);
        }
    }

    /// Mounting a part of the page anew gives it new ids; the rules still name the base's.
    #[test]
    fn a_remounted_subtree_is_matched_by_place_and_another_shape_is_a_mismatch() {
        let systems = WebTableRegistry::new();
        let (dark, ink, light, paper) = (
            Rgba::rgb(10, 10, 12),
            Rgba::rgb(240, 240, 240),
            Rgba::rgb(255, 255, 255),
            Rgba::rgb(20, 20, 22),
        );
        let base = build_store(dark, ink, ink);
        let fresh = build_store(light, paper, Rgba::rgb(80, 80, 90));
        let snap = SsrBaseStyleSnapshot::new(&base, &systems, CssClassNaming::default());

        let mut switched = build_store(dark, ink, ink);
        let mut changes = ChangeSet::default();
        let mut tx = switched.tx();
        tx.edit::<Visual>(NodeId::ROOT).background(light);
        let (c1, c2) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[c1, c2]);
        tx.edit::<Typography>(c1).color(paper);
        tx.edit::<Typography>(c2).color(Rgba::rgb(80, 80, 90));
        tx.commit_into(&mut changes);
        assert_ne!(switched.children(NodeId::ROOT), base.children(NodeId::ROOT));
        let rules = snap.overrides_for(&switched).expect("same shape");
        assert_eq!(Ok(&rules), snap.overrides_for(&fresh).as_ref());

        let mut tx = switched.tx();
        tx.set_children(NodeId::ROOT, &[c1]);
        tx.commit_into(&mut changes);
        assert_eq!(snap.overrides_for(&switched), Err(SsrVariantMismatch { node: NodeId::ROOT }));
    }

    fn palette_store(bg: ColorRgba, border: ColorRgba) -> NodeStore {
        let mut store = NodeStore::new();
        let mut colors = [ColorRgba::TRANSPARENT; nativeview_store::SEMANTIC_COLOR_COUNT];
        colors[0] = bg;
        colors[2] = border;
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.set_root_token_palette(colors);
        tx.commit_into(&mut changes);
        store
    }

    #[test]
    fn root_palette_changes_become_scoped_root_overrides() {
        let systems = WebTableRegistry::new();
        let dark = palette_store(ColorRgba::rgb(9, 9, 11), ColorRgba::rgb(40, 40, 44));
        let light = palette_store(ColorRgba::rgb(255, 255, 255), ColorRgba::rgb(40, 40, 44));
        let snap = SsrBaseStyleSnapshot::new(&dark, &systems, CssClassNaming::default());

        assert_eq!(
            snap.overrides_for(&dark),
            Ok(Vec::new()),
            "same palette needs no override"
        );
        let rules = snap.overrides_for(&light).expect("same tree");
        assert_eq!(
            rules,
            ssr_style_overrides_with_naming(&dark, &light, &systems, CssClassNaming::default())
                .unwrap()
        );
        let [rule] = rules.as_slice() else {
            panic!("one palette rule: {rules:?}")
        };
        assert_eq!(rule.selector, ":root");
        // Only the changed role (the first, background) is overridden; the unchanged border is not.
        assert_eq!(
            rule.declarations.matches("--nv-").count(),
            1,
            "{}",
            rule.declarations
        );
        assert!(
            rule.declarations
                .starts_with(&format!("--nv-{}:", SemanticColor::NAMES[0])),
            "{}",
            rule.declarations
        );

        let mut css = String::new();
        write_scoped_overrides(&rules, "html[data-nv-appearance=\"light\"]", &mut css);
        assert!(
            css.starts_with("html[data-nv-appearance=\"light\"]:root{--nv-"),
            "{css}"
        );
    }
}
