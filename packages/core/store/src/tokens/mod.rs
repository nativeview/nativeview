//! Store-native semantic color token palette ([`TokenTable`]) and compact per-node semantic color
//! bindings ([`SemanticColorSlot`], [`SemanticColorBindings`]).
//!
//! Stores root (`:root`) and nested [`TokenPalette`] slabs directly inside [`crate::NodeStore`]
//! with zero extra per-node words on core tables (`Visual`, `Typography`, `Interaction`, `NodeRow`).
//! Updating a palette mutates one `[ColorRgba; SEMANTIC_COLOR_COUNT]` slab in O(1) with zero heap
//! allocations and marks [`crate::ChangeSet::tokens_changed`] so Skia, Headless, native hosts, and
//! Web CSS (`:root` / `[data-nv-theme]`) repaint immediately without per-node reconciliation.

mod properties;

pub use properties::{
    sanitize_css_property_initial, sanitize_css_property_name, CssPropertyRecord,
    MAX_CSS_PROPERTY_INITIAL_LEN, MAX_CSS_PROPERTY_NAME_LEN,
};

use nativeview_abi::ColorRgba;

use crate::id::NodeId;
use crate::slot_table::NodeSlotTable;
use crate::store::NodeStore;
use crate::tx::{touch, TxCore};
use nativeview_abi::table::effect;

/// Number of built-in semantic color roles (`nativeview_abi::SemanticColor::COUNT`).
pub use nativeview_abi::SEMANTIC_COLOR_COUNT;

/// Maximum byte length of a sanitized `data-nv-theme` identifier.
pub const MAX_THEME_ATTR_ID_LEN: usize = 64;

const SLOT_ROLE_MASK: u16 = 0x007F;
const SLOT_ALPHA_FLAG: u16 = 0x0080;
const SLOT_NONE_RAW: u16 = SLOT_ROLE_MASK;

/// Identifier for a semantic color palette stored in [`TokenTable`].
///
/// [`TokenPaletteId::ROOT`] (`0`) refers to the store's root (`:root`) palette; non-zero IDs
/// identify nested scoped palettes (`[data-nv-theme="..."]`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct TokenPaletteId(pub u32);

impl TokenPaletteId {
    /// Root palette identifier (`:root`).
    pub const ROOT: Self = Self(0);

    /// Returns `true` when this ID refers to the root palette.
    #[inline]
    pub const fn is_root(self) -> bool {
        self.0 == 0
    }

    /// Raw numeric identifier (`0` = root, `1..` = nested scopes).
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// Compact 2-byte semantic color slot binding (`Copy`, zero heap allocations).
///
/// Bit layout:
/// - bits `0..=6`: built-in semantic role index (`0..45`), or `0x7F` for [`Self::NONE`]
/// - bit `7`: `1` when an explicit alpha multiplier is encoded in bits `8..=15`
/// - bits `8..=15`: alpha multiplier `0..=255` (`(alpha * 255.0).round()`) when bit `7` is set
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SemanticColorSlot(u16);

impl Default for SemanticColorSlot {
    #[inline]
    fn default() -> Self {
        Self::NONE
    }
}

impl SemanticColorSlot {
    /// Unbound slot (falls back to concrete stored `Rgba`).
    pub const NONE: Self = Self(SLOT_NONE_RAW);

    /// Binds this slot to a built-in semantic color role index (`0..SEMANTIC_COLOR_COUNT`) at full
    /// role alpha. Out-of-range indices clamp to [`Self::NONE`].
    #[inline]
    pub const fn role(role_index: u8) -> Self {
        if (role_index as usize) < SEMANTIC_COLOR_COUNT {
            Self(role_index as u16)
        } else {
            Self::NONE
        }
    }

    /// Binds this slot to a built-in semantic color role with an explicit 8-bit alpha multiplier
    /// (`0..=255`; `255` encodes full alpha with `has_alpha == false`). `const`-evaluable for
    /// compile-time [`crate::ConstPatchBuf`] construction.
    #[inline]
    pub const fn role_alpha_u8(role_index: u8, alpha_u8: u8) -> Self {
        if (role_index as usize) >= SEMANTIC_COLOR_COUNT {
            return Self::NONE;
        }
        if alpha_u8 == 255 {
            Self(role_index as u16)
        } else {
            Self((role_index as u16) | SLOT_ALPHA_FLAG | ((alpha_u8 as u16) << 8))
        }
    }

    /// Binds this slot to a built-in semantic color role with a multiplicative alpha factor
    /// (`0.0..=1.0`). Factors `>= 1.0 - 1e-4` encode as full alpha (`has_alpha == false`).
    #[inline]
    pub fn role_alpha(role_index: u8, alpha: f32) -> Self {
        if (role_index as usize) >= SEMANTIC_COLOR_COUNT {
            return Self::NONE;
        }
        let a = if alpha.is_finite() { alpha.clamp(0.0, 1.0) } else { 0.0 };
        if a >= 1.0 - 1e-4 {
            Self(role_index as u16)
        } else {
            let a_u8 = (a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            Self::role_alpha_u8(role_index, a_u8)
        }
    }

    /// Raw 16-bit packed representation of this slot (for `WordOpKind::SemanticColor`).
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Reconstructs a [`SemanticColorSlot`] from its raw 16-bit encoding, returning `None` if the
    /// bits are non-canonical (invalid role index or non-zero alpha byte without `SLOT_ALPHA_FLAG`).
    #[inline(always)]
    pub const fn from_raw(raw: u16) -> Option<Self> {
        if raw == SLOT_NONE_RAW {
            return Some(Self::NONE);
        }
        Self::from_bound_raw(raw)
    }

    /// Reconstructs a bound (`is_some() == true`) [`SemanticColorSlot`] from its raw 16-bit
    /// encoding, rejecting [`Self::NONE`], out-of-range roles, and non-zero upper bytes when no
    /// alpha multiplier flag is set.
    #[inline(always)]
    pub const fn from_bound_raw(raw: u16) -> Option<Self> {
        let idx = (raw & SLOT_ROLE_MASK) as usize;
        if idx >= SEMANTIC_COLOR_COUNT {
            return None;
        }
        if (raw & SLOT_ALPHA_FLAG) == 0 && (raw >> 8) != 0 {
            return None;
        }
        Some(Self(raw))
    }

    /// Returns `true` when this slot is unbound.
    #[inline]
    pub const fn is_none(self) -> bool {
        (self.0 & SLOT_ROLE_MASK) as usize >= SEMANTIC_COLOR_COUNT
    }

    /// Returns `true` when this slot is bound to a valid semantic color role.
    #[inline]
    pub const fn is_some(self) -> bool {
        !self.is_none()
    }

    /// Returns the bound semantic color role index (`0..SEMANTIC_COLOR_COUNT`), if any.
    #[inline]
    pub const fn role_index(self) -> Option<u8> {
        let idx = (self.0 & SLOT_ROLE_MASK) as u8;
        if (idx as usize) < SEMANTIC_COLOR_COUNT {
            Some(idx)
        } else {
            None
        }
    }

    /// Returns the explicit alpha multiplier (`0..=255`) when an alpha modifier is attached.
    #[inline]
    pub const fn alpha_u8(self) -> Option<u8> {
        if self.is_some() && (self.0 & SLOT_ALPHA_FLAG) != 0 {
            Some((self.0 >> 8) as u8)
        } else {
            None
        }
    }

    /// Resolves this slot against `palette` with zero heap allocations.
    #[inline]
    pub const fn resolve(self, palette: &[ColorRgba; SEMANTIC_COLOR_COUNT]) -> Option<ColorRgba> {
        let idx = (self.0 & SLOT_ROLE_MASK) as usize;
        if idx >= SEMANTIC_COLOR_COUNT {
            return None;
        }
        let mut c = palette[idx];
        if (self.0 & SLOT_ALPHA_FLAG) != 0 {
            let a_scale = self.0 >> 8;
            c.a = ((c.a as u16 * a_scale + 127) / 255) as u8;
        }
        Some(c)
    }
}

/// Compact 8-byte per-node semantic color bindings (`Copy`, stored sparsely in [`TokenTable`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SemanticColorBindings {
    /// Semantic binding for `Visual::background`.
    pub background: SemanticColorSlot,
    /// Semantic binding for `Typography::color`.
    pub text_color: SemanticColorSlot,
    /// Semantic binding for `Visual::border_color`.
    pub border_color: SemanticColorSlot,
    /// Semantic binding for `Visual::outline_color`.
    pub outline_color: SemanticColorSlot,
}

impl SemanticColorBindings {
    /// Empty bindings (all four channels unbound).
    pub const EMPTY: Self = Self {
        background: SemanticColorSlot::NONE,
        text_color: SemanticColorSlot::NONE,
        border_color: SemanticColorSlot::NONE,
        outline_color: SemanticColorSlot::NONE,
    };

    /// Returns `true` when none of the four channels are bound to a semantic color role.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.background.is_none()
            && self.text_color.is_none()
            && self.border_color.is_none()
            && self.outline_color.is_none()
    }
}

/// Sanitizes an optional theme attribute identifier to strictly safe ASCII `[A-Za-z0-9_-]`
/// characters (clamped to [`MAX_THEME_ATTR_ID_LEN`]), preventing CSS selector or HTML attribute
/// injection in `data-nv-theme="..."`.
pub fn sanitize_theme_attr_id(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len().min(MAX_THEME_ATTR_ID_LEN));
    for b in raw.bytes() {
        if out.len() >= MAX_THEME_ATTR_ID_LEN {
            break;
        }
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' {
            out.push(b as char);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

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

    /// Allocates a new nested scoped palette with a sanitized `data-nv-theme` attribute ID.
    pub(crate) fn alloc_scoped_palette(
        &mut self,
        parent: Option<TokenPaletteId>,
        attr_id: Option<&str>,
        colors: [ColorRgba; SEMANTIC_COLOR_COUNT],
    ) -> TokenPaletteId {
        let next_num = (self.scoped_palettes.len() as u32).saturating_add(1);
        let id = TokenPaletteId(next_num);
        let sanitized = attr_id
            .and_then(sanitize_theme_attr_id)
            .unwrap_or_else(|| format!("t{next_num}"));
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.scoped_palettes.push(TokenPalette {
            id,
            parent,
            epoch: self.epoch,
            colors,
            attr_id: sanitized,
            live: true,
        });
        self.dirty = true;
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
        if bindings.is_empty() {
            return self.bindings.remove(node).is_some();
        }
        let prev = self.bindings.insert(node, bindings);
        prev != Some(bindings)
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
}
