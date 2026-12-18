//! Content-addressed deduplicated structural, `@media`, `:hover`/`:active`/`:focus`/`:disabled`,
//! cursor, and plugin-contributed (`WebTableSystem::resolve_style`) stylesheet cache directly over
//! `NodeStore` word tables.

mod memo;
mod resolve;
#[cfg(target_arch = "wasm32")]
mod wasm;

pub use memo::AppliedStyle;
pub(crate) use resolve::resolve_store_node_style_scoped_with_active;
pub use resolve::{
    resolve_store_node_style, resolve_store_node_style_scoped, resolve_store_node_style_with_naming,
};

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::hash::HashSet;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Interaction, Responsive};

use crate::css::CssClassNaming;
pub use super::resolved_style::ResolvedNodeStyle;
use crate::media_css::{CompiledConditionalRule, ConditionalTier, ConditionalTierCss};
use crate::state_css::CompiledStateRule;
use crate::table_system::WebTableRegistry;

/// Maximum number of deduplicated dynamic CSS rules emitted before falling back to inline styles.
pub const MAX_DYNAMIC_RULES: usize = 8192;
/// Number of ordered interactive/semantic/group cascade tiers (`nv-st0..8`).
pub const STATE_TIER_COUNT: usize = 9;
/// Batch threshold before rewriting a fallback `<style>` element wholesale on `wasm32`.
pub const INCREMENTAL_RULE_BATCH_THRESHOLD: usize = 32;

/// Registration position in a [`StyleSheetCache`] ([`StyleSheetCache::watermark`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CssWatermark {
    keyframes: usize,
    /// [`StyleSheetCache::token_gen`] at the mark.
    tokens: u64,
    base: usize,
    structural: usize,
    media: usize,
    state: [usize; STATE_TIER_COUNT],
}

/// Number of distinct structural style mutations on a single node without state/responsive rules
/// before unseen structural rules fall back to inline `style` instead of calling `sheet.insertRule`.
const DYNAMIC_STYLE_CHURN_THRESHOLD: u8 = 2;

#[derive(Clone, Copy, Default)]
pub(crate) struct NodeStyleChurn {
    raw_id: u32,
    last_hash: u64,
    changes: u8,
}

/// Content-addressed CSS stylesheet cache shared between SSR and live `wasm32` DOM.
#[derive(Default)]
pub struct StyleSheetCache {
    memo: memo::Memo,
    /// Optional per-surface ID/anchor scope (`data-nv-scope` on non-root island mounts).
    pub(crate) id_scope: Option<String>,
    pub(crate) class_naming: CssClassNaming,
    pub(crate) naming_explicit: bool,
    /// Named `@keyframes` rules emitted at top level (`(name, body)`).
    pub(crate) keyframes: Vec<(Rc<str>, String)>,
    /// Live store-native semantic token palette rules (`:root` / `[data-nv-scope]` /
    /// `[data-nv-theme]`), one per selector, emitted into `@layer nv-base` before structural rules.
    pub(crate) token_rules: Vec<crate::css::tokens::TokenRule>,
    /// Bumped whenever [`Self::token_rules`] changes (monotonic, survives [`Self::clear`]).
    pub(crate) token_gen: u64,
    /// Last synced `NodeStore::tokens().epoch()`.
    pub(crate) token_epoch: u64,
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
    /// Per-node structural style churn tracker indexed by `NodeId::index()` to route continuously
    /// mutating layout dimensions (virtual-list spacers/offsets, sliders, progress bars) to inline
    /// `style` instead of invalidating the document stylesheet via `insertRule`.
    pub(crate) node_style_churn: Vec<NodeStyleChurn>,
    /// Pending top-level blocks ([`ResolvedNodeStyle::push_at_rule`] / `@keyframes`), each one or
    /// more complete rules; the only cascade input split into rules by the browser's parser.
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_blocks: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_structural: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_media: Vec<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_state: [Vec<String>; STATE_TIER_COUNT],
    /// Every active palette rule as one `@layer nv-base{…}` text for this surface's
    /// [`crate::document_host::PaletteSheet`], set when any palette changed.
    #[cfg(target_arch = "wasm32")]
    pub(crate) pending_palette: Option<String>,
    #[cfg(target_arch = "wasm32")]
    pub(crate) palette_sheet: Option<crate::document_host::PaletteSheet>,
}

impl StyleSheetCache {
    /// Creates an empty [`StyleSheetCache`] with default class naming.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the surface's optional CSS anchor-name scope (`None` for the root page surface).
    pub fn set_id_scope(&mut self, scope: Option<String>) {
        let scope = scope.filter(|s| !s.trim().is_empty());
        if self.id_scope != scope {
            self.memo.clear();
            self.id_scope = scope;
        }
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

    /// Clears all cached structural, media/container, state, and palette rules (and removes the
    /// live palette sheet).
    pub fn clear(&mut self) {
        self.keyframes.clear();
        self.token_rules.clear();
        self.token_epoch = 0;
        self.base.clear();
        self.structural.clear();
        self.structural_known.clear();
        self.media.clear();
        self.media_seen.clear();
        for tier in &mut self.state { tier.clear(); }
        self.state_seen.clear();
        self.memo.clear();
        self.node_style_churn.clear();
        #[cfg(target_arch = "wasm32")]
        { self.pending_blocks.clear(); self.pending_structural.clear(); self.pending_media.clear(); self.pending_state = Default::default(); self.pending_palette = None; self.palette_sheet = None; }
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
            && self.keyframes.is_empty()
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
    ) -> Rc<AppliedStyle> {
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
    ) -> Rc<AppliedStyle> {
        let has_layered_overrides = store.has::<Responsive>(id)
            || store
                .try_row::<Interaction>(id)
                .is_some_and(|i| !i.state_rules().is_none());
        let idx = id.index() as usize;
        let raw_id = id.raw();
        let is_churning = !has_layered_overrides
            && self
                .node_style_churn
                .get(idx)
                .is_some_and(|c| c.raw_id == raw_id && c.changes >= DYNAMIC_STYLE_CHURN_THRESHOLD);
        let allow_new = !is_churning && self.rule_count() < MAX_DYNAMIC_RULES;
        let style = self.resolve_cached(store, id, systems, active, has_layered_overrides, allow_new);
        self.record_churn(store, id, &style);
        style
    }

    fn register(&mut self, resolved: &mut ResolvedNodeStyle) {
        if let Some((cls, decls)) = resolved.structural_rule.take() {
            self.register_layered(false, &cls, Cow::Owned(decls));
        }
        // Cursor classes are a tiny closed set: known hits must not allocate the declarations.
        if let Some((cls, decls)) = resolved.cursor_rule.take() {
            self.register_layered(false, cls, Cow::Borrowed(decls));
        }
        for (name, body) in std::mem::take(&mut resolved.keyframes_rules) {
            self.register_keyframes(&name, body);
        }
        for (cls, decls) in std::mem::take(&mut resolved.base_class_rules) {
            self.register_layered(true, &cls, decls);
        }
        for (cls, decls) in std::mem::take(&mut resolved.class_rules) {
            self.register_layered(false, &cls, Cow::Owned(decls));
        }
        for mr in std::mem::take(&mut resolved.media_rules) {
            if self.media_seen.insert(mr.class_name.clone()) {
                #[cfg(target_arch = "wasm32")]
                self.pending_media.push(format!(
                    "@layer {}{{{}}}",
                    mr.tier.layer(),
                    mr.to_css_rule()
                ));
                self.media.push(mr);
            }
        }
        for sr in std::mem::take(&mut resolved.state_rules) {
            if self.state_seen.insert(sr.class_name.clone()) {
                let tier = sr
                    .state
                    .cascade_tier()
                    .unwrap_or(0)
                    .min(STATE_TIER_COUNT - 1);
                #[cfg(target_arch = "wasm32")]
                self.pending_state[tier]
                    .push(format!("@layer nv-st{tier}{{{}}}", sr.to_css_rule()));
                self.state[tier].push(sr);
            }
        }
    }

    fn register_keyframes(&mut self, key: &str, rule_css: Cow<'static, str>) {
        if self.structural_known.contains(key) { return; }
        let key: Rc<str> = Rc::from(key);
        self.structural_known.insert(Rc::clone(&key));
        let rule_css = rule_css.into_owned();
        #[cfg(target_arch = "wasm32")]
        self.pending_blocks.push(rule_css.clone());
        self.keyframes.push((key, rule_css));
    }

    fn register_layered(&mut self, is_base: bool, cls: &str, decls: Cow<'static, str>) {
        if self.structural_known.contains(cls) { return; }
        let cls: Rc<str> = Rc::from(cls);
        self.structural_known.insert(Rc::clone(&cls));
        if decls.is_empty() { return; }
        let decls = decls.into_owned();
        #[cfg(target_arch = "wasm32")]
        {
            let layer = if is_base { "nv-base" } else { "nv-s" };
            let rule = if is_wrapped_rule(&decls) { format!("@layer {layer}{{{decls}}}") } else { format!("@layer {layer}{{.{cls}{{{decls}}}}}") };
            self.pending_structural.push(rule);
        }
        let target = if is_base { &mut self.base } else { &mut self.structural };
        target.push((cls, decls));
    }

    /// Position after every rule registered so far (see [`Self::serialize_css_since`]).
    pub fn watermark(&self) -> CssWatermark {
        CssWatermark {
            keyframes: self.keyframes.len(),
            tokens: self.token_gen,
            base: self.base.len(),
            structural: self.structural.len(),
            media: self.media.len(),
            state: core::array::from_fn(|t| self.state[t].len()),
        }
    }

    /// Serializes all accumulated rules (keyframes, structural, `@media`, ordered state tiers)
    /// into CSS Cascade Layers so SSR `<style data-nv-ssr>` and live `adoptedStyleSheets`
    /// maintain identical tier ordering (`nv-base < nv-s < nv-m < nv-cq < nv-st0..8`).
    pub fn serialize_css(&self) -> (String, Vec<String>) { self.serialize_css_since(CssWatermark::default()) }

    /// [`Self::serialize_css`] restricted to rules registered after `mark`: O(new rules),
    /// independent of how many rules were registered or seeded before it.
    pub fn serialize_css_since(&self, mark: CssWatermark) -> (String, Vec<String>) {
        use core::fmt::Write as _;
        let mut css = String::new();
        let mut hashes = Vec::new();
        for (key, rule_css) in self.keyframes.get(mark.keyframes..).unwrap_or_default() {
            css.push_str(rule_css);
            hashes.push(String::from(&**key));
        }
        let tok_rules = self.token_rules_since(mark.tokens);
        if !tok_rules.is_empty() {
            css.push_str("@layer nv-base{");
            for rule in tok_rules {
                css.push_str(&rule.rule);
                hashes.push(String::from(&*rule.key));
            }
            css.push('}');
        }
        for (layer, rules) in [
            ("nv-base", self.base.get(mark.base..).unwrap_or_default()),
            ("nv-s", self.structural.get(mark.structural..).unwrap_or_default()),
        ] {
            if rules.is_empty() { continue; }
            let _ = write!(css, "@layer {layer}{{");
            for (cls, decls) in rules {
                if is_wrapped_rule(decls) { css.push_str(decls); } else { let _ = write!(css, ".{cls}{{{decls}}}"); }
                hashes.push(String::from(&**cls));
            }
            css.push('}');
        }
        let conditional = self.media.get(mark.media..).unwrap_or_default();
        for tier in [ConditionalTier::Media, ConditionalTier::Container] {
            let mut rules = conditional.iter().filter(|r| r.tier == tier).peekable();
            if rules.peek().is_none() { continue; }
            let _ = write!(css, "@layer {}{{", tier.layer());
            for mr in rules { mr.write_css_rule_into(&mut css); hashes.push(mr.class_name.clone()); }
            css.push('}');
        }
        for (tier_idx, tier) in self.state.iter().enumerate() {
            let tier = tier.get(mark.state[tier_idx]..).unwrap_or_default();
            if tier.is_empty() { continue; }
            let _ = write!(css, "@layer nv-st{tier_idx}{{");
            for sr in tier { sr.write_css_rule_into(&mut css); hashes.push(sr.class_name.clone()); }
            css.push('}');
        }
        (css, hashes)
    }
}

/// Whether a plugin class rule body is a complete wrapped at-rule (`@supports ...{.c{...}}`,
/// `@starting-style{.c.c{...}}`) rather than a bare declaration list for `.c{...}`.
#[inline]
fn is_wrapped_rule(decls: &str) -> bool {
    decls.starts_with('@')
}
