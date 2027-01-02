//! Reuse a resolved class list within one store snapshot. Row words contain store-local
//! string spans and resource handles, so neither the store identity nor the epoch is optional.

use std::rc::Rc;

#[cfg(feature = "ssr")]
use nativeview_abi::hash::HashMap;
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{
    NodeId, NodeStore, NvTable, SemanticColorBindings, TableSet, words_as_le_bytes,
};
use nativeview_tables::interaction::conditional_patches;
use nativeview_tables::tables::{
    DebugId, GridItem, GridLayout, Interaction, Layout, Overlay, Responsive, Scroll, TextContent,
    Transform, Typography, Visual, list_marker::is_list_marker,
};

use super::{CssClassNaming, ResolvedNodeStyle, StyleSheetCache, WebTableRegistry};
use crate::css::class_tokens::inline_flags;
use crate::css::stacked;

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
    churn_hash: Option<u64>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash)]
struct Key {
    active: u128,
    tables: u128,
    inline: (bool, bool),
    marker: bool,
    inherited_from: Option<NodeId>,
    /// A rule ends a line clamp, which gives text and a box a different `display`.
    unclamped_text: bool,
    colors: Option<SemanticColorBindings>,
    bytes: Vec<u8>,
}

/// What the rules of a node read besides its own rows.
#[derive(Default)]
struct RuleInputs {
    reads_ancestors: bool,
    ends_clamp: bool,
}

impl RuleInputs {
    fn of(store: &NodeStore, id: NodeId) -> Self {
        let mut out = Self::default();
        for patch in conditional_patches(store, id).filter(|p| p.has_table::<Typography>()) {
            let lines = patch.get_prop(Typography::MAX_LINES);
            out.ends_clamp |= lines == Some(None);
            out.reads_ancestors |= lines.is_some()
                || patch.get_prop(Typography::TEXT_OVERFLOW).is_some()
                || patch.get_res_id(Typography::TEXT_OVERFLOW_TOKEN).is_some()
                || patch.get_prop(Typography::VERTICAL_ALIGN).is_some();
        }
        out
    }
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
        // Each of them has a name of its own in its rules.
        if nativeview_tables::usage::anchor_used() && (stacked::is_stacked(store, id) || stacked::holds_stack(store, id)) {
            return false;
        }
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
        let rules = RuleInputs::of(store, id);
        self.unclamped_text = rules.ends_clamp && store.has::<TextContent>(id);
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
            .map(|_| ())
            .or(rules.reads_ancestors.then_some(()))
            .and_then(|()| node.parent());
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

/// What the nodes of one store snapshot resolve to, computed once per distinct style.
///
/// Use a new one for every store and after every commit (see the module docs).
#[cfg(feature = "ssr")]
pub(crate) struct SnapshotMemo<T> {
    scratch: Key,
    entries: HashMap<Key, Rc<T>>,
}

#[cfg(feature = "ssr")]
impl<T> SnapshotMemo<T> {
    pub(crate) fn new() -> Self {
        Self { scratch: Key::default(), entries: HashMap::default() }
    }

    /// `resolve` of `id`, or of an earlier node with the same style.
    pub(crate) fn resolve(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        systems: &WebTableRegistry,
        resolve: impl FnOnce() -> T,
    ) -> Rc<T> {
        let active = systems.active_mask(store, id);
        let layered = store.has::<Responsive>(id);
        if id == NodeId::ROOT || !self.scratch.prepare(store, id, systems, active, layered) {
            return Rc::new(resolve());
        }
        if let Some(hit) = self.entries.get(&self.scratch) {
            return Rc::clone(hit);
        }
        let resolved = Rc::new(resolve());
        self.entries.insert(self.scratch.clone(), Rc::clone(&resolved));
        resolved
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
            match (self.live, self.ssr_seeded) {
                (false, _) => super::resolve::GeometryPlacement::Class,
                (true, false) => super::resolve::GeometryPlacement::Inline,
                (true, true) => super::resolve::GeometryPlacement::InlineUnlessKnown,
            },
            |cls| self.knows_structural(cls),
        );
        let churn_hash = if layered {
            None
        } else if let Some((cls, _)) = &resolved.structural_rule {
            Some(nativeview_abi::xxh64(cls.as_bytes(), 0))
        } else {
            (!resolved.inline_fallback.is_empty())
                .then(|| nativeview_abi::xxh64(resolved.inline_fallback.as_bytes(), 1))
        };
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
            churn_hash,
        });
        if cacheable {
            let bytes = self.memo.scratch.bytes.len()
                + style.classes.capacity()
                + style.inline_fallback.capacity();
            self.memo
                .entries
                .insert(Rc::new(self.memo.scratch.clone()), Rc::clone(&style), bytes);
        }
        style
    }

    pub(super) fn record_churn(&mut self, store: &NodeStore, id: NodeId, style: &AppliedStyle) {
        let Some(hash) = style.churn_hash else { return };
        let idx = id.index();
        if store.capacity() > self.node_style_churn.len() {
            // Reserve once on the miss, so the first hit on a new sibling never grows this table.
            self.node_style_churn
                .resize(store.capacity(), super::NodeStyleChurn::default());
        }
        let Some(entry) = self.node_style_churn.get_mut(idx) else {
            return;
        };
        if entry.raw_id != id.raw() {
            *entry = super::NodeStyleChurn {
                raw_id: id.raw(),
                last_hash: hash,
                changes: 0,
            };
        } else if entry.last_hash != hash {
            entry.last_hash = hash;
            entry.changes = entry.changes.saturating_add(1);
        }
    }
}
