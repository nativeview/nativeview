//! Per-node resolved CSS class list and rule payload ([`ResolvedNodeStyle`]) shared between
//! `StyleSheetCache`, SSR, and `WebTableSystem::resolve_style` plugins.

use std::borrow::Cow;

use nativeview_store::{NodeId, NodeStore};

use crate::css::{CssClassNaming, format_plugin_class};
use crate::media_css::{CompiledConditionalRule, ConditionalTier};
use crate::state_css::CompiledStyleRule;
use crate::table_system::WebTableRegistry;

/// Byte spans of the box geometry (sizes, insets) in the declarations
/// [`super::write_store_node_css_scoped_opts`] wrote.
#[derive(Default)]
pub(crate) struct GeometrySpans {
    pub(crate) size: core::ops::Range<usize>,
    pub(crate) inset: core::ops::Range<usize>,
}

/// Resolved class list + newly generated rules for a single `NodeStore` node. Through
/// [`super::stylesheet::StyleSheetCache::resolve_node`] the sheet consumes these rules and returns
/// the shared [`super::stylesheet::AppliedStyle`].
#[derive(Debug, Clone, Default)]
pub struct ResolvedNodeStyle {
    /// Space-separated CSS class list attached to the element.
    pub classes: String,
    /// Structural CSS declarations that go inline: a positioned box's own geometry in the live
    /// document, or everything once the rule cache hits `MAX_DYNAMIC_RULES`.
    pub inline_fallback: String,
    /// Optional `(class_name, decls)` structural base rule for this node.
    pub structural_rule: Option<(String, String)>,
    /// Optional `(class_name, cursor_keyword)` base cursor rule.
    pub cursor_rule: Option<(&'static str, &'static str)>,
    /// Plugin base-layer rules (`class`, `decls`) emitted into `@layer nv-base` (always overridden
    /// by `@layer nv-s`). Uses `Cow<'static, str>` so static resets allocate zero bytes per node.
    pub base_class_rules: Vec<(Cow<'static, str>, Cow<'static, str>)>,
    /// Plugin class rules (`class`, `decls`) contributed via `WebTableSystem::resolve_style`.
    pub class_rules: Vec<(String, String)>,
    /// Compiled `@media` and `@container` conditional rules (from `show_on` and plugins).
    pub media_rules: Vec<CompiledConditionalRule>,
    /// Compiled unified `StyleRules` targeting exact Option-5 `@layer` ranks (`0..40`).
    pub style_rules: Vec<CompiledStyleRule>,
    /// Top-level CSS at-rules (`(dedup_key, full_rule_css)` such as `@keyframes` / `@property`).
    pub keyframes_rules: Vec<(Cow<'static, str>, Cow<'static, str>)>,
    /// `true` when base compositor properties (`opacity`, `z-index`, `isolation`, `transform`,
    /// `transform-origin`) were emitted into the structural rule (or `inline_fallback`) so
    /// callers must not emit them again inline via `write_compositor_css`.
    pub compositor_in_stylesheet: bool,
    naming: CssClassNaming,
}

impl ResolvedNodeStyle {
    #[inline]
    pub(crate) fn with_naming(naming: CssClassNaming) -> Self {
        Self { naming, ..Self::default() }
    }

    /// Active [`CssClassNaming`] mode for this style resolution pass.
    #[inline]
    pub fn class_naming(&self) -> CssClassNaming { self.naming }

    /// Registers deduplicated top-level CSS (e.g. `@property`, `@keyframes`, or a block of several
    /// unlayered rules), inserted once per document under `key`.
    pub fn push_at_rule(
        &mut self,
        key: impl Into<Cow<'static, str>>,
        css: impl Into<Cow<'static, str>>,
    ) {
        self.keyframes_rules.push((key.into(), css.into()));
    }

    /// Registers a content-addressed `@keyframes <name>{<body>}` rule emitted by a plugin.
    pub fn push_keyframes(&mut self, name: String, body: String) {
        let css = format!("@keyframes {name}{{{body}}}");
        self.keyframes_rules.push((Cow::Owned(name), Cow::Owned(css)));
    }

    /// Applies `class` gated by `@supports <condition>{.<class>.<class>{<decls>}}` inside
    /// `@layer nv-s`. The doubled class outranks the node's same-layer structural rules regardless
    /// of rule order, while higher layers (`nv-m`, `nv-cq`, state layers) still override it.
    pub fn push_supports_class_rule(&mut self, class: String, condition: &str, decls: String) {
        self.push_at_rule_class_rule(class, &format!("@supports {condition}"), decls);
    }

    /// Applies `class` and registers `<at_rule>{.<class>.<class>{<decls>}}` inside `@layer nv-s`.
    /// The doubled class outranks what the node has of its own there, regardless of rule order.
    /// Higher layers and animations still override it.
    pub fn push_at_rule_class_rule(&mut self, class: String, at_rule: &str, decls: String) {
        self.push_class(&class);
        let wrapped = format!("{at_rule}{{.{class}.{class}{{{decls}}}}}");
        self.class_rules.push((class, wrapped));
    }

    /// Applies `class` and registers `@starting-style{.<class>.<class>{<decls>}}` inside
    /// `@layer nv-s`: the declarations are the element's style before its first rendered frame,
    /// so the node's CSS `transition` animates from them on mount. The doubled class outranks the
    /// node's same-layer authored rules regardless of rule order.
    pub fn push_starting_style_class_rule(&mut self, class: String, decls: String) {
        self.push_at_rule_class_rule(class, "@starting-style", decls);
    }

    /// Applies a base-layer class (`@layer nv-base`), always overridden by `@layer nv-s`.
    pub fn push_base_class_rule(
        &mut self,
        class: impl Into<Cow<'static, str>>,
        decls: impl Into<Cow<'static, str>>,
    ) {
        let class = class.into();
        self.push_class(&class);
        self.base_class_rules.push((class, decls.into()));
    }

    /// Formats a plugin content-addressed base-layer class under [`Self::class_naming`] and applies
    /// it.
    pub fn push_hashed_base_class_rule(&mut self, readable_prefix: &str, decls: String) {
        let class = format_plugin_class(self.naming, readable_prefix, &[decls.as_bytes()]);
        self.push_base_class_rule(class, decls);
    }

    /// Applies the content-addressed class `class` (rule body `decls`) to this node.
    pub fn push_class_rule(&mut self, class: String, decls: String) {
        self.push_class(&class);
        self.class_rules.push((class, decls));
    }

    /// Formats a plugin content-addressed class under [`Self::class_naming`] and applies it.
    pub fn push_hashed_class_rule(&mut self, readable_prefix: &str, decls: String) {
        let class = format_plugin_class(self.naming, readable_prefix, &[decls.as_bytes()]);
        self.push_class_rule(class, decls);
    }

    /// Applies the `@media`-gated rule `rule` to this node.
    pub fn push_media_rule(&mut self, rule: CompiledConditionalRule) {
        self.push_class(&rule.class_name);
        self.media_rules.push(rule);
    }

    /// Formats a conditional rule under [`Self::class_naming`] and applies it.
    pub fn push_hashed_media_rule(&mut self, tier: ConditionalTier, condition: String, decls: String) {
        self.push_media_rule(CompiledConditionalRule::new_with(self.naming, tier, condition, decls));
    }

    fn push_class(&mut self, class: &str) {
        super::class_tokens::append(&mut self.classes, class);
    }

    /// Moves the box geometry of the structural rule inline and renames the class after what is
    /// left, so nodes that differ only in place and size share one rule. A rule `keep` accepts
    /// stays whole.
    pub(crate) fn move_geometry_inline(
        &mut self,
        spans: &GeometrySpans,
        keep: impl Fn(&str) -> bool,
    ) {
        let (size, inset) = (spans.size.clone(), spans.inset.clone());
        if size.is_empty() && inset.is_empty() {
            return;
        }
        let Some((cls, mut decls)) = self.structural_rule.take_if(|(cls, _)| !keep(cls)) else {
            return;
        };
        let mut geometry = String::with_capacity(size.len() + inset.len());
        geometry.push_str(&decls[size.clone()]);
        geometry.push_str(&decls[inset.clone()]);
        // Insets are written after sizes.
        decls.replace_range(inset, "");
        decls.replace_range(size, "");
        // `resolve` appended ` <cls>` once.
        let token = self.classes.rfind(cls.as_str()).expect("the structural class is applied");
        if decls.is_empty() {
            self.classes.replace_range(token - 1..token + cls.len(), "");
        } else {
            let shared = super::format_content_class_with(self.naming, "n", "_n", &[decls.as_bytes()]);
            self.classes.replace_range(token..token + cls.len(), &shared);
            self.structural_rule = Some((shared, decls));
        }
        self.inline_fallback.insert_str(0, &geometry);
    }

    /// Moves the whole structural rule inline when the sheet neither has it nor takes new ones.
    pub(crate) fn inline_unknown_structural_rule(&mut self, has_rule: impl Fn(&str) -> bool) {
        let Some((cls, decls)) = self.structural_rule.take_if(|(cls, _)| !has_rule(cls)) else {
            return;
        };
        let token = self.classes.rfind(cls.as_str()).expect("the structural class is applied");
        self.classes.replace_range(token - 1..token + cls.len(), "");
        self.inline_fallback.insert_str(0, &decls);
    }

    /// Resolve stylesheet providers before merging any attribute-only tokens.
    pub(crate) fn resolve_plugins(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        id_scope: Option<&str>,
        systems: &WebTableRegistry,
        active: u128,
        (allow_new, has_rule): (bool, &impl Fn(&str) -> bool),
    ) {
        let mask = active & systems.style_providers_mask();
        if mask == 0 { return; }
        let prefix = self.classes.len();
        let base = self.base_class_rules.len();
        let rules = self.class_rules.len();
        let media = self.media_rules.len();
        let keyframes = self.keyframes_rules.len();
        systems.for_each_in_mask(mask, |sys| sys.resolve_style(store, id, id_scope, self));
        if allow_new { return; }

        // Only plugin contributions are subject to this budget. Rebuild their suffix
        // from admitted rules, never remove by name from the renderer's prefix.
        self.classes.truncate(prefix);
        let mut keep_class = |class: &str| {
            if !has_rule(class) { return false; }
            super::class_tokens::append(&mut self.classes, class);
            true
        };
        retain_from(&mut self.base_class_rules, base, |(class, _)| keep_class(class));
        retain_from(&mut self.class_rules, rules, |(class, _)| keep_class(class));
        self.media_rules.truncate(media);
        retain_from(&mut self.keyframes_rules, keyframes, |(key, _)| has_rule(key));
    }
}

/// Filter just the entries added by plugins, preserving earlier renderer-owned rules.
fn retain_from<T>(entries: &mut Vec<T>, start: usize, mut keep: impl FnMut(&T) -> bool) {
    let mut index = 0;
    entries.retain(|entry| {
        index += 1;
        index <= start || keep(entry)
    });
}
