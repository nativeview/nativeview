//! Content-addressed deduplicated structural, `@media`, `:hover`/`:active`/`:focus`/`:disabled`,
//! cursor, and plugin-contributed (`WebTableSystem::resolve_style`) stylesheet cache directly over
//! `NodeStore` word tables.

use std::rc::Rc;

use nativeview_abi::hash::HashSet;
use nativeview_tables::tables::{
    Interaction, Responsive, ResponsiveRules, ResponsiveRulesView, Scroll, ScrollAxes, StateRules,
};
use nativeview_store::{NodeId, NodeStore};

use crate::css::{
    format_content_class_with, format_plugin_class, write_store_node_css_scoped, CssClassNaming,
};
use crate::media_css::{
    compile_node_container_rules_view_with, compile_node_media_rules_view_with,
    CompiledConditionalRule, ConditionalTier, ConditionalTierCss,
};
use nativeview_tables::container::ContainerRules;
use nativeview_tables::media::container_display_allowed;
use crate::state_css::{
    compile_node_state_rules_view_with, format_cursor_rule_with, CompiledStateRule,
};
use crate::table_system::WebTableRegistry;

/// Maximum number of deduplicated dynamic CSS rules emitted before falling back to inline styles.
pub const MAX_DYNAMIC_RULES: usize = 8192;
/// Number of ordered interactive cascade tiers (`Hover < Focus < FocusVisible < Active < Disabled`).
pub const STATE_TIER_COUNT: usize = 5;
/// Batch threshold before rewriting a fallback `<style>` element wholesale on `wasm32`.
pub const INCREMENTAL_RULE_BATCH_THRESHOLD: usize = 32;

/// Registration position in a [`StyleSheetCache`] ([`StyleSheetCache::watermark`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CssWatermark {
    base: usize,
    structural: usize,
    media: usize,
    state: [usize; STATE_TIER_COUNT],
}

/// Resolved class list + newly generated rules for a single `NodeStore` node. Through
/// [`StyleSheetCache::resolve_node`] the rule fields come back empty: the cache moves them in.
#[derive(Debug, Clone, Default)]
pub struct ResolvedNodeStyle {
    /// Space-separated CSS class list attached to the element.
    pub classes: String,
    /// Inline CSS declarations used when the dynamic rule cache hits [`MAX_DYNAMIC_RULES`].
    pub inline_fallback: String,
    /// Optional `(class_name, decls)` structural base rule for this node.
    pub structural_rule: Option<(String, String)>,
    /// Optional `(class_name, cursor_keyword)` base cursor rule.
    pub cursor_rule: Option<(&'static str, &'static str)>,
    /// Plugin base-layer rules (`class`, `decls`) emitted into `@layer nv-base` (always overridden by `@layer nv-s`).
    pub base_class_rules: Vec<(String, String)>,
    /// Plugin class rules (`class`, `decls`) contributed via `WebTableSystem::resolve_style`.
    pub class_rules: Vec<(String, String)>,
    /// Compiled `@media` and `@container` conditional rules attached to this node.
    pub media_rules: Vec<CompiledConditionalRule>,
    /// Compiled interactive pseudo-state rules (`:hover`, `:focus`, etc.) attached to this node.
    pub state_rules: Vec<CompiledStateRule>,
    naming: CssClassNaming,
}

impl ResolvedNodeStyle {
    /// Active [`CssClassNaming`] mode for this style resolution pass.
    #[inline]
    pub fn class_naming(&self) -> CssClassNaming {
        self.naming
    }

    /// Applies a base-layer class (`@layer nv-base`), always overridden by `@layer nv-s`.
    pub fn push_base_class_rule(&mut self, class: String, decls: String) { self.push_class(&class); self.base_class_rules.push((class, decls)); }
    /// Formats a plugin content-addressed base-layer class under [`Self::class_naming`] and applies it.
    pub fn push_hashed_base_class_rule(&mut self, readable_prefix: &str, decls: String) { let c = format_plugin_class(self.naming, readable_prefix, &[decls.as_bytes()]); self.push_base_class_rule(c, decls); }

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
    pub fn push_hashed_media_rule(
        &mut self,
        tier: ConditionalTier,
        condition: String,
        decls: String,
    ) {
        self.push_media_rule(CompiledConditionalRule::new_with(
            self.naming,
            tier,
            condition,
            decls,
        ));
    }

    fn push_class(&mut self, class: &str) {
        if !self.classes.is_empty() {
            self.classes.push(' ');
        }
        self.classes.push_str(class);
    }

    fn remove_class(&mut self, class: &str) {
        let kept: Vec<&str> = self.classes.split(' ').filter(|c| *c != class).collect();
        self.classes = kept.join(" ");
    }

    /// Once the dynamic rule budget is exhausted, drops plugin rules pushed since the
    /// `(class_rules, media_rules)` lengths `since`: class rules not already in the sheet and all
    /// new `@media` rules.
    fn enforce_rule_budget(
        &mut self,
        since: (usize, usize, usize),
        allow_new: bool,
        has_rule: &impl Fn(&str) -> bool,
    ) {
        if allow_new {
            return;
        }
        let rejected: Vec<String> = self.base_class_rules[since.0..]
            .iter()
            .chain(&self.class_rules[since.1..])
            .filter(|(cls, _)| !has_rule(cls))
            .map(|(cls, _)| cls.clone())
            .chain(self.media_rules[since.2..].iter().map(|m| m.class_name.clone()))
            .collect();
        for cls in &rejected {
            self.remove_class(cls);
        }
        self.base_class_rules.retain(|(cls, _)| !rejected.contains(cls));
        self.class_rules.retain(|(cls, _)| !rejected.contains(cls));
        self.media_rules.truncate(since.2);
    }
}

/// Content-addressed CSS stylesheet cache shared between SSR and live `wasm32` DOM.
#[derive(Default)]
pub struct StyleSheetCache {
    /// Optional per-surface ID/anchor scope (`data-nv-scope` on non-root island mounts).
    pub(crate) id_scope: Option<String>,
    pub(crate) class_naming: CssClassNaming,
    pub(crate) naming_explicit: bool,
    /// Base-layer `(class, decls)` rules emitted into `@layer nv-base` before `@layer nv-s`.
    pub(crate) base: Vec<(Rc<str>, String)>,
    /// Structural `(class, decls)` rules with non-empty decls in registration order, so
    /// [`Self::serialize_css_since`] can emit only rules added after a [`CssWatermark`].
    pub(crate) structural: Vec<(Rc<str>, String)>,
    /// Every known structural class (registered, empty-decl, or seeded from SSR hashes); shares
    /// each class allocation with [`Self::structural`].
    pub(crate) structural_known: HashSet<Rc<str>>,
    pub(crate) media: Vec<CompiledConditionalRule>,
    pub(crate) media_seen: HashSet<String>,
    pub(crate) state: [Vec<CompiledStateRule>; STATE_TIER_COUNT],
    pub(crate) state_seen: HashSet<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_structural: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_media: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_state: [Vec<String>; STATE_TIER_COUNT],
}

impl StyleSheetCache {
    /// Creates an empty [`StyleSheetCache`] with default class naming.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the surface's optional CSS anchor-name scope (`None` for the root page surface).
    pub fn set_id_scope(&mut self, scope: Option<String>) {
        self.id_scope = scope.filter(|s| !s.trim().is_empty());
    }

    /// Configures the generated CSS class naming style (`Readable` vs `Compact`).
    pub fn with_class_naming(mut self, naming: CssClassNaming) -> Self {
        self.set_class_naming(naming);
        self
    }

    /// Overrides the generated CSS class naming style (`Readable` vs `Compact`).
    pub fn set_class_naming(&mut self, naming: CssClassNaming) {
        self.class_naming = naming;
        self.naming_explicit = true;
    }

    /// Returns the active generated CSS class naming style.
    #[inline]
    pub fn class_naming(&self) -> CssClassNaming {
        self.class_naming
    }

    /// Clears all cached structural, media/container, and state rules.
    pub fn clear(&mut self) {
        self.base.clear();
        self.structural.clear();
        self.structural_known.clear();
        self.media.clear();
        self.media_seen.clear();
        for tier in &mut self.state {
            tier.clear();
        }
        self.state_seen.clear();
        #[cfg(target_arch = "wasm32")]
        {
            self.pending_structural.clear();
            self.pending_media.clear();
            self.pending_state = Default::default();
        }
    }

    /// Returns the total number of distinct CSS rules currently cached.
    pub fn rule_count(&self) -> usize {
        self.structural_known.len()
            + self.media.len()
            + self.state.iter().map(Vec::len).sum::<usize>()
    }

    /// Pre-seeds known SSR class hashes so live hydration never re-inserts rules already in
    /// `<style data-nv-ssr>`. When [`Self::set_class_naming`] has not been called and no live
    /// rules have been emitted yet, infers `Readable` vs `Compact` from the seeded SSR tokens so
    /// mixed debug/release SSR + WASM builds stay in lockstep.
    pub fn seed_ssr_hashes<'a>(&mut self, hashes: impl IntoIterator<Item = &'a str>) {
        let can_infer = !self.naming_explicit
            && self.base.is_empty()
            && self.structural.is_empty()
            && self.media.is_empty()
            && self.state.iter().all(Vec::is_empty);
        let (mut saw_compact, mut saw_readable) = (false, false);
        for h in hashes {
            let trimmed = h.trim();
            if !trimmed.is_empty() {
                if can_infer {
                    match CssClassNaming::infer_from_class(trimmed) {
                        Some(CssClassNaming::Compact) => saw_compact = true,
                        Some(CssClassNaming::Readable) => saw_readable = true,
                        None => {}
                    }
                }
                if !self.structural_known.contains(trimmed) {
                    self.structural_known.insert(Rc::from(trimmed));
                }
                self.media_seen.insert(trimmed.to_owned());
                self.state_seen.insert(trimmed.to_owned());
            }
        }
        if can_infer {
            if saw_compact {
                self.class_naming = CssClassNaming::Compact;
            } else if saw_readable {
                self.class_naming = CssClassNaming::Readable;
            }
        }
    }

    /// `true` when the structural class is registered or seeded.
    #[inline]
    pub fn knows_structural(&self, cls: &str) -> bool {
        self.structural_known.contains(cls)
    }

    /// Resolves classes for `id` in `store` (core tables + `systems` plugins), moving any unseen
    /// rules into the cache.
    #[inline]
    pub fn resolve_node(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &WebTableRegistry,
    ) -> ResolvedNodeStyle {
        let active = systems.active_mask(store, id);
        self.resolve_node_with_active(store, id, systems, active)
    }

    /// Same as [`Self::resolve_node`], reusing a precomputed `active = systems.active_mask(store, id)`.
    pub fn resolve_node_with_active(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &WebTableRegistry,
        active: u128,
    ) -> ResolvedNodeStyle {
        let allow_new = self.rule_count() < MAX_DYNAMIC_RULES;
        let id_scope = self.id_scope.as_deref();
        let naming = self.class_naming;
        let mut resolved = resolve_store_node_style_scoped_with_active(
            store,
            id,
            systems,
            active,
            allow_new,
            id_scope,
            naming,
            |cls| self.knows_structural(cls),
        );
        if let Some((cls, decls)) = resolved.structural_rule.take() { self.register_layered(false, &cls, decls); }
        // Cursor classes are a tiny closed set: known hits must not allocate the declarations.
        if let Some((cls, decls)) = resolved.cursor_rule.take() && !self.knows_structural(cls) { self.register_layered(false, cls, decls.to_owned()); }
        for (cls, decls) in std::mem::take(&mut resolved.base_class_rules) { self.register_layered(true, &cls, decls); }
        for (cls, decls) in std::mem::take(&mut resolved.class_rules) { self.register_layered(false, &cls, decls); }
        for mr in std::mem::take(&mut resolved.media_rules) {
            if self.media_seen.insert(mr.class_name.clone()) {
                #[cfg(target_arch = "wasm32")]
                self.pending_media
                    .push(format!("@layer {}{{{}}}", mr.tier.layer(), mr.to_css_rule()));
                self.media.push(mr);
            }
        }
        for sr in std::mem::take(&mut resolved.state_rules) {
            if self.state_seen.insert(sr.class_name.clone()) {
                let tier = sr.state.cascade_tier().unwrap_or(0).min(STATE_TIER_COUNT - 1);
                #[cfg(target_arch = "wasm32")]
                self.pending_state[tier].push(format!("@layer nv-st{tier}{{{}}}", sr.to_css_rule()));
                self.state[tier].push(sr);
            }
        }
        resolved
    }

    fn register_layered(&mut self, is_base: bool, cls: &str, decls: String) {
        if self.structural_known.contains(cls) { return; }
        let cls: Rc<str> = Rc::from(cls);
        self.structural_known.insert(Rc::clone(&cls));
        if decls.is_empty() { return; }
        #[cfg(target_arch = "wasm32")]
        self.pending_structural.push(format!("@layer {}{{.{cls}{{{decls}}}}}", if is_base { "nv-base" } else { "nv-s" }));
        if is_base { &mut self.base } else { &mut self.structural }.push((cls, decls));
    }

    /// Position after every rule registered so far (see [`Self::serialize_css_since`]).
    pub fn watermark(&self) -> CssWatermark {
        CssWatermark {
            base: self.base.len(),
            structural: self.structural.len(),
            media: self.media.len(),
            state: core::array::from_fn(|t| self.state[t].len()),
        }
    }

    /// Serializes all accumulated rules (structural, then `@media`, then ordered state tiers)
    /// into CSS Cascade Layers so SSR `<style data-nv-ssr>` and live `adoptedStyleSheets`
    /// maintain identical tier ordering (`nv-base < nv-s < nv-m < nv-cq < nv-st0..4`).
    pub fn serialize_css(&self) -> (String, Vec<String>) {
        self.serialize_css_since(CssWatermark::default())
    }

    /// [`Self::serialize_css`] restricted to rules registered after `mark`: O(new rules),
    /// independent of how many rules were registered or seeded before it.
    pub fn serialize_css_since(&self, mark: CssWatermark) -> (String, Vec<String>) {
        use core::fmt::Write as _;
        let mut css = String::new();
        let mut hashes = Vec::new();
        for (layer, rules) in [("nv-base", self.base.get(mark.base..).unwrap_or_default()), ("nv-s", self.structural.get(mark.structural..).unwrap_or_default())] {
            if rules.is_empty() { continue; }
            let _ = write!(css, "@layer {layer}{{");
            for (cls, decls) in rules { let _ = write!(css, ".{cls}{{{decls}}}"); hashes.push(String::from(&**cls)); }
            css.push('}');
        }
        let conditional = self.media.get(mark.media..).unwrap_or_default();
        for tier in [ConditionalTier::Media, ConditionalTier::Container] {
            let mut rules = conditional.iter().filter(|r| r.tier == tier).peekable();
            if rules.peek().is_none() {
                continue;
            }
            let _ = write!(css, "@layer {}{{", tier.layer());
            for mr in rules {
                mr.write_css_rule_into(&mut css);
                hashes.push(mr.class_name.clone());
            }
            css.push('}');
        }
        for (tier_idx, tier) in self.state.iter().enumerate() {
            let tier = tier.get(mark.state[tier_idx]..).unwrap_or_default();
            if tier.is_empty() {
                continue;
            }
            let _ = write!(css, "@layer nv-st{tier_idx}{{");
            for sr in tier {
                sr.write_css_rule_into(&mut css);
                hashes.push(sr.class_name.clone());
            }
            css.push('}');
        }
        (css, hashes)
    }
}

/// Computes content-addressed classes for `id` directly from `NodeStore` word tables.
pub fn resolve_store_node_style(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    resolve_store_node_style_with_naming(
        store,
        id,
        systems,
        allow_new,
        None,
        CssClassNaming::default(),
        has_rule,
    )
}

/// Same as [`resolve_store_node_style`], applying `id_scope` to CSS Anchor Positioning names.
#[inline]
pub fn resolve_store_node_style_scoped(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    id_scope: Option<&str>,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    resolve_store_node_style_with_naming(
        store,
        id,
        systems,
        allow_new,
        id_scope,
        CssClassNaming::default(),
        has_rule,
    )
}

/// Same as [`resolve_store_node_style_scoped`], with an explicit [`CssClassNaming`] mode.
#[inline]
pub fn resolve_store_node_style_with_naming(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    allow_new: bool,
    id_scope: Option<&str>,
    naming: CssClassNaming,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    let active = systems.active_mask(store, id);
    resolve_store_node_style_scoped_with_active(
        store, id, systems, active, allow_new, id_scope, naming, has_rule,
    )
}

/// Same as [`resolve_store_node_style_with_naming`], reusing a precomputed `active` plugin bitmask.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_store_node_style_scoped_with_active(
    store: &NodeStore,
    id: NodeId,
    systems: &WebTableRegistry,
    active: u128,
    allow_new: bool,
    id_scope: Option<&str>,
    naming: CssClassNaming,
    has_rule: impl Fn(&str) -> bool,
) -> ResolvedNodeStyle {
    let mut out = ResolvedNodeStyle {
        naming,
        ..ResolvedNodeStyle::default()
    };
    if id == NodeId::ROOT {
        out.classes.push_str("nv nv-r");
    } else {
        out.classes.push_str("nv");
        if store.is_inline(id) {
            out.classes.push_str(" nv-i");
        } else if store.is_inline_context_root(id) && !store.children(id).is_empty() {
            out.classes.push_str(" nv-p");
        }
    }
    // Scroll-container marker: snapshot restore, hydration DSD promotion, and `wasm_snapshot`
    // locate scroll offsets via `.nv-s` in DOM order. `nv-sy` / `nv-sx` name the scrolling
    // axes so the base layer can keep scroll content at its natural size on those axes.
    let mut has_sy = false;
    let mut has_sx = false;
    if let Some(scroll) = store.try_row::<Scroll>(id) {
        let axes = scroll.axes();
        has_sy = matches!(axes, ScrollAxes::Vertical | ScrollAxes::Both);
        has_sx = matches!(axes, ScrollAxes::Horizontal | ScrollAxes::Both);
        out.classes.push_str(match axes {
            ScrollAxes::Vertical => " nv-s nv-sy",
            ScrollAxes::Horizontal => " nv-s nv-sx",
            ScrollAxes::Both => " nv-s nv-sy nv-sx",
            ScrollAxes::None => " nv-s",
        });
    }
    if let Some(vis) = store.try_row::<nativeview_tables::tables::Visual>(id) {
        if !has_sy
            && matches!(
                vis.overflow_y(),
                nativeview_tables::tables::Overflow::Auto | nativeview_tables::tables::Overflow::Scroll
            )
        {
            out.classes.push_str(" nv-sy");
        }
        if !has_sx
            && matches!(
                vis.overflow_x(),
                nativeview_tables::tables::Overflow::Auto | nativeview_tables::tables::Overflow::Scroll
            )
        {
            out.classes.push_str(" nv-sx");
        }
    }

    let mut decls = String::new();
    write_store_node_css_scoped(store, id, false, id_scope, &mut decls);
    let struct_mask = active & systems.structural_css_mask();
    if struct_mask != 0 {
        systems.for_each_in_mask(struct_mask, |sys| {
            sys.write_structural_css(store, id, id_scope, &mut decls);
        });
    }
    if !decls.is_empty() {
        let cls = format_content_class_with(naming, "n", "_n", &[decls.as_bytes()]);
        if allow_new || has_rule(&cls) {
            out.classes.push(' ');
            out.classes.push_str(&cls);
            out.structural_rule = Some((cls, decls));
        } else {
            out.inline_fallback = decls;
        }
    }

    if let Some(inter) = store.try_row::<Interaction>(id) {
        if let Some((cls, decl)) = format_cursor_rule_with(inter.cursor(), naming) {
            out.classes.push(' ');
            out.classes.push_str(cls);
            out.cursor_rule = Some((cls, decl));
        }
        let sr_res = inter.state_rules();
        if !sr_res.is_none()
            && let Some(rules) = store.resource::<StateRules>(sr_res)
        {
            let start = out.state_rules.len();
            compile_node_state_rules_view_with(
                rules,
                Some(store),
                true,
                naming,
                &mut out.state_rules,
            );
            for compiled in &out.state_rules[start..] {
                out.classes.push(' ');
                out.classes.push_str(&compiled.class_name);
            }
        }
    }

    if let Some(resp) = store.try_row::<Responsive>(id) {
        let rr_res = resp.rules();
        let rules_view = if !rr_res.is_none() {
            store
                .resource::<ResponsiveRules>(rr_res)
                .unwrap_or(ResponsiveRulesView::EMPTY)
        } else {
            ResponsiveRulesView::EMPTY
        };
        let start = out.media_rules.len();
        compile_node_media_rules_view_with(
            resp.show_on(),
            rules_view,
            Some(store),
            naming,
            &mut out.media_rules,
        );
        if let Some(container_rules) = store.resource::<ContainerRules>(resp.container_rules()) {
            compile_node_container_rules_view_with(
                container_rules,
                Some(store),
                !container_display_allowed(store, id),
                naming,
                &mut out.media_rules,
            );
        }
        for compiled in &out.media_rules[start..] {
            out.classes.push(' ');
            out.classes.push_str(&compiled.class_name);
        }
    }

    let style_mask = active & systems.style_providers_mask();
    if style_mask != 0 {
        let since = (out.base_class_rules.len(), out.class_rules.len(), out.media_rules.len());
        systems.for_each_in_mask(style_mask, |sys| {
            sys.resolve_style(store, id, id_scope, &mut out);
        });
        out.enforce_rule_budget(since, allow_new, &has_rule);
    }

    out
}
