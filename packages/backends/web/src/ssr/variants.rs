//! Appearance variants for static SSR.
//!
//! A static page is rendered once (the *base* appearance), but its first paint must already match
//! the visitor's appearance (light/dark, increased contrast) before the client hydrates. Rendering
//! the same tree again under another appearance and diffing each node's resolved structural
//! declarations yields override rules that hosts emit unlayered (so they beat the base
//! `@layer nv-s` rules) inside the matching `@media` condition. Hydration is unaffected: the
//! overrides only restyle, and tags and node ids stay identical.
//!
//! Hover/focus state rules and responsive patches keep their base colors until hydration.

use std::collections::BTreeMap;

use nativeview_abi::hash::HashMap;
use nativeview_store::{NodeId, NodeStore};

use crate::css::CssClassNaming;
use crate::stylesheet::resolve_store_node_style_with_naming;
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
        write!(f, "SSR appearance variant diverges structurally at node {}", self.node.raw())
    }
}

impl std::error::Error for SsrVariantMismatch {}

/// Yields top-level `(property, value)` declarations, skipping nested `{ ... }` blocks so CSS
/// Nesting rules (`& .child{...}`) are never split on inner `;` or turned into broken `:unset;`.
fn declarations(decls: &str) -> impl DoubleEndedIterator<Item = (&str, &str)> {
    let mut out = Vec::new();
    let (bytes, mut depth, mut start, mut quote) = (decls.as_bytes(), 0usize, 0usize, 0u8);
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote && bytes.get(i.wrapping_sub(1)) != Some(&b'\\') { quote = 0; }
            continue;
        }
        match b {
            b'"' | b'\'' => quote = b,
            b'{' => depth += 1,
            b'}' if depth > 0 => { depth -= 1; if depth == 0 { start = i + 1; } }
            b';' if depth == 0 => {
                if let Some((p, v)) = decls[start..i].split_once(':') {
                    let p = p.trim();
                    if !p.is_empty() { out.push((p, v)); }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth == 0 && start < bytes.len()
        && let Some((p, v)) = decls[start..].split_once(':')
    {
        let p = p.trim();
        if !p.is_empty() { out.push((p, v)); }
    }
    out.into_iter()
}

fn last_decl<'a>(decls: &'a str, prop: &str) -> Option<&'a str> {
    declarations(decls).rev().find(|(p, _)| *p == prop).map(|(_, v)| v)
}

/// Only what the variant changes: its effective properties differing from `base` (last-wins when
/// a plugin class rule overrides a structural declaration), plus `prop:unset` for properties only
/// `base` declares.
fn override_declarations(base: &str, variant: &str) -> String {
    if base == variant {
        return String::new();
    }
    let mut out = String::new();
    let mut seen: Vec<&str> = Vec::new();
    for (prop, _) in declarations(variant) {
        if !seen.contains(&prop) {
            seen.push(prop);
            if let Some(value) = last_decl(variant, prop) && last_decl(base, prop) != Some(value) {
                out.extend([prop, ":", value, ";"]);
            }
        }
    }
    seen.clear();
    for (prop, _) in declarations(base) {
        if !seen.contains(&prop) && last_decl(variant, prop).is_none() {
            seen.push(prop);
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
    let resolved = resolve_store_node_style_with_naming(store, id, systems, true, None, naming, |_| true);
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
    let mut by_classes: BTreeMap<Vec<String>, Vec<(NodeId, String)>> = BTreeMap::new();
    let mut by_node: Vec<(NodeId, String)> = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if !variant.is_live(id) || base.children(id) != variant.children(id) {
            return Err(SsrVariantMismatch { node: id });
        }
        stack.extend_from_slice(base.children(id));
        let (classes, base_decls) = node_style_rules(base, id, systems, naming);
        let (_, variant_decls) = node_style_rules(variant, id, systems, naming);
        let diff = override_declarations(&base_decls, &variant_decls);
        if !classes.is_empty() {
            by_classes.entry(classes).or_default().push((id, diff));
        } else if !diff.is_empty() {
            by_node.push((id, diff));
        }
    }

    let buckets: Vec<_> = by_classes.into_iter().collect();
    let mut class_to_buckets: HashMap<&str, Vec<usize>> = HashMap::default();
    for (idx, (classes, _)) in buckets.iter().enumerate() {
        for cls in classes {
            class_to_buckets.entry(cls.as_str()).or_default().push(idx);
        }
    }

    let mut out = Vec::new();
    for (idx, (classes, nodes)) in buckets.iter().enumerate() {
        if !nodes.iter().any(|(_, d)| !d.is_empty()) {
            continue;
        }
        let first = &nodes[0].1;
        let same = !first.is_empty() && nodes.iter().all(|(_, d)| d == first);
        let safe = same
            && class_to_buckets.get(classes[0].as_str()).into_iter().flatten().all(|&other| {
                let (oc, on) = &buckets[other];
                other == idx
                    || oc.len() < classes.len()
                    || !classes.iter().all(|c| oc.contains(c))
                    || on.iter().all(|(_, nd)| {
                        declarations(first).all(|(p, v)| last_decl(nd, p) == Some(v))
                    })
            });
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
    out.extend(by_node.into_iter().map(|(id, declarations)| SsrStyleOverride {
        selector: format!("[data-nv-id=\"{}\"]", id.raw()),
        declarations,
    }));
    Ok(out)
}

/// Writes `rules` as CSS with every selector prefixed by `scope` (e.g. `html[data-theme-mode="light"]`),
/// merging identical declarations while emitting `[data-nv-id]` fallbacks strictly after class rules.
pub fn write_scoped_overrides(rules: &[SsrStyleOverride], scope: &str, out: &mut String) {
    let mut by_decls: BTreeMap<(bool, &str), Vec<&str>> = BTreeMap::new();
    for rule in rules {
        let is_id = rule.selector.starts_with("[data-nv-id=");
        by_decls.entry((is_id, &rule.declarations)).or_default().push(&rule.selector);
    }
    for ((_, decls), selectors) in by_decls {
        for (i, sel) in selectors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.extend([scope, " ", sel]);
        }
        out.extend(["{", decls, "}"]);
    }
}
