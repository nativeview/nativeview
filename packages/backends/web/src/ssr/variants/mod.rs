//! Appearance variants for static SSR.
//!
//! A static page is rendered once (the *base* appearance), but its first paint must already match
//! the visitor's appearance (light/dark, increased contrast) before the client hydrates. Rendering
//! the same tree again under another appearance and comparing every rule a node resolves to yields
//! override rules. Hydration is unaffected: the overrides only restyle, and tags and node ids stay
//! identical.
//!
//! An override stands in the layer of the rule it changes, under the same conditions and states,
//! and weighs one element more than that rule. So it wins over that rule and over nothing else, and
//! a node under the pointer, with the focus or on a small screen looks as it does after hydration.
//!
//! What a node has in its `style` attribute, such as a placeholder color, is compared as well, and
//! so are the semantic token palettes (`:root` and `[data-nv-theme]` `--nv-*` custom properties).
//! Attributes inside an `svg` are not.

use std::collections::BTreeMap;
use std::rc::Rc;

use nativeview_abi::hash::HashMap;
use nativeview_store::{NodeId, NodeStore};

mod declarations;
mod rule;
#[cfg(test)]
mod tests;

use declarations::Declarations;
use rule::{Rule, RuleShape, rules_of};

use crate::css::CssClassNaming;
use crate::css::tokens::format_token_palette_rules;
use crate::html::push_style_css_escaped;
use crate::stylesheet::{SnapshotMemo, resolve_store_node_style_with_naming};
use crate::table_system::WebTableRegistry;

/// One override rule: what the elements under `selector` take under the variant appearance, in the
/// layer and under the conditions and states of the rule it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsrStyleOverride {
    /// The elements: a content class of the base render (`.n1a2b3c4d`), or `[data-nv-id="N"]` where
    /// nodes with the same class differ in the variant. It is repeated as often as the class in the
    /// changed rule.
    pub selector: String,
    /// The CSS declarations they take.
    pub declarations: String,
    shape: RuleShape,
}

impl SsrStyleOverride {
    fn new(selector: String, shape: &RuleShape, declarations: &str) -> Self {
        Self { selector, declarations: declarations.to_owned(), shape: shape.clone() }
    }

    fn of_class(class: &str, shape: &RuleShape, declarations: &str) -> Self {
        Self::new(format!(".{class}").repeat(shape.weight), shape, declarations)
    }

    fn of_node(id: NodeId, shape: &RuleShape, declarations: &str) -> Self {
        let more = "[data-nv-id]".repeat(shape.weight.saturating_sub(1));
        Self::new(format!("[data-nv-id=\"{}\"]{more}", id.raw()), shape, declarations)
    }

    /// The cascade layer the rule goes into.
    pub fn layer(&self) -> &'static str {
        self.shape.layer_name()
    }

    fn is_of_node(&self) -> bool {
        self.selector.starts_with("[data-nv-id=")
    }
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

/// The rules of a node, shared by every node with the same style.
struct NodeStyle {
    rules: Vec<Rule>,
    /// The node writes its compositor properties into the `style` attribute.
    inline_compositor: bool,
}

/// What a variant changes of a [`NodeStyle`].
struct StyleChanges {
    /// The changes of each rule of the base.
    of_rules: Vec<String>,
    /// Rules the base has no class for.
    added: Vec<(RuleShape, String)>,
}

impl StyleChanges {
    fn between(base: &[Rule], variant: &[Rule]) -> Self {
        let mut out = Self { of_rules: vec![String::new(); base.len()], added: Vec::new() };
        let key = |rule: &Rule| (rule.shape.layer, !rule.shape.is_bare());
        let mut keys: Vec<_> = base.iter().chain(variant).map(key).collect();
        keys.sort_unstable();
        keys.dedup();
        let list = |rules: &[Rule], wanted| {
            let start = rules.partition_point(|rule| key(rule) < wanted);
            start..rules.partition_point(|rule| key(rule) <= wanted)
        };
        for wanted in keys {
            let (range, of_variant) = (list(base, wanted), &variant[list(variant, wanted)]);
            let of_base = &base[range.clone()];
            let (layer, conditional) = wanted;
            if conditional {
                let always = merged(&variant[list(variant, (layer, false))]);
                if let Some(changes) = paired(of_base, of_variant, &always) {
                    out.of_rules.splice(range, changes);
                    continue;
                }
                // No rule of the one has to be a rule of the other: the ones of the base go, and the
                // ones of the variant come after them.
                let last = of_base.iter().map(|rule| rule.shape.weight).max().unwrap_or(1);
                for (rule, change) in of_base.iter().zip(&mut out.of_rules[range]) {
                    *change = Declarations::of(&rule.declarations).taken_back(&always);
                }
                for (rule, weight) in of_variant.iter().zip(last + 1..) {
                    let mut shape = rule.shape.clone();
                    shape.weight = weight;
                    out.added.push((shape, rule.declarations.clone()));
                }
            } else if let Some(changes) = paired(of_base, of_variant, &Declarations::default()) {
                out.of_rules.splice(range, changes);
            } else {
                let changes = merged(of_base).changes_to(&merged(of_variant), &Declarations::default());
                if !changes.is_empty() {
                    out.added.push((RuleShape::bare(layer), changes));
                }
            }
        }
        out
    }
}

/// What rules that always apply come to. All of them weigh the same, so the last one wins.
fn merged(rules: &[Rule]) -> Declarations<'_> {
    let mut out = Declarations::default();
    for rule in rules {
        out.extend(&rule.declarations);
    }
    out
}

/// The changes of every rule of a layer, if each rule of the base is one of the variant and an
/// override of it takes nothing from another rule of the node. `always` are the declarations of the
/// variant that apply in this layer without a condition.
fn paired(base: &[Rule], variant: &[Rule], always: &Declarations<'_>) -> Option<Vec<String>> {
    if base.len() != variant.len() || base.iter().zip(variant).any(|(b, v)| b.shape != v.shape) {
        return None;
    }
    if base.iter().zip(variant).all(|(b, v)| b.declarations == v.declarations) {
        return Some(vec![String::new(); base.len()]);
    }
    let parsed: Vec<_> = base
        .iter()
        .zip(variant)
        .map(|(b, v)| (b.shape.weight, Declarations::of(&b.declarations), Declarations::of(&v.declarations)))
        .collect();
    let changes: Vec<_> = parsed.iter().map(|(_, b, v)| b.changes_to(v, always)).collect();
    for (i, change) in changes.iter().enumerate() {
        let (weight, _, own) = &parsed[i];
        for property in Declarations::of(change).properties() {
            let goes = own.get(property).is_none();
            let taken = parsed.iter().enumerate().any(|(j, (other, b, v))| {
                j != i && (other == weight || goes && other < weight) && (b.touch(property) || v.touch(property))
            });
            if taken {
                return None;
            }
        }
    }
    Some(changes)
}

/// What a node writes into its `style` attribute.
fn inline_style(store: &NodeStore, id: NodeId, systems: &WebTableRegistry, style: &NodeStyle) -> String {
    let mut out = String::new();
    if style.inline_compositor {
        crate::css::write_compositor_css(store, id, &mut out);
    }
    systems.write_inline_css(store, id, systems.active_mask(store, id), &mut out);
    out
}

/// What `variant` changes of the `style` attribute `base`. All of it is `!important`, and for that the
/// first layer is the strongest. So what the attribute no longer hides of `rules`, the ones of the
/// variant, stands in one layer, where each weighs more than the one before.
fn inline_changes(base: &str, variant: &str, rules: &[Rule]) -> Vec<(RuleShape, String)> {
    let (base, variant) = (Declarations::of(base), Declarations::of(variant));
    let mut out = vec![(RuleShape::bare(Some(0)), base.inline_changes_to(&variant))];
    for rule in rules {
        let shown = base.uncovered_by(&variant, &Declarations::of(&rule.declarations));
        if !shown.is_empty() {
            let mut shape = rule.shape.clone();
            (shape.layer, shape.weight) = (Some(0), out.len() + 1);
            out.push((shape, shown));
        }
    }
    out
}

/// Token palette overrides (`:root` / `[data-nv-theme="…"]` `--nv-*` declarations) restyling
/// `base`'s palettes into `variant`'s, per selector.
fn palette_overrides(base: &[(String, String)], variant: &NodeStore, out: &mut Vec<SsrStyleOverride>) {
    let variant = format_token_palette_rules(variant, None);
    let of = |rules: &[(String, String)], selector: &str| {
        rules.iter().find(|(s, _)| s == selector).map_or(String::new(), |(_, d)| d.clone())
    };
    let gone = base.iter().filter(|(s, _)| !variant.iter().any(|(v, _)| v == s));
    for (selector, _) in variant.iter().chain(gone) {
        let (before, after) = (of(base, selector), of(&variant, selector));
        let changes = Declarations::of(&before).changes_to(&Declarations::of(&after), &Declarations::default());
        if !changes.is_empty() {
            out.push(SsrStyleOverride::new(selector.clone(), &RuleShape::bare(None), &changes));
        }
    }
}

struct BaseNode {
    id: NodeId,
    children: usize,
    style: Rc<NodeStyle>,
    inline: String,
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

/// The nodes that have one base style and the same changes.
struct Group<'a> {
    style: &'a NodeStyle,
    /// Compared by address, so it has to live as long as the group.
    _variant: Rc<NodeStyle>,
    changes: StyleChanges,
    nodes: Vec<NodeId>,
}

impl<'a> SsrBaseStyleSnapshot<'a> {
    /// Resolves and caches every node's base rules in DFS traversal order.
    pub fn new(base: &NodeStore, systems: &'a WebTableRegistry, naming: CssClassNaming) -> Self {
        let mut snapshot = Self { systems, naming, nodes: Vec::new(), palettes: format_token_palette_rules(base, None) };
        let mut styles = SnapshotMemo::new();
        let mut stack = vec![NodeId::ROOT];
        while let Some(id) = stack.pop() {
            let children = base.children(id);
            stack.extend_from_slice(children);
            let style = snapshot.style_of(base, id, &mut styles);
            let inline = inline_style(base, id, systems, &style);
            snapshot.nodes.push(BaseNode { id, children: children.len(), style, inline });
        }
        snapshot
    }

    fn style_of(&self, store: &NodeStore, id: NodeId, styles: &mut SnapshotMemo<NodeStyle>) -> Rc<NodeStyle> {
        styles.resolve(store, id, self.systems, || {
            let resolved = resolve_store_node_style_with_naming(store, id, self.systems, true, None, self.naming, |_| true);
            NodeStyle { inline_compositor: !resolved.compositor_in_stylesheet, rules: rules_of(resolved) }
        })
    }

    /// Computes override rules that restyle the base into `variant` using the cached base rules.
    pub fn overrides_for(
        &self,
        variant: &NodeStore,
    ) -> Result<Vec<SsrStyleOverride>, SsrVariantMismatch> {
        let mut styles = SnapshotMemo::new();
        let mut groups: Vec<Group<'_>> = Vec::new();
        let mut group_of: HashMap<(*const NodeStyle, *const NodeStyle), usize> = HashMap::default();
        let mut of_nodes: Vec<(NodeId, SsrStyleOverride)> = Vec::new();
        // Walks `variant` in the order `new` walked the base.
        let mut stack = vec![NodeId::ROOT];
        for BaseNode { id, children, style, inline } in &self.nodes {
            let variant_id = stack.pop().ok_or(SsrVariantMismatch { node: *id })?;
            let variant_children = variant.children(variant_id);
            if variant_children.len() != *children {
                return Err(SsrVariantMismatch { node: *id });
            }
            stack.extend_from_slice(variant_children);
            let variant_style = self.style_of(variant, variant_id, &mut styles);
            let variant_inline = inline_style(variant, variant_id, self.systems, &variant_style);
            if *inline != variant_inline {
                let changes = inline_changes(inline, &variant_inline, &variant_style.rules);
                of_nodes.extend(changes.iter().map(|(shape, css)| (*id, SsrStyleOverride::of_node(*id, shape, css))));
            }
            let group = *group_of.entry((Rc::as_ptr(style), Rc::as_ptr(&variant_style))).or_insert_with(|| {
                let changes = StyleChanges::between(&style.rules, &variant_style.rules);
                groups.push(Group { style, _variant: variant_style, changes, nodes: Vec::new() });
                groups.len() - 1
            });
            groups[group].nodes.push(*id);
        }

        // A class stands for its rule if every node with the class changes it in the same way.
        type Use<'a> = (&'a RuleShape, &'a str, &'a [NodeId]);
        let mut by_class: BTreeMap<&str, Vec<Use<'_>>> = BTreeMap::new();
        for Group { style, changes, nodes, .. } in &groups {
            for (rule, change) in style.rules.iter().zip(&changes.of_rules) {
                by_class.entry(&rule.class).or_default().push((&rule.shape, change, nodes));
            }
            for (shape, declarations) in &changes.added {
                of_nodes.extend(nodes.iter().map(|id| (*id, SsrStyleOverride::of_node(*id, shape, declarations))));
            }
        }
        let mut out = Vec::new();
        for (class, uses) in by_class {
            let (shape, change, _) = uses[0];
            if uses.iter().all(|(_, other, _)| *other == change) {
                if !change.is_empty() {
                    out.push(SsrStyleOverride::of_class(class, shape, change));
                }
                continue;
            }
            for (shape, change, nodes) in uses.into_iter().filter(|(_, change, _)| !change.is_empty()) {
                of_nodes.extend(nodes.iter().map(|id| (*id, SsrStyleOverride::of_node(*id, shape, change))));
            }
        }
        of_nodes.sort_by_key(|(id, _)| id.raw());
        out.extend(of_nodes.into_iter().map(|(_, rule)| rule));
        palette_overrides(&self.palettes, variant, &mut out);
        Ok(out)
    }
}

/// Override rules that restyle `base`'s SSR output into `variant`'s appearance, using
/// [`CssClassNaming::default`].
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

/// Writes `rules` as the text of a `<style>` element that applies while the `<html>` element matches `condition`, e.g.
/// `[data-theme-mode="light"]`, or always if that is empty. Put the result after the stylesheet of
/// the page, which says in what order the layers are, and into an `@media` rule if the variant
/// depends on one.
///
/// Remove it once the client has painted the page: rules for the `style` attribute are `!important`.
pub fn write_scoped_overrides(rules: &[SsrStyleOverride], condition: &str, out: &mut String) {
    let mut css = String::new();
    // Weighs one element whatever the condition is: more than the rule it overrides, and less than
    // the next rule of the node, which names its class once more.
    let root = if condition.is_empty() { "html".to_owned() } else { format!("html:where({condition})") };
    let mut by_rule: BTreeMap<(&RuleShape, bool, &str), Vec<&str>> = BTreeMap::new();
    for rule in rules {
        by_rule
            .entry((&rule.shape, rule.is_of_node(), &rule.declarations))
            .or_default()
            .push(&rule.selector);
    }
    let (mut layer, mut wrapper) = (None, None);
    for ((shape, _, declarations), selectors) in &by_rule {
        if wrapper.is_some() && (layer != Some(shape.layer) || wrapper != shape.wrapper()) {
            css.push_str(wrapper.take().map_or("", |(_, tail)| tail));
        }
        if layer != Some(shape.layer) {
            if layer.is_some() {
                css.push('}');
            }
            css.extend(["@layer ", shape.layer_name(), "{"]);
            layer = Some(shape.layer);
        }
        if wrapper != shape.wrapper() {
            wrapper = shape.wrapper();
            css.push_str(wrapper.map_or("", |(before, _)| before));
        }
        shape.write(&root, selectors, declarations, &mut css);
    }
    css.push_str(wrapper.map_or("", |(_, tail)| tail));
    if layer.is_some() {
        css.push('}');
    }
    push_style_css_escaped(&css, out);
}
