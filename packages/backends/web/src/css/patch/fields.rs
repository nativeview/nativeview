//! One table of a patch over the row of the node it applies to.

use core::marker::PhantomData;

use nativeview_store::{
    prop_written, FlatResource, NodeId, NodeStore, NvTable, Prop, ResProp, ResourceId, ScalarField, Word,
};

/// The patched words of `T` and which bits the patch wrote, over the row of the node (`None` if
/// the node is not known or has no row).
pub(crate) struct Patched<'a, T> {
    words: &'a [Word],
    mask: &'a [u32],
    base: Option<&'a [Word]>,
    _table: PhantomData<T>,
}

impl<'a, T: NvTable> Patched<'a, T> {
    pub(crate) fn new(words: &'a [Word], mask: &'a [u32], base: Option<&'a [Word]>) -> Self {
        Self { words, mask, base, _table: PhantomData }
    }

    pub(crate) fn over(
        words: &'a [Word],
        mask: &'a [u32],
        store: Option<&'a NodeStore>,
        node: Option<NodeId>,
    ) -> Self {
        Self::new(words, mask, store.zip(node).and_then(|(s, id)| s.words(id, T::slot())))
    }

    /// The value the patch sets.
    #[inline]
    pub(crate) fn written<V: ScalarField>(&self, prop: Prop<T, V>) -> Option<V> {
        prop_written(self.mask, prop).then(|| prop.get(self.words))
    }

    /// The value the node has itself.
    #[inline]
    pub(crate) fn base<V: ScalarField>(&self, prop: Prop<T, V>) -> Option<V> {
        self.base.map(|words| prop.get(words))
    }

    /// The value while the patch applies: its own, the node's, or the default.
    #[inline]
    pub(crate) fn effective<V: ScalarField>(&self, prop: Prop<T, V>) -> V {
        let words = if prop_written(self.mask, prop) { self.words } else { self.base.unwrap_or(self.words) };
        prop.get(words)
    }

    /// The resource the node has itself.
    #[inline]
    pub(crate) fn base_res<R: FlatResource>(&self, prop: ResProp<T, R>) -> Option<ResourceId> {
        self.base.map(|words| prop.get(words)).filter(|id| !id.is_none())
    }

    /// The value a node sets itself on an inherited table (`None` if it inherits it).
    #[inline]
    pub(crate) fn base_explicit<V: ScalarField>(&self, prop: Prop<T, V>) -> Option<V> {
        self.base.filter(|words| words[0] & prop.explicit_mask() != 0).map(|words| prop.get(words))
    }
}
