//! Per-node resolved CSS class list and rule payload ([`ResolvedNodeStyle`]) shared between
//! `StyleSheetCache`, SSR, and `WebTableSystem::resolve_style` plugins.

use std::borrow::Cow;

use nativeview_store::{NodeId, NodeStore};

use crate::css::{CssClassNaming, format_plugin_class};
use crate::media_css::{CompiledConditionalRule, ConditionalTier};
use crate::state_css::{CompiledStateRule, group_class_with};
use crate::table_system::WebTableRegistry;

/// Resolved class list + newly generated rules for a single `NodeStore` node. Through
/// [`super::stylesheet::StyleSheetCache::resolve_node`] the rule fields come back empty: the cache
/// moves them in.
#[derive(Debug, Clone, Default)]
pub struct ResolvedNodeStyle {
    /// Space-separated CSS class list attached to the element.
    pub classes: String,
    /// Inline CSS declarations used when the dynamic rule cache hits `MAX_DYNAMIC_RULES`.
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
    /// Compiled `@media` and `@container` conditional rules attached to this node.
    pub media_rules: Vec<CompiledConditionalRule>,
    /// Compiled interactive pseudo-state rules (`:hover`, `:focus`, etc.) attached to this node.
    pub state_rules: Vec<CompiledStateRule>,
    /// Top-level CSS at-rules (`(dedup_key, full_rule_css)` such as `@keyframes` / `@property`).
    pub keyframes_rules: Vec<(Cow<'static, str>, Cow<'static, str>)>,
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

    /// Appends HTML class tokens for an existing stylesheet. These tokens are attribute data
    /// only, so they never contribute selectors, declarations or entries in the rule cache.
    /// Keep the first occurrence of each token and leave engine markers and generated names
    /// to the renderer. NUL cannot round-trip through the HTML parser.
    pub fn push_classes(&mut self, classes: &str) {
        for token in classes.split_ascii_whitespace() {
            if token.contains('\0')
                || token == "nv"
                || token.starts_with("nv-")
                || token == group_class_with(CssClassNaming::Compact)
                || CssClassNaming::infer_from_class(token).is_some()
                || self.classes.split(' ').any(|existing| existing == token)
            {
                continue;
            }
            self.push_class(token);
        }
    }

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
        self.push_class(&class);
        let wrapped = format!("@supports {condition}{{.{class}.{class}{{{decls}}}}}");
        self.class_rules.push((class, wrapped));
    }

    /// Applies `class` and registers `@starting-style{.<class>.<class>{<decls>}}` inside
    /// `@layer nv-s`: the declarations are the element's style before its first rendered frame,
    /// so the node's CSS `transition` animates from them on mount. The doubled class outranks the
    /// node's same-layer authored rules regardless of rule order.
    pub fn push_starting_style_class_rule(&mut self, class: String, decls: String) {
        self.push_class(&class);
        let wrapped = format!("@starting-style{{.{class}.{class}{{{decls}}}}}");
        self.class_rules.push((class, wrapped));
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
        if !self.classes.is_empty() { self.classes.push(' '); }
        self.classes.push_str(class);
    }

    fn remove_class(&mut self, class: &str) {
        let kept: Vec<&str> = self.classes.split(' ').filter(|c| *c != class).collect();
        self.classes = kept.join(" ");
    }

    /// Resolve plugin styles for both the stylesheet renderer and inline-only SSR fragments.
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
        let since = (
            self.base_class_rules.len(),
            self.class_rules.len(),
            self.media_rules.len(),
            self.keyframes_rules.len(),
        );
        systems.for_each_in_mask(mask, |sys| sys.resolve_style(store, id, id_scope, self));
        self.enforce_rule_budget(since, allow_new, has_rule);
    }

    /// Once the dynamic rule budget is exhausted, drops plugin rules pushed since the
    /// `(base_class_rules, class_rules, media_rules, keyframes_rules)` lengths `since`.
    fn enforce_rule_budget(
        &mut self,
        since: (usize, usize, usize, usize),
        allow_new: bool,
        has_rule: &impl Fn(&str) -> bool,
    ) {
        if allow_new { return; }
        let rejected: Vec<String> = self.base_class_rules[since.0..]
            .iter().filter(|(cls, _)| !has_rule(cls)).map(|(cls, _)| cls.as_ref().to_owned())
            .chain(self.class_rules[since.1..].iter().filter(|(cls, _)| !has_rule(cls)).map(|(cls, _)| cls.clone()))
            .chain(self.media_rules[since.2..].iter().map(|m| m.class_name.clone()))
            .collect();
        for cls in &rejected { self.remove_class(cls); }
        self.base_class_rules.retain(|(cls, _)| !rejected.iter().any(|r| r == cls.as_ref()));
        self.class_rules.retain(|(cls, _)| !rejected.contains(cls));
        self.media_rules.truncate(since.2);
        let kept_kf = since.3;
        let mut idx = 0usize;
        self.keyframes_rules.retain(|(name, _)| { let i = idx; idx += 1; i < kept_kf || has_rule(name) });
    }
}
