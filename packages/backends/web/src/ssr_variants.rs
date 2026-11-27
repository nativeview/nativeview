//! Appearance variants for static SSR.
//!
//! A static page is rendered once (the *base* appearance), but its first paint must already match
//! the visitor's appearance (light/dark, increased contrast) before the client hydrates. Rendering
//! the same tree again under another appearance and diffing each node's resolved structural
//! declarations yields override rules that hosts emit unlayered (so they beat the base
//! `@layer nve-s` rules) inside the matching `@media` condition. Hydration is unaffected: the
//! overrides only restyle, and tags and node ids stay identical.
//!
//! Scope: only each node's *structural* rule (its resolved base declarations) is diffed. Hover /
//! focus state rules and responsive `@media` patches keep their base colors until hydration;
//! [`check_overrides_round_trip`] proves base + overrides == variant for every node.

use std::collections::BTreeMap;

use nve_store::{NodeId, NodeStore};

use crate::stylesheet::resolve_store_node_style;

/// One override rule: a selector matching SSR-rendered nodes (`.n1a2b3c4d` content class, or
/// `[data-nve-id="N"]` when nodes sharing a base class diverge) and the declarations they take
/// under the variant appearance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrStyleOverride {
    pub selector: String,
    pub declarations: String,
}

/// The variant tree is not the base tree (different children at `node`), so node-keyed overrides
/// would restyle the wrong elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SsrVariantMismatch {
    pub node: NodeId,
}

impl std::fmt::Display for SsrVariantMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SSR appearance variant diverges structurally at node {}", self.node.raw())
    }
}

impl std::error::Error for SsrVariantMismatch {}

fn declarations(decls: &str) -> impl Iterator<Item = (&str, &str)> {
    decls.split(';').filter_map(|d| d.split_once(':')).map(|(p, v)| (p.trim(), v))
}

/// Only what the variant changes: its properties whose value differs from `base` (the base class
/// keeps applying the rest), plus `prop:unset` for every property only `base` declares.
fn override_declarations(base: &str, variant: &str) -> String {
    let mut out = String::new();
    for (prop, value) in declarations(variant) {
        if !declarations(base).any(|(p, v)| p == prop && v == value) {
            out.push_str(prop);
            out.push(':');
            out.push_str(value);
            out.push(';');
        }
    }
    for (prop, _) in declarations(base) {
        if !declarations(variant).any(|(p, _)| p == prop) {
            out.push_str(prop);
            out.push_str(":unset;");
        }
    }
    out
}

fn structural_rule(store: &NodeStore, id: NodeId) -> (Option<String>, String) {
    resolve_store_node_style(store, id, true, |_| true)
        .structural_rule
        .map_or((None, String::new()), |(cls, decls)| (Some(cls), decls))
}

/// Override rules that restyle `base`'s SSR output into `variant`'s appearance. Both stores must
/// hold the same tree (same node ids and children); only declarations may differ.
pub fn ssr_style_overrides(base: &NodeStore, variant: &NodeStore) -> Result<Vec<SsrStyleOverride>, SsrVariantMismatch> {
    // Per base class: every node's (id, variant declarations, changed?).
    let mut by_class: BTreeMap<String, Vec<(NodeId, String, bool)>> = BTreeMap::new();
    let mut by_node: Vec<(NodeId, String)> = Vec::new();
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        if !variant.is_live(id) || base.children(id) != variant.children(id) {
            return Err(SsrVariantMismatch { node: id });
        }
        stack.extend_from_slice(base.children(id));
        let (class, base_decls) = structural_rule(base, id);
        let (_, variant_decls) = structural_rule(variant, id);
        let changed = base_decls != variant_decls;
        let variant_decls = override_declarations(&base_decls, &variant_decls);
        match class {
            Some(cls) => by_class.entry(cls).or_default().push((id, variant_decls, changed)),
            None if changed => by_node.push((id, variant_decls)),
            None => {}
        }
    }

    let mut out = Vec::new();
    for (class, nodes) in by_class {
        if !nodes.iter().any(|(_, _, changed)| *changed) {
            continue;
        }
        let first = &nodes[0].1;
        if nodes.iter().all(|(_, decls, _)| decls == first) {
            out.push(SsrStyleOverride { selector: format!(".{class}"), declarations: first.clone() });
        } else {
            by_node.extend(nodes.into_iter().filter(|(_, _, changed)| *changed).map(|(id, decls, _)| (id, decls)));
        }
    }
    by_node.sort_by_key(|(id, _)| id.raw());
    out.extend(by_node.into_iter().map(|(id, declarations)| SsrStyleOverride {
        selector: format!("[data-nve-id=\"{}\"]", id.raw()),
        declarations,
    }));
    Ok(out)
}

/// Replays `rules` on `base` the way the cascade applies them (a node matches at most one rule:
/// its content class's, or its own `[data-nve-id]` one; `unset` removes a property) and checks
/// every node then declares exactly what it declares in `variant`. `Err` names the first node
/// that differs or matches more than one rule.
pub fn check_overrides_round_trip(base: &NodeStore, variant: &NodeStore, rules: &[SsrStyleOverride]) -> Result<(), String> {
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        stack.extend_from_slice(base.children(id));
        let (class, base_decls) = structural_rule(base, id);
        let (_, variant_decls) = structural_rule(variant, id);
        let node_sel = format!("[data-nve-id=\"{}\"]", id.raw());
        let class_sel = class.map(|c| format!(".{c}"));
        let matching: Vec<&SsrStyleOverride> =
            rules.iter().filter(|r| r.selector == node_sel || Some(&r.selector) == class_sel.as_ref()).collect();
        if matching.len() > 1 {
            return Err(format!("node {} matches {} override rules", id.raw(), matching.len()));
        }
        let mut props: BTreeMap<&str, &str> = declarations(&base_decls).collect();
        for (prop, value) in matching.iter().flat_map(|r| declarations(&r.declarations)) {
            if value == "unset" {
                props.remove(prop);
            } else {
                props.insert(prop, value);
            }
        }
        let want: BTreeMap<&str, &str> = declarations(&variant_decls).collect();
        if props != want {
            return Err(format!("node {}: base + overrides {props:?} != variant {want:?}", id.raw()));
        }
    }
    Ok(())
}

/// Writes `rules` as CSS with every selector prefixed by `scope` (e.g. `html[data-nve-appearance="light"]`),
/// merging rules with identical declarations into one selector list.
pub fn write_scoped_overrides(rules: &[SsrStyleOverride], scope: &str, out: &mut String) {
    let mut by_decls: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for rule in rules {
        by_decls.entry(&rule.declarations).or_default().push(&rule.selector);
    }
    for (decls, selectors) in by_decls {
        for (i, sel) in selectors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(scope);
            out.push(' ');
            out.push_str(sel);
        }
        out.push('{');
        out.push_str(decls);
        out.push('}');
    }
}
