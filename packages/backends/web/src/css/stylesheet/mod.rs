//! Content-addressed deduplicated structural, `@media`, `:hover`/`:active`/`:focus`/`:disabled`,
//! cursor, and plugin-contributed (`WebTableSystem::resolve_style`) stylesheet cache directly over
//! `NodeStore` word tables.

mod memo;
mod resolve;
#[cfg(target_arch = "wasm32")]
mod wasm;

pub use memo::AppliedStyle;
#[cfg(feature = "ssr")]
pub(crate) use memo::SnapshotMemo;
pub(crate) use resolve::resolve_store_node_style_scoped_with_active;
pub use resolve::{
    resolve_store_node_style, resolve_store_node_style_scoped, resolve_store_node_style_with_naming,
};

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_abi::hash::HashSet;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::rules::{LAYER_COUNT, LAYER_NAMES};
use nativeview_tables::tables::Responsive;

use crate::css::CssClassNaming;
pub use super::resolved_style::ResolvedNodeStyle;
use crate::media_css::{CompiledConditionalRule, ConditionalTier};
#[cfg(target_arch = "wasm32")]
use crate::media_css::ConditionalTierCss;
use crate::state_css::CompiledStyleRule;
use crate::table_system::WebTableRegistry;

/// Maximum number of deduplicated dynamic CSS rules emitted before falling back to inline styles.
pub const MAX_DYNAMIC_RULES: usize = 8192;
/// Number of ordered interactive/semantic/group cascade tiers (`nv-st0..8`).
pub const STATE_TIER_COUNT: usize = 9;
/// Batch threshold before rewriting a fallback `<style>` element wholesale on `wasm32`.
pub const INCREMENTAL_RULE_BATCH_THRESHOLD: usize = 32;

/// Registration position in a [`StyleSheetCache`] ([`StyleSheetCache::watermark`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CssWatermark {
    keyframes: usize,
    /// [`StyleSheetCache::token_gen`] at the mark.
    tokens: u64,
    base: usize,
    structural: usize,
    media: usize,
    layered: [usize; LAYER_COUNT],
}

impl Default for CssWatermark {
    fn default() -> Self {
        Self {
            keyframes: 0,
            tokens: 0,
            base: 0,
            structural: 0,
            media: 0,
            layered: [0; LAYER_COUNT],
        }
    }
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
pub struct StyleSheetCache {
    memo: memo::Memo,
    /// Optional per-surface ID/anchor scope (`data-nv-scope` on non-root island mounts).
    pub(crate) id_scope: Option<String>,
    pub(crate) class_naming: CssClassNaming,
    pub(crate) naming_explicit: bool,
    /// Named `@keyframes` rules emitted at top level (`(name, body)`).
    pub(crate) keyframes: Vec<(Rc<str>, String)>,
    /// Registered CSS `@property` rules from `NodeStore::tokens()`, emitted at top level before
    /// `@layer nv-base` in both `PaletteSheet` and SSR stylesheets.
    pub(crate) property_rules: Vec<crate::css::tokens::TokenRule>,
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
    /// Unified Option-5 `@layer` buckets (`0..LAYER_COUNT` matching [`LAYER_NAMES`]).
    pub(crate) layered: [Vec<CompiledStyleRule>; LAYER_COUNT],
    pub(crate) layered_seen: HashSet<String>,
    /// Per-node structural style churn tracker indexed by `NodeId::index()` to route continuously
    /// mutating layout dimensions (virtual-list spacers/offsets, sliders, progress bars) to inline
    /// `style` instead of invalidating the document stylesheet via `insertRule`.
    pub(crate) node_style_churn: Vec<NodeStyleChurn>,
    /// See [`Self::live`].
    live: bool,
    /// SSR classes were seeded: hydrated nodes keep them.
    ssr_seeded: bool,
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

impl Default for StyleSheetCache {
    fn default() -> Self {
        Self {
            memo: memo::Memo::default(),
            id_scope: None,
            class_naming: CssClassNaming::default(),
            naming_explicit: false,
            keyframes: Vec::new(),
            property_rules: Vec::new(),
            token_rules: Vec::new(),
            token_gen: 0,
            token_epoch: 0,
            base: Vec::new(),
            structural: Vec::new(),
            structural_known: HashSet::default(),
            media: Vec::new(),
            media_seen: HashSet::default(),
            layered: core::array::from_fn(|_| Vec::new()),
            layered_seen: HashSet::default(),
            node_style_churn: Vec::new(),
            live: false,
            ssr_seeded: false,
            #[cfg(target_arch = "wasm32")]
            pending_blocks: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_structural: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_media: Vec::new(),
            #[cfg(target_arch = "wasm32")]
            pending_state: Default::default(),
            #[cfg(target_arch = "wasm32")]
            pending_palette: None,
            #[cfg(target_arch = "wasm32")]
            palette_sheet: None,
        }
    }
}

impl StyleSheetCache {
    /// Creates an empty [`StyleSheetCache`] with default class naming for serialized documents
    /// (SSR, snapshots): every structural declaration is in a class, so the markup needs no
    /// inline `style` under a strict CSP.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates the cache of a live document. Absolutely positioned boxes keep their own place and
    /// size inline: virtualized cells mount at a new position on every scroll step, and a rule
    /// per position would grow the sheet and invalidate the document's style each time.
    pub fn live() -> Self {
        Self { live: true, ..Self::default() }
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
        self.property_rules.clear();
        self.token_rules.clear();
        self.token_epoch = 0;
        self.base.clear();
        self.structural.clear();
        self.structural_known.clear();
        self.media.clear();
        self.media_seen.clear();
        for bucket in &mut self.layered { bucket.clear(); }
        self.layered_seen.clear();
        self.memo.clear();
        self.node_style_churn.clear();
        self.ssr_seeded = false;
        #[cfg(target_arch = "wasm32")]
        { self.pending_blocks.clear(); self.pending_structural.clear(); self.pending_media.clear(); self.pending_state = Default::default(); self.pending_palette = None; self.palette_sheet = None; }
    }

    /// Returns the total number of distinct CSS rules currently cached.
    pub fn rule_count(&self) -> usize {
        self.structural_known.len()
            + self.media.len()
            + self.layered.iter().map(Vec::len).sum::<usize>()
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
            && self.layered.iter().all(Vec::is_empty);
        self.memo.clear();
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
                self.ssr_seeded = true;
                if !self.structural_known.contains(trimmed) {
                    self.structural_known.insert(Rc::from(trimmed));
                }
                self.media_seen.insert(trimmed.to_owned());
                self.layered_seen.insert(trimmed.to_owned());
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
        let has_layered_overrides = store.has::<Responsive>(id);
        let idx = id.index();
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
        for rule in std::mem::take(&mut resolved.style_rules) {
            if self.layered_seen.insert(rule.class_name.clone()) {
                let rank = usize::from(rule.layer_rank).min(LAYER_COUNT - 1);
                #[cfg(target_arch = "wasm32")]
                {
                    let wrapped = format!("@layer {}{{{}}}", LAYER_NAMES[rank], rule.css_rule);
                    if rank == 0 {
                        self.pending_structural.push(wrapped);
                    } else if rank < 4 {
                        self.pending_media.push(wrapped);
                    } else {
                        let tier = ((rank - 4) / 4).min(STATE_TIER_COUNT - 1);
                        self.pending_state[tier].push(wrapped);
                    }
                }
                self.layered[rank].push(rule);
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
            layered: core::array::from_fn(|r| self.layered[r].len()),
        }
    }

    /// Serializes all accumulated rules (keyframes, structural, `@media`, `@container`, and
    /// compound/state tiers) into the deterministic Option-5 CSS Cascade Layers ladder so SSR
    /// `<style data-nv-ssr>` and live `adoptedStyleSheets` maintain identical total order.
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
        for rule in self.property_rules_since(mark.tokens) {
            css.push_str(&rule.rule);
            hashes.push(String::from(&*rule.key));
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
        for rank in 0..LAYER_COUNT {
            let cond_tier = match rank {
                1 => Some(ConditionalTier::Media),
                2 => Some(ConditionalTier::Container),
                _ => None,
            };
            let has_cond = cond_tier
                .is_some_and(|t| conditional.iter().any(|r| r.tier == t));
            let rules = self.layered[rank].get(mark.layered[rank]..).unwrap_or_default();
            if !has_cond && rules.is_empty() {
                continue;
            }
            let _ = write!(css, "@layer {}{{", LAYER_NAMES[rank]);
            if let Some(t) = cond_tier {
                for mr in conditional.iter().filter(|r| r.tier == t) {
                    mr.write_css_rule_into(&mut css);
                    hashes.push(mr.class_name.clone());
                }
            }
            for sr in rules {
                sr.write_css_rule_into(&mut css);
                hashes.push(sr.class_name.clone());
            }
            css.push('}');
        }
        (css, hashes)
    }
}

/// Whether a plugin class rule body is a complete wrapped at-rule (`@supports ...{.c{...}}`,
/// `@starting-style{.c.c{...}}`) rather than a bare declaration list for `.c{...}`.
#[inline]
pub(crate) fn is_wrapped_rule(decls: &str) -> bool {
    decls.starts_with('@')
}

#[cfg(test)]
mod style_rule_cascade_tests {
    use nativeview_abi::ColorRgba;
    use nativeview_store::{NodeId, NodeStore, RowPatch};
    use nativeview_tables::interaction::InteractionState;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{StyleRule, StyleRules};
    use nativeview_tables::tables::Responsive;
    use nativeview_tables::StylePatchExt;

    use super::StyleSheetCache;
    use crate::table_system::WebTableRegistry;

    #[test]
    fn coalesced_hover_rule_wins_even_when_registered_before_accent_in_stylesheet() {
        nativeview_tables::tables::register_core_tables();
        let subtle = ColorRgba::rgba(15, 23, 42, 16);
        let accent = ColorRgba::rgb(99, 102, 241);
        let ink = ColorRgba::rgb(17, 24, 39);

        let mut store = NodeStore::new();
        let (navbar_node, tabs_recipe_node, coalesced_trigger_node) = {
            let mut tx = store.tx();
            let a = tx.create();
            let b = tx.create();
            let c = tx.create();
            tx.set_children(NodeId::ROOT, &[a, b, c]);

            // Node A (Navbar): registers hover:bg-subtle FIRST in stylesheet insertion order.
            let nav_rules = StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().bg(subtle),
            )]);
            tx.edit::<Responsive>(a).style_rules(Some(&nav_rules));

            // Node B (TabsRecipe): registers hover:bg-accent SECOND in stylesheet insertion order.
            let recipe_rules = StyleRules::new(vec![StyleRule::state(
                InteractionState::HOVER,
                RowPatch::new().bg(accent),
            )]);
            tx.edit::<Responsive>(b).style_rules(Some(&recipe_rules));

            // Node C (TabTrigger merging TabsRecipe + hover:bg-subtle overlay): after TypedStyle
            // coalescing, carries ONE HOVER rule with bg=subtle (plus preserved non-overlapping
            // properties like color).
            let mut merged_patch = RowPatch::new().bg(accent).color(ink);
            merged_patch.merge(&RowPatch::new().bg(subtle));
            let coalesced_rules =
                StyleRules::new(vec![StyleRule::state(InteractionState::HOVER, merged_patch)]);
            tx.edit::<Responsive>(c).style_rules(Some(&coalesced_rules));
            (a, b, c)
        };

        let mut cache = StyleSheetCache::new();
        let systems = WebTableRegistry::default();
        let _ = cache.resolve_node(&store, navbar_node, &systems);
        let _ = cache.resolve_node(&store, tabs_recipe_node, &systems);
        let resolved_c = cache.resolve_node(&store, coalesced_trigger_node, &systems);

        // Node C must emit ONE `:hover` class (never two competing `:hover` classes where
        // stylesheet insertion order would let `bg-accent` override `bg-subtle`).
        let hover_classes: Vec<&str> = resolved_c
            .classes
            .split_whitespace()
            .filter(|cls| cls.starts_with("nv-s-"))
            .collect();
        assert_eq!(
            hover_classes.len(),
            1,
            "expected exactly one :hover class on coalesced node, got {hover_classes:?} (classes: {})",
            resolved_c.classes
        );

        let (css, _) = cache.serialize_css();
        let cls = hover_classes[0];
        let rule_start = css.find(cls).expect("coalesced class present in stylesheet");
        let rule_slice = &css[rule_start..];
        let rule_end = rule_slice.find('}').expect("closing brace");
        let decl = &rule_slice[..rule_end];
        assert!(
            decl.contains("rgba(15,23,42,") || decl.contains("rgba(15, 23, 42,"),
            "expected subtle hover bg in `{decl}`"
        );
        assert!(
            !decl.contains("rgb(99,102,241)") && !decl.contains("#6366f1"),
            "accent hover bg must not leak into `{decl}`"
        );
        assert!(
            decl.contains("color:"),
            "non-overlapping hover text color must be preserved in `{decl}`"
        );
    }

    /// Two nodes share the rule for small screens. The first one puts it into the sheet before the
    /// second one's rule for middle screens, and it still has to win on the second node.
    #[test]
    fn a_later_rule_of_a_node_wins_wherever_its_class_stands_in_the_sheet() {
        nativeview_tables::tables::register_core_tables();
        let small = StyleRule::media(MediaQuery::max_width(640), RowPatch::new().gap(1.0));
        let middle = StyleRule::media(MediaQuery::max_width(900), RowPatch::new().gap(2.0));
        let mut store = NodeStore::new();
        let (first, second) = {
            let mut tx = store.tx();
            let (a, b) = (tx.create(), tx.create());
            tx.set_children(NodeId::ROOT, &[a, b]);
            tx.edit::<Responsive>(a).style_rules(Some(&StyleRules::new(vec![small.clone()])));
            tx.edit::<Responsive>(b).style_rules(Some(&StyleRules::new(vec![middle, small])));
            (a, b)
        };
        let mut cache = StyleSheetCache::new();
        let systems = WebTableRegistry::default();
        let alone = cache.resolve_node(&store, first, &systems).classes.to_string();
        let both = cache.resolve_node(&store, second, &systems).classes.to_string();
        let (css, _) = cache.serialize_css();
        let media = |classes: &str| classes.split(' ').filter(|c| c.starts_with("nv-m-")).map(str::to_owned).collect::<Vec<_>>();
        let (alone, both) = (media(&alone), media(&both));
        assert_eq!((alone.len(), both.len()), (1, 2), "{css}");
        assert!(css.contains(&format!("{{.{}{{", alone[0])), "one rule weighs one class: {css}");
        assert!(css.contains(&format!("{{.{}{{", both[0])), "{css}");
        assert!(css.contains(&format!("{{.{0}.{0}{{", both[1])), "the second rule weighs two: {css}");
    }
}
