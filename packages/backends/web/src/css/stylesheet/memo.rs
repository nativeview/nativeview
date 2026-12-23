//! Reuse a resolved class list within one store snapshot. Row words contain store-local
//! string spans and resource handles, so neither the store identity nor the epoch is optional.

use std::rc::Rc;

use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{
    NodeId, NodeStore, NvTable, SemanticColorBindings, TableSet, words_as_le_bytes,
};
use nativeview_tables::tables::{
    DebugId, GridItem, GridLayout, Interaction, Layout, Overlay, Responsive, Scroll, Transform,
    Typography, Visual, list_marker::is_list_marker,
};

use super::{CssClassNaming, ResolvedNodeStyle, StyleSheetCache, WebTableRegistry};
use crate::css::class_tokens::inline_flags;

const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 256 * 1024;
const MAX_KEY_BYTES: usize = 4096;

/// The per-element result after the sheet has consumed all rule payloads.
#[derive(Debug)]
pub struct AppliedStyle {
    /// Complete space-separated class attribute.
    pub classes: String,
    /// Declarations that could not be admitted into the sheet.
    pub inline_fallback: String,
    /// Whether the base compositor declarations participate in the stylesheet cascade.
    pub compositor_in_stylesheet: bool,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct Key {
    active: u128,
    tables: u128,
    inline: (bool, bool),
    marker: bool,
    inherited_from: Option<NodeId>,
    colors: Option<SemanticColorBindings>,
    bytes: Vec<u8>,
}

impl Key {
    // All variable-length strings are length delimited. Never grow the scratch buffer to
    // accommodate an arbitrary application class list.
    fn push_str(&mut self, value: &str) -> bool {
        if value.len().saturating_add(4) > MAX_KEY_BYTES - self.bytes.len() {
            return false;
        }
        self.bytes
            .extend_from_slice(&(value.len() as u32).to_le_bytes());
        self.bytes.extend_from_slice(value.as_bytes());
        true
    }

    fn prepare(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &WebTableRegistry,
        active: u128,
        layered: bool,
    ) -> bool {
        let Some(node) = store.get(id) else {
            return false;
        };
        let Some(providers) = systems.style_rows(active, layered) else {
            return false;
        };
        let core = Layout::slot().bit()
            | GridLayout::slot().bit()
            | GridItem::slot().bit()
            | Visual::slot().bit()
            | Typography::slot().bit()
            | Transform::slot().bit()
            | Scroll::slot().bit()
            | Interaction::slot().bit()
            | Responsive::slot().bit()
            | Overlay::slot().bit();
        self.active = active;
        self.tables = node.tables().raw() & (core | providers);
        self.inline = inline_flags(store, id);
        self.marker = is_list_marker(store, id);
        self.colors = store
            .tokens()
            .has_any_palette()
            .then(|| store.semantic_color_bindings(id))
            .flatten();
        // These declarations consult ancestors. Ordinary text with only font/color set
        // should share its classes across different row containers.
        self.inherited_from = node
            .try_row::<Typography>()
            .filter(|t| {
                t.is_vertical_align_explicit()
                    || t.is_text_overflow_explicit()
                    || t.is_text_overflow_token_explicit()
                    || t.is_max_lines_explicit()
                    || t.is_list_style_type_explicit()
                    || t.is_list_marker_explicit()
            })
            .and_then(|_| node.parent());
        self.bytes.clear();
        // The presence mask determines the exact sequence and width of all attached rows.
        for slot in TableSet(self.tables).iter_slots() {
            let Some(words) = node.words(slot) else {
                return false;
            };
            let bytes = words_as_le_bytes(words);
            if bytes.len() > MAX_KEY_BYTES - self.bytes.len() {
                return false;
            }
            self.bytes.extend_from_slice(bytes);
        }
        // Only the DOM ID can supply an implicit anchor. Ignore debug labels and test IDs.
        if !self.push_str(node.try_row::<DebugId>().map_or("", |d| d.id())) {
            return false;
        }
        let mut fits = true;
        systems.for_each_in_mask(active & systems.class_tokens_mask(), |system| {
            fits = fits && self.push_str(system.class_tokens(store, id));
        });
        fits
    }
}

pub(super) struct Memo {
    snapshot: Option<(u64, u64, u64, CssClassNaming)>,
    scratch: Key,
    entries: SlabLru<Rc<Key>, Rc<AppliedStyle>, FastBuildHasher>,
}

impl Default for Memo {
    fn default() -> Self {
        Self {
            snapshot: None,
            scratch: Key::default(),
            entries: SlabLru::with_initial_capacity_and_hasher(
                MAX_ENTRIES,
                MAX_BYTES,
                0,
                FastBuildHasher,
            ),
        }
    }
}

impl Memo {
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
}

impl StyleSheetCache {
    pub(super) fn resolve_cached(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &WebTableRegistry,
        active: u128,
        layered: bool,
        allow_new: bool,
    ) -> Rc<AppliedStyle> {
        // Rejected rules depend on what has since been registered by other nodes.
        // Never memoize a budget decision or reuse a plugin's previously admitted suffix.
        let cacheable = allow_new
            && id != NodeId::ROOT
            && self
                .memo
                .scratch
                .prepare(store, id, systems, active, layered);
        if cacheable {
            let snapshot = (
                store.instance_id(),
                store.commit_epoch(),
                systems.revision(),
                self.class_naming,
            );
            if self.memo.snapshot != Some(snapshot) {
                self.memo.clear();
                self.memo.snapshot = Some(snapshot);
            }
            if let Some(hit) = self.memo.entries.get_mut(&self.memo.scratch) {
                return Rc::clone(hit);
            }
        }
        let mut resolved = super::resolve_store_node_style_scoped_with_active(
            store,
            id,
            systems,
            active,
            allow_new,
            self.id_scope.as_deref(),
            self.class_naming,
            |cls| self.knows_structural(cls),
        );
        // Inline declarations outrank every `@layer`, so nodes with state / responsive rules or
        // any rule meant to override the structural one (plugin `@supports` / `@starting-style`
        // doubled-class rules, conditional and state tiers) always keep their structural class.
        let overridable = layered
            || !resolved.class_rules.is_empty()
            || !resolved.media_rules.is_empty()
            || !resolved.style_rules.is_empty();
        let admitted = match (&mut self.shared_admission, &resolved.structural_rule) {
            (Some(shared), Some((cls, _)))
                if !overridable && !self.structural_known.contains(cls.as_str()) =>
            {
                shared.admit(store, id, nativeview_abi::xxh64(cls.as_bytes(), 0))
            }
            _ => true,
        };
        if !admitted {
            resolved.demote_structural_rule();
        }
        self.register(&mut resolved);
        let ResolvedNodeStyle {
            classes,
            inline_fallback,
            compositor_in_stylesheet,
            ..
        } = resolved;
        let style = Rc::new(AppliedStyle {
            classes,
            inline_fallback,
            compositor_in_stylesheet,
        });
        // A demoted result must not be memoized: the next node with identical rows has to reach
        // admission to share (and thereby admit) the class.
        if cacheable && admitted {
            let bytes = self.memo.scratch.bytes.len()
                + style.classes.capacity()
                + style.inline_fallback.capacity();
            self.memo
                .entries
                .insert(Rc::new(self.memo.scratch.clone()), Rc::clone(&style), bytes);
        }
        style
    }
}
