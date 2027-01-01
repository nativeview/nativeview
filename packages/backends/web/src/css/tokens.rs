//! Web CSS custom property (`--nv-*`) emission for store-native [`nativeview_store::TokenTable`]
//! palettes (`:root` and nested `[data-nv-theme="<id>"]`) and `var(--nv-*)` / `color-mix(...)`
//! lowering for bound [`SemanticColorSlot`] channels.

use core::fmt::Write as _;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, CssPropertySyntax, SemanticColor};
use nativeview_store::{
    sanitize_theme_attr_id, CssPropertyRecord, NodeId, NodeStore, Rgba, SemanticColorBindings,
    SemanticColorSlot, SEMANTIC_COLOR_COUNT,
};
use nativeview_tables::tables::VisualRef;

use super::{format_content_class_with, CssClassNaming, WriteCss};
use crate::stylesheet::StyleSheetCache;

/// One live palette rule of a surface: latest-wins per `selector`.
#[derive(Debug, Clone)]
pub(crate) struct TokenRule {
    pub(crate) selector: String,
    /// Content hash of `rule` (the SSR hash list entry).
    pub(crate) key: Rc<str>,
    /// `selector{--nv-*:…;}`.
    pub(crate) rule: String,
    /// [`StyleSheetCache::token_gen`] at which this rule text was last (re)registered.
    pub(crate) generation: u64,
}

impl StyleSheetCache {
    /// Syncs store-native semantic color palettes and `@property` descriptors into this cache when
    /// `store.tokens().epoch()` advances. Rules stay one per selector/property (bounded by the live
    /// palette + property count): a changed rule replaces its entry, a removed palette is pruned,
    /// and empty state clears the set.
    pub fn sync_token_palettes(&mut self, store: &NodeStore) {
        let tokens = store.tokens();
        if self.token_epoch == tokens.epoch() {
            return;
        }
        self.token_epoch = tokens.epoch();
        let fresh_props = if tokens.has_css_properties() {
            format_css_property_rules(tokens.css_properties())
        } else {
            Vec::new()
        };
        let fresh = if tokens.has_any_palette() {
            format_token_palette_rules(store, self.id_scope.as_deref())
        } else {
            Vec::new()
        };
        let generation = self.token_gen + 1;
        let mut changed = sync_rule_list(&mut self.property_rules, fresh_props, "nv-prop-", generation);
        let fresh_tok: Vec<(String, String)> = fresh
            .into_iter()
            .map(|(selector, decls)| {
                let mut rule = String::with_capacity(selector.len() + decls.len() + 2);
                let _ = write!(rule, "{selector}{{{decls}}}");
                (selector, rule)
            })
            .collect();
        changed |= sync_rule_list(&mut self.token_rules, fresh_tok, "nv-tok-", generation);
        if !changed {
            return;
        }
        self.token_gen = generation;
        #[cfg(target_arch = "wasm32")]
        {
            let mut css = String::new();
            for r in &self.property_rules {
                css.push_str(&r.rule);
            }
            if !self.token_rules.is_empty() {
                css.push_str("@layer nv-base{");
                self.token_rules.iter().for_each(|r| css.push_str(&r.rule));
                css.push('}');
            }
            self.pending_palette = Some(css);
        }
    }

    /// Registered `@property` rules added or updated strictly after watermark `since`.
    pub(crate) fn property_rules_since(&self, since: u64) -> impl Iterator<Item = &TokenRule> {
        self.property_rules.iter().filter(move |r| r.generation > since)
    }

    /// Palette rules to serialize after a watermark taken at generation `since`: every rule from
    /// the first one (re)registered later on, so the re-emitted suffix keeps the rules' relative
    /// cascade order while unchanged earlier rules (`:root`) are not repeated.
    pub(crate) fn token_rules_since(&self, since: u64) -> &[TokenRule] {
        let start = self.token_rules.iter().position(|r| r.generation > since);
        start.map_or(&[], |i| &self.token_rules[i..])
    }
}

/// Replaces `slot` with `fresh` `(selector, complete_rule)` pairs, reusing unchanged entries
/// and assigning `generation` + a content-addressed key to new or updated entries.
fn sync_rule_list(
    slot: &mut Vec<TokenRule>,
    fresh: Vec<(String, String)>,
    prefix: &str,
    generation: u64,
) -> bool {
    let mut old = std::mem::take(slot);
    let mut changed = fresh.len() != old.len();
    let mut next = Vec::with_capacity(fresh.len());
    for (selector, rule) in fresh {
        if let Some(i) = old.iter().position(|r| r.selector == selector && r.rule == rule) {
            next.push(old.swap_remove(i));
            continue;
        }
        changed = true;
        let key = format_content_class_with(
            CssClassNaming::Readable,
            prefix,
            "_t",
            &[rule.as_bytes()],
        );
        next.push(TokenRule { selector, key: Rc::from(key), rule, generation });
    }
    *slot = next;
    changed
}

/// Formats one `@property --name{syntax:"...";inherits:...;initial-value:...}` CSS at-rule.
///
/// Returns `false` and writes nothing when a non-universal syntax lacks an `initial-value`,
/// because CSS Properties & Values Level 1 §2.4 forbids omitting it and forbids the CSS-wide
/// keyword `initial` as an `@property` `initial-value`.
pub(crate) fn write_css_property_rule(prop: &CssPropertyRecord, out: &mut String) -> bool {
    if prop.syntax != CssPropertySyntax::Universal && prop.initial_raw.is_none() {
        return false;
    }
    out.push_str("@property ");
    out.push_str(&prop.name);
    out.push_str("{syntax:\"");
    out.push_str(prop.syntax.as_str());
    out.push_str("\";inherits:");
    out.push_str(if prop.inherits { "true" } else { "false" });
    if let Some(ref initial) = prop.initial_raw {
        out.push_str(";initial-value:");
        out.push_str(initial);
    }
    out.push('}');
    true
}

/// Formats `(name, complete @property rule)` pairs for every valid registered [`CssPropertyRecord`].
pub(crate) fn format_css_property_rules(props: &[CssPropertyRecord]) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(props.len());
    for prop in props {
        let mut rule = String::with_capacity(prop.name.len() + 64);
        if write_css_property_rule(prop, &mut rule) {
            out.push((prop.name.clone(), rule));
        }
    }
    out
}

/// Appends `raw` as the body of a double-quoted CSS string (`"`, `\`, `<` and control characters
/// hex-escaped, so the text can neither close the string nor a `<style>` element).
fn push_css_string_body(raw: &str, out: &mut String) {
    for ch in raw.chars() {
        if matches!(ch, '"' | '\\' | '<') || ch.is_control() {
            let _ = write!(out, "\\{:x} ", u32::from(ch));
        } else {
            out.push(ch);
        }
    }
}

/// Writes `var(--nv-<role>)` (or `color-mix(in srgb,var(--nv-<role>) <pct>%,transparent)` when an
/// alpha multiplier is encoded) into `out`. Returns `false` when `slot` is unbound.
#[inline]
pub fn write_semantic_color_var(slot: SemanticColorSlot, out: &mut String) -> bool {
    let Some(idx) = slot.role_index() else {
        return false;
    };
    let name = SemanticColor::NAMES[idx as usize];
    if let Some(alpha_u8) = slot.alpha_u8() {
        let pct = (u32::from(alpha_u8) * 100 + 127) / 255;
        out.push_str("color-mix(in srgb,var(--nv-");
        out.push_str(name);
        let _ = write!(out, ") {pct}%,transparent)");
    } else {
        out.push_str("var(--nv-");
        out.push_str(name);
        out.push(')');
    }
    true
}

/// Appends `--nv-<role>:<css-color>;` declarations for every role in `colors` that differs from
/// `parent` (or every role when `parent` is `None`). Returns `true` when at least one declaration
/// was emitted.
pub(crate) fn write_palette_decls(
    colors: &[ColorRgba; SEMANTIC_COLOR_COUNT],
    parent: Option<&[ColorRgba; SEMANTIC_COLOR_COUNT]>,
    out: &mut String,
) -> bool {
    let mut wrote = false;
    for (idx, &color) in colors.iter().enumerate() {
        if parent.is_some_and(|p| p[idx] == color) {
            continue;
        }
        out.push_str("--nv-");
        out.push_str(SemanticColor::NAMES[idx]);
        out.push(':');
        color.write_css(out);
        out.push(';');
        wrote = true;
    }
    wrote
}

/// Formats `(selector, declarations)` rules for the root palette and every live nested scoped
/// palette (`[data-nv-theme="<sanitized-id>"]`, emitting only tokens differing from its parent
/// palette). The root palette targets `:root` for the page surface (`scope = None`), else the
/// island's mount root `[data-nv-scope="<scope>"]`, whose scoped palettes then match only inside
/// it, so a second surface never overwrites another surface's tokens.
pub(crate) fn format_token_palette_rules(
    store: &NodeStore,
    scope: Option<&str>,
) -> Vec<(String, String)> {
    let tokens = store.tokens();
    let mut out = Vec::new();
    let mut scope_selector = String::new();
    if let Some(scope) = crate::document_host::scope::normalize_scope(scope) {
        let _ = write!(scope_selector, "[{}=\"", crate::document_host::MOUNT_ROOT_SCOPE_ATTR);
        push_css_string_body(scope, &mut scope_selector);
        scope_selector.push_str("\"]");
    }
    if let Some(root) = tokens.root_palette() {
        let mut decls = String::with_capacity(SEMANTIC_COLOR_COUNT * 24);
        if write_palette_decls(&root.colors, None, &mut decls) {
            let selector = if scope_selector.is_empty() { ":root" } else { &scope_selector };
            out.push((String::from(selector), decls));
        }
    }
    for scoped in tokens.scoped_palettes() {
        let Some(clean_id) = sanitize_theme_attr_id(&scoped.attr_id) else {
            continue;
        };
        let parent_colors = scoped
            .parent
            .and_then(|pid| tokens.palette(pid))
            .map(|p| &p.colors);
        let mut decls = String::with_capacity(256);
        if write_palette_decls(&scoped.colors, parent_colors, &mut decls) {
            let mut selector = String::with_capacity(scope_selector.len() + clean_id.len() + 19);
            if !scope_selector.is_empty() {
                selector.push_str(&scope_selector);
                selector.push(' ');
            }
            selector.push_str("[data-nv-theme=\"");
            selector.push_str(&clean_id);
            selector.push_str("\"]");
            out.push((selector, decls));
        }
    }
    out
}

/// Writes the resolved CSS border color (`var(--nv-...)` when semantically bound, else `#rrggbb` /
/// `rgba(...)`, `transparent` when unset) into `out`.
pub(crate) fn write_border_color(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) {
    write_bound_color(store, id, |b| b.border_color, v.border_color(), out);
}

/// The plain background color of `v`, without its fill.
pub(crate) fn write_background_color(store: &NodeStore, id: NodeId, v: VisualRef<'_>, out: &mut String) {
    write_bound_color(store, id, |b| b.background, v.background(), out);
}

/// The theme color `id` binds, else `color`.
fn write_bound_color(
    store: &NodeStore,
    id: NodeId,
    slot: fn(SemanticColorBindings) -> SemanticColorSlot,
    color: Rgba,
    out: &mut String,
) {
    let bound = store.tokens().has_any_palette().then(|| store.semantic_color_bindings(id)).flatten().map(slot);
    match bound.filter(|s| s.is_some()) {
        Some(slot) => { write_semantic_color_var(slot, out); }
        None => ColorRgba::from(color).write_css(out),
    }
}
