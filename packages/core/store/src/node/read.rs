//! Zero-cost validated read handle ([`NodeRef`]) to a live node in [`NodeStore`].

use nativeview_abi::table::Word;

use crate::id::{NodeId, NodeIndex, ResourceId, TableSet};
use crate::resource::FlatResource;
use crate::row::RowRef;
use crate::span_pool::{StrArena, StrSpan};
use crate::store::{NodeRow, NodeStore};
use crate::table::{NvTable, TableSlot};

/// Zero-cost validated read handle to a live node (`Copy`, 2 registers: `&NodeStore` + `NodeIndex`).
///
/// Created via [`NodeStore::get`], which validates bounds, `LIVE`, and generation once; every
/// subsequent read on the handle skips repeated liveness/generation checks.
#[derive(Clone, Copy)]
pub struct NodeRef<'a> {
    store: &'a NodeStore,
    index: NodeIndex,
}

impl<'a> NodeRef<'a> {
    #[inline(always)]
    pub(crate) const fn new_unchecked(store: &'a NodeStore, index: NodeIndex) -> Self {
        Self { store, index }
    }

    /// Returns the raw 32-byte [`NodeRow`] header for this node.
    #[inline(always)]
    pub fn raw_row(self) -> &'a NodeRow {
        &self.store.nodes[self.index]
    }

    /// Returns the dense [`NodeIndex`] of this node.
    #[inline(always)]
    pub fn index(self) -> NodeIndex {
        self.index
    }

    /// Returns the generational [`NodeId`] of this node.
    #[inline(always)]
    pub fn id(self) -> NodeId {
        NodeId::from_index(self.index, self.raw_row().generation)
    }

    /// Returns the bitset of all table slots currently attached to this node.
    #[inline(always)]
    pub fn tables(self) -> TableSet {
        self.raw_row().tables
    }

    /// Returns the node's highest-priority realizing [`TableSlot`] (or [`TableSlot::NONE`]).
    #[inline(always)]
    pub fn primary_slot(self) -> TableSlot {
        self.raw_row().primary_slot
    }

    /// Returns `true` if this node participates in an inline formatting context.
    #[inline(always)]
    pub fn is_inline(self) -> bool {
        self.raw_row().is_inline()
    }

    /// Returns `true` if this node is live and reachable from [`NodeId::ROOT`].
    #[inline(always)]
    pub fn is_connected(self) -> bool {
        self.raw_row().is_connected()
    }

    /// Returns this node's parent [`NodeId`], or `None` for the root or detached nodes.
    #[inline(always)]
    pub fn parent(self) -> Option<NodeId> {
        let p = self.raw_row().parent;
        (!p.is_null()).then_some(p)
    }

    /// Returns this node's ordered child [`NodeId`] slice.
    #[inline(always)]
    pub fn children(self) -> &'a [NodeId] {
        self.store.children.get(self.raw_row().children)
    }

    /// Returns `true` if table `T` is attached to this node.
    #[inline(always)]
    pub fn has<T: NvTable>(self) -> bool {
        self.raw_row().tables.contains(T::slot())
    }

    /// Returns `true` if `slot` is attached to this node.
    #[inline(always)]
    pub fn has_slot(self, slot: TableSlot) -> bool {
        self.raw_row().tables.contains(slot)
    }

    /// Returns the raw row words for `slot`, or `None` if `slot` is not attached.
    #[inline(always)]
    pub fn words(self, slot: TableSlot) -> Option<&'a [Word]> {
        if !self.has_slot(slot) {
            return None;
        }
        let col = self.store.columns[slot.0 as usize].as_ref()?;
        Some(col.words(col.row_of(self.index)))
    }

    #[inline(always)]
    fn words_for<T: NvTable>(self) -> Option<&'a [Word]> {
        let slot = T::slot();
        let w = self.words(slot)?;
        debug_assert_eq!(
            self.store.columns[slot.0 as usize]
                .as_ref()
                .map(|c| c.desc.key()),
            Some(T::DESC.key),
            "table slot {} key mismatch for `{}`",
            slot.0,
            T::DESC.name
        );
        Some(w)
    }

    /// Returns a typed zero-copy reader for table `T`, or `None` if `T` is not attached.
    #[inline(always)]
    pub fn try_row<T: NvTable>(self) -> Option<T::Ref<'a>> {
        self.words_for::<T>()
            .map(|w| T::from_row_ref(RowRef::new(w, &self.store.text, T::DESC.str_words)))
    }

    /// Returns a typed zero-copy reader for table `T`, falling back to `T::DESC.defaults` if unattached.
    #[inline(always)]
    pub fn row<T: NvTable>(self) -> T::Ref<'a> {
        let w = self.words_for::<T>().unwrap_or(T::DESC.defaults);
        T::from_row_ref(RowRef::new(w, &self.store.text, T::DESC.str_words))
    }

    /// Checked UTF-8 lookup for a detached [`StrSpan`] (`None` if stale or invalid UTF-8).
    #[inline]
    pub fn try_str(self, span: StrSpan) -> Option<&'a str> {
        self.store.text.try_str(span)
    }

    /// Checked UTF-8 lookup for a detached [`StrSpan`] (returns `""` if stale).
    #[inline]
    pub fn str(self, span: StrSpan) -> &'a str {
        self.store.text.str(span)
    }

    /// Resolves a zero-copy typed view over flat resource `id`, if live and matching `R`.
    #[inline(always)]
    pub fn resource<R: FlatResource>(self, id: ResourceId) -> Option<R::View<'a>> {
        self.store.resources.get::<R>(id)
    }

    /// Zero-copy UTF-8 lookup for a [`crate::TextRes`] resource id (returns `""` if `NONE`/stale).
    #[inline(always)]
    pub fn text_res(self, id: ResourceId) -> &'a str {
        self.store.text_res(id)
    }

    #[inline(always)]
    pub(crate) fn text_arena(self) -> &'a StrArena {
        &self.store.text
    }
}
