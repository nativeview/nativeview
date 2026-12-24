//! Store-native semantic color token palette ([`TokenTable`]) and compact per-node semantic color
//! bindings ([`SemanticColorSlot`], [`SemanticColorBindings`]).
//!
//! Stores root (`:root`) and nested [`TokenPalette`] slabs directly inside [`crate::NodeStore`]
//! with zero extra per-node words on core tables (`Visual`, `Typography`, `Interaction`, `NodeRow`).
//! Updating a palette mutates one `[ColorRgba; SEMANTIC_COLOR_COUNT]` slab in O(1) with zero heap
//! allocations and marks [`crate::ChangeSet::tokens_changed`] so Skia, Headless, native hosts, and
//! Web CSS (`:root` / `[data-nv-theme]`) repaint immediately without per-node reconciliation.

#[cfg(feature = "devtools")]
mod bound;
mod properties;
mod slot;

pub use properties::{
    sanitize_css_property_initial, sanitize_css_property_name, CssPropertyRecord,
    MAX_CSS_PROPERTY_INITIAL_LEN, MAX_CSS_PROPERTY_NAME_LEN,
};
pub use slot::{
    sanitize_theme_attr_id, SemanticColorBindings, SemanticColorSlot, TokenPaletteId,
    MAX_THEME_ATTR_ID_LEN, SEMANTIC_COLOR_COUNT,
};

use nativeview_abi::ColorRgba;

use crate::id::NodeId;
use crate::slot_table::NodeSlotTable;
use crate::store::NodeStore;
use crate::tx::{touch, TxCore};
use nativeview_abi::table::effect;

/// One semantic color palette stored in [`TokenTable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenPalette {
    /// Stable palette identifier (`TokenPaletteId::ROOT` or `1..`).
    pub id: TokenPaletteId,
    /// Optional parent palette (used to emit minimal diff-only `[data-nv-theme]` CSS overrides).
    pub parent: Option<TokenPaletteId>,
    /// Monotonic revision bumped whenever [`Self::colors`] changes.
    pub epoch: u64,
    /// Dense 45-entry semantic color table.
    pub colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    /// Sanitized ASCII `[A-Za-z0-9_-]` value emitted in `data-nv-theme="<attr_id>"` for nested
    /// scopes (empty for [`TokenPaletteId::ROOT`]).
    pub attr_id: String,
    /// `false` once released by scope disposal so slot lookups skip dead palettes.
    pub live: bool,
}

/// Store-native semantic token palette slab and sparse per-node bindings owned by
/// [`crate::NodeStore`].
#[derive(Debug, Default)]
pub struct TokenTable {
    root_palette: Option<TokenPalette>,
    scoped_palettes: Vec<TokenPalette>,
    node_scopes: NodeSlotTable<TokenPaletteId>,
    scoped_node_count: usize,
    bindings: NodeSlotTable<SemanticColorBindings>,
    bindings_dirty: Vec<NodeId>,
    css_properties: Vec<CssPropertyRecord>,
    epoch: u64,
    scope_epoch: u64,
    dirty: bool,
}

impl TokenTable {
    /// Returns the monotonic revision epoch of this token table (bumped on any palette mutation).
    #[inline]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Returns the monotonic epoch bumped whenever any node's scoped palette anchor changes.
    #[inline]
    pub const fn scope_epoch(&self) -> u64 {
        self.scope_epoch
    }

    /// Returns `true` when at least one root or live scoped palette is registered.
    #[inline]
    pub fn has_any_palette(&self) -> bool {
        self.root_palette.is_some() || self.scoped_palettes.iter().any(|p| p.live)
    }

    /// Returns `true` when any nested scoped theme anchor node is currently bound.
    #[inline]
    pub const fn has_scoped_nodes(&self) -> bool {
        self.scoped_node_count > 0
    }

    /// Returns the root (`:root`) palette, if set.
    #[inline]
    pub fn root_palette(&self) -> Option<&TokenPalette> {
        self.root_palette.as_ref()
    }

    /// Iterates over all live nested scoped palettes in stable registration order.
    #[inline]
    pub fn scoped_palettes(&self) -> impl Iterator<Item = &TokenPalette> {
        self.scoped_palettes.iter().filter(|p| p.live)
    }

    /// Raw slice of all allocated scoped palette slots (including dead tombstones for wire delta
    /// sync).
    #[inline]
    pub(crate) fn scoped_palettes_raw(&self) -> &[TokenPalette] {
        &self.scoped_palettes
    }

    /// Iterates all `(NodeId, TokenPaletteId)` scoped anchor bindings in packed slab order.
    #[inline]
    pub fn iter_node_scopes(&self) -> impl Iterator<Item = (NodeId, TokenPaletteId)> + '_ {
        self.node_scopes.iter().map(|(id, &pid)| (id, pid))
    }

    /// Looks up a palette by [`TokenPaletteId`].
    #[inline]
    pub fn palette(&self, id: TokenPaletteId) -> Option<&TokenPalette> {
        if id.is_root() {
            self.root_palette.as_ref()
        } else {
            self.scoped_palettes
                .get((id.0 - 1) as usize)
                .filter(|p| p.live)
        }
    }

    /// Returns the scoped palette directly attached to `node` (for `data-nv-theme` emission).
    #[inline]
    pub fn node_scoped_palette(&self, node: NodeId) -> Option<&TokenPalette> {
        if self.scoped_node_count == 0 {
            return None;
        }
        let &pid = self.node_scopes.get(node)?;
        if pid.is_root() {
            return None;
        }
        self.palette(pid)
    }

    /// Returns the sanitized `data-nv-theme` attribute value for `node`, if it anchors a nested
    /// scoped theme.
    #[inline]
    pub fn node_theme_attr(&self, node: NodeId) -> Option<&str> {
        self.node_scoped_palette(node)
            .map(|p| p.attr_id.as_str())
            .filter(|s| !s.is_empty())
    }

    /// Returns the semantic color bindings attached to `node`, if any.
    #[inline]
    pub fn bindings(&self, node: NodeId) -> Option<SemanticColorBindings> {
        self.bindings.get(node).copied().filter(|b| !b.is_empty())
    }

    /// Returns `true` when at least one node carries semantic color bindings.
    #[inline]
    pub fn has_bindings(&self) -> bool {
        !self.bindings.is_empty()
    }

    /// Iterates all `(NodeId, SemanticColorBindings)` entries in packed slab order with zero
    /// allocations.
    #[inline]
    pub fn iter_bindings(&self) -> impl Iterator<Item = (NodeId, SemanticColorBindings)> + '_ {
        self.bindings.iter().map(|(id, &b)| (id, b))
    }

    /// Sets or replaces the root (`:root`) semantic color palette in O(1).
    pub(crate) fn set_root_palette(
        &mut self,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> TokenPaletteId {
        crate::TOKEN_PALETTE_WITNESS.mark();
        if let Some(ref mut existing) = self.root_palette {
            if existing.colors != colors {
                existing.colors = colors;
                self.epoch = self.epoch.wrapping_add(1).max(1);
                existing.epoch = self.epoch;
                self.dirty = true;
            }
        } else {
            self.epoch = self.epoch.wrapping_add(1).max(1);
            self.root_palette = Some(TokenPalette {
                id: TokenPaletteId::ROOT,
                parent: None,
                epoch: self.epoch,
                colors,
                attr_id: String::new(),
                live: true,
            });
            self.dirty = true;
        }
        TokenPaletteId::ROOT
    }

    /// Allocates a new nested scoped palette with a sanitized `data-nv-theme` attribute ID,
    /// reusing the first disposed (`!live`) slot in place so mount/unmount churn keeps IDs bounded.
    pub(crate) fn alloc_scoped_palette(
        &mut self,
        parent: Option<TokenPaletteId>,
        attr_id: Option<&str>,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> TokenPaletteId {
        crate::TOKEN_PALETTE_WITNESS.mark();
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.dirty = true;
        if let Some((slot_idx, slot)) = self
            .scoped_palettes
            .iter_mut()
            .enumerate()
            .find(|(_, p)| !p.live)
        {
            let num = (slot_idx as u32).saturating_add(1);
            let id = TokenPaletteId(num);
            let sanitized = attr_id
                .and_then(sanitize_theme_attr_id)
                .unwrap_or_else(|| format!("t{num}"));
            slot.id = id;
            slot.parent = parent;
            slot.epoch = self.epoch;
            slot.colors = colors;
            slot.attr_id = sanitized;
            slot.live = true;
            return id;
        }
        let next_num = (self.scoped_palettes.len() as u32).saturating_add(1);
        let id = TokenPaletteId(next_num);
        let sanitized = attr_id
            .and_then(sanitize_theme_attr_id)
            .unwrap_or_else(|| format!("t{next_num}"));
        self.scoped_palettes.push(TokenPalette {
            id,
            parent,
            epoch: self.epoch,
            colors,
            attr_id: sanitized,
            live: true,
        });
        id
    }

    /// Updates an existing root or scoped palette in-place in O(1) with zero heap allocations.
    /// Returns `true` if any color actually changed.
    pub(crate) fn update_palette(
        &mut self,
        id: TokenPaletteId,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> bool {
        let target = if id.is_root() {
            self.root_palette.as_mut()
        } else {
            self.scoped_palettes
                .get_mut((id.0 - 1) as usize)
                .filter(|p| p.live)
        };
        let Some(palette) = target else {
            return false;
        };
        if palette.colors == colors {
            return false;
        }
        palette.colors = colors;
        self.epoch = self.epoch.wrapping_add(1).max(1);
        palette.epoch = self.epoch;
        self.dirty = true;
        true
    }

    /// Marks a nested scoped palette dead on scope disposal.
    pub(crate) fn remove_palette(&mut self, id: TokenPaletteId) {
        if id.is_root() {
            return;
        }
        if let Some(p) = self.scoped_palettes.get_mut((id.0 - 1) as usize)
            && p.live
        {
            p.live = false;
            self.epoch = self.epoch.wrapping_add(1).max(1);
            p.epoch = self.epoch;
            self.dirty = true;
        }
    }

    /// Attaches scoped palette `id` to anchor `node`.
    pub(crate) fn bind_node_palette(&mut self, node: NodeId, id: TokenPaletteId) {
        if id.is_root() {
            self.unbind_node_palette(node);
            return;
        }
        let prev = self.node_scopes.insert(node, id);
        if prev.is_none() {
            self.scoped_node_count += 1;
        }
        if prev != Some(id) {
            self.scope_epoch = self.scope_epoch.wrapping_add(1).max(1);
            self.dirty = true;
        }
    }

    /// Detaches any scoped palette binding from `node`.
    pub(crate) fn unbind_node_palette(&mut self, node: NodeId) {
        if self.node_scopes.remove(node).is_some() {
            self.scoped_node_count = self.scoped_node_count.saturating_sub(1);
            self.scope_epoch = self.scope_epoch.wrapping_add(1).max(1);
            self.dirty = true;
        }
    }

    /// Sets or clears `node`'s semantic color bindings.
    pub(crate) fn set_bindings(&mut self, node: NodeId, bindings: SemanticColorBindings) -> bool {
        let changed = if bindings.is_empty() {
            self.bindings.remove(node).is_some()
        } else {
            let prev = self.bindings.insert(node, bindings);
            prev != Some(bindings)
        };
        if changed {
            self.bindings_dirty.push(node);
        }
        changed
    }

    /// Drains per-frame dirty semantic-binding node IDs into `out` (retaining only live nodes).
    pub(crate) fn drain_dirty_bindings(
        &mut self,
        is_live: impl Fn(NodeId) -> bool,
        out: &mut Vec<NodeId>,
    ) {
        for id in self.bindings_dirty.drain(..) {
            if is_live(id) {
                out.push(id);
            }
        }
    }

    /// Mirrors an exact sender-assigned palette slot onto a wire replica store.
    pub(crate) fn sync_palette_replica(
        &mut self,
        id: TokenPaletteId,
        parent: Option<TokenPaletteId>,
        colors: Option<[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        attr_id: String,
        live: bool,
    ) {
        crate::TOKEN_PALETTE_WITNESS.mark();
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.dirty = true;
        if id.is_root() {
            if live {
                if let Some(colors) = colors {
                    self.root_palette = Some(TokenPalette {
                        id: TokenPaletteId::ROOT,
                        parent: None,
                        epoch: self.epoch,
                        colors,
                        attr_id: String::new(),
                        live: true,
                    });
                }
            } else {
                self.root_palette = None;
            }
            return;
        }
        let slot = (id.0 - 1) as usize;
        while self.scoped_palettes.len() <= slot {
            let gap_id = TokenPaletteId((self.scoped_palettes.len() as u32) + 1);
            self.scoped_palettes.push(TokenPalette {
                id: gap_id,
                parent: None,
                epoch: 0,
                colors: [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT],
                attr_id: String::new(),
                live: false,
            });
        }
        let entry = &mut self.scoped_palettes[slot];
        entry.id = id;
        entry.parent = parent;
        entry.epoch = self.epoch;
        entry.live = live;
        if live {
            if let Some(colors) = colors {
                entry.colors = colors;
            }
            entry.attr_id = attr_id;
        } else {
            entry.attr_id.clear();
        }
    }

    /// Replaces all node -> scoped-palette bindings on a wire replica store in O(M + N), invoking
    /// `on_changed` once for every added, updated, or removed anchor node.
    pub(crate) fn replace_node_scopes_replica(
        &mut self,
        next: &[(NodeId, TokenPaletteId)],
        mut on_changed: impl FnMut(NodeId),
    ) {
        let prev = core::mem::take(&mut self.node_scopes);
        self.scoped_node_count = 0;
        for &(nid, pid) in next {
            if !pid.is_root() {
                if self.node_scopes.insert(nid, pid).is_none() {
                    self.scoped_node_count += 1;
                }
                if prev.get(nid).copied() != Some(pid) {
                    on_changed(nid);
                }
            }
        }
        for (old_id, _old_pid) in prev.iter() {
            if self.node_scopes.get(old_id).is_none() {
                on_changed(old_id);
            }
        }
        self.scope_epoch = self.scope_epoch.wrapping_add(1).max(1);
        self.dirty = true;
    }

    /// Removes all token metadata associated with a freed `node`.
    pub(crate) fn remove_node(&mut self, node: NodeId) {
        if self.scoped_node_count > 0 && self.node_scopes.remove(node).is_some() {
            self.scoped_node_count = self.scoped_node_count.saturating_sub(1);
            self.scope_epoch = self.scope_epoch.wrapping_add(1).max(1);
            self.dirty = true;
        }
        let _ = self.bindings.remove(node);
    }

    /// Takes and resets the per-frame dirty flag for [`crate::ChangeSet::tokens_changed`].
    #[inline]
    pub(crate) fn take_dirty(&mut self) -> bool {
        let was = self.dirty;
        self.dirty = false;
        was
    }
}

impl NodeStore {
    /// Read-only view of the store-native semantic color [`TokenTable`].
    #[inline]
    pub fn tokens(&self) -> &TokenTable {
        &self.tokens
    }

    /// Returns the semantic color bindings attached to `node`, if any.
    #[inline]
    pub fn semantic_color_bindings(&self, node: NodeId) -> Option<SemanticColorBindings> {
        self.tokens.bindings(node)
    }

    /// Resolves the active [`TokenPalette`] for `node`, inheriting from the nearest ancestor
    /// scoped theme or falling back to the root (`:root`) palette in O(1) when no nested scopes
    /// are mounted. Zero heap allocations.
    #[inline]
    pub fn resolve_node_palette(&self, node: NodeId) -> Option<&TokenPalette> {
        if !self.tokens.has_scoped_nodes() {
            return self.tokens.root_palette();
        }
        let mut cur = Some(node);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let Some(n) = cur else {
                break;
            };
            if let Some(p) = self.tokens.node_scoped_palette(n) {
                return Some(p);
            }
            cur = self.parent(n).filter(|&p| p != n);
        }
        self.tokens.root_palette()
    }

    /// Resolves `slot` against `node`'s nearest active [`TokenPalette`] with zero heap allocations.
    #[inline]
    pub fn resolve_semantic_color(
        &self,
        node: NodeId,
        slot: SemanticColorSlot,
    ) -> Option<ColorRgba> {
        if slot.is_none() {
            return None;
        }
        let palette = self.resolve_node_palette(node)?;
        slot.resolve(&palette.colors)
    }
}

impl TxCore<'_> {
    /// Sets or updates the root (`:root`) semantic color palette in O(1) (0 heap allocations once
    /// initialized). Marks [`crate::ChangeSet::tokens_changed`] when any color changes.
    #[inline]
    pub fn set_root_token_palette(
        &mut self,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> TokenPaletteId {
        self.store.tokens.set_root_palette(colors)
    }

    /// Allocates a nested scoped semantic color palette (`[data-nv-theme="..."]`) with an optional
    /// parent palette (for diff-only Web CSS emission) and optional sanitized attribute identifier.
    #[inline]
    pub fn alloc_scoped_token_palette(
        &mut self,
        parent: Option<TokenPaletteId>,
        attr_id: Option<&str>,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> TokenPaletteId {
        self.store.tokens.alloc_scoped_palette(parent, attr_id, colors)
    }

    /// Updates an existing root or scoped palette in-place in O(1) with zero heap allocations.
    /// Returns `true` when at least one semantic color changed.
    #[inline]
    pub fn update_token_palette(
        &mut self,
        id: TokenPaletteId,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> bool {
        self.store.tokens.update_palette(id, colors)
    }

    /// Releases a nested scoped palette on scope disposal.
    #[inline]
    pub fn remove_token_palette(&mut self, id: TokenPaletteId) {
        self.store.tokens.remove_palette(id);
    }

    /// Attaches scoped palette `id` to anchor `node` (stamps `data-nv-theme` on Web and scopes
    /// descendant semantic color resolution on Skia/Headless/Native).
    #[inline]
    pub fn bind_node_token_palette(&mut self, node: NodeId, id: TokenPaletteId) {
        if !self.store.is_live(node) {
            return;
        }
        self.store.tokens.bind_node_palette(node, id);
        let idx = node.node_index();
        let NodeStore { nodes, touched, .. } = &mut *self.store;
        touch(&mut nodes[idx], touched, idx, effect::PAINT);
    }

    /// Detaches any scoped palette from `node`.
    #[inline]
    pub fn unbind_node_token_palette(&mut self, node: NodeId) {
        if !self.store.is_live(node) {
            return;
        }
        self.store.tokens.unbind_node_palette(node);
        let idx = node.node_index();
        let NodeStore { nodes, touched, .. } = &mut *self.store;
        touch(&mut nodes[idx], touched, idx, effect::PAINT);
    }

    /// Records or clears per-node [`SemanticColorBindings`] (`bg` / `text_color` / `border_color`
    /// / `outline_color`) in `NodeStore::tokens`.
    #[inline]
    pub fn set_semantic_colors(&mut self, node: NodeId, bindings: SemanticColorBindings) {
        if !self.store.is_live(node) {
            return;
        }
        if self.store.tokens.set_bindings(node, bindings) {
            let idx = node.node_index();
            let NodeStore { nodes, touched, .. } = &mut *self.store;
            touch(&mut nodes[idx], touched, idx, effect::PAINT);
        }
    }

    /// Clears all semantic color bindings from `node`.
    #[inline]
    pub fn clear_semantic_colors(&mut self, node: NodeId) {
        self.set_semantic_colors(node, SemanticColorBindings::EMPTY);
    }

    /// Mirrors an exact sender-assigned palette slot onto a wire replica store.
    pub(crate) fn sync_token_palette_replica(
        &mut self,
        id: TokenPaletteId,
        parent: Option<TokenPaletteId>,
        colors: Option<[ColorRgba; SEMANTIC_COLOR_COUNT]>,
        attr_id: String,
        live: bool,
    ) {
        self.store
            .tokens
            .sync_palette_replica(id, parent, colors, attr_id, live);
    }

    /// Replaces all node -> scoped-palette anchor bindings on a wire replica store.
    pub(crate) fn replace_node_token_scopes_replica(&mut self, next: &[(NodeId, TokenPaletteId)]) {
        let NodeStore {
            tokens,
            nodes,
            touched,
            ..
        } = &mut *self.store;
        tokens.replace_node_scopes_replica(next, |id| {
            let idx = id.node_index();
            if let Some(row) = nodes.get_mut(idx)
                && (row.flags & crate::store::LIVE) != 0
                && row.generation == id.generation()
            {
                touch(row, touched, idx, effect::PAINT);
            }
        });
    }
}
