use core::fmt::{self, Debug};
use core::iter::{FusedIterator, TrustedLen};

use super::BTreeMap;
use super::iter::{IntoIter, Iter, IterMut};
use crate::alloc::{AllocatorClone, Global};

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "rust1", since = "1.0.0")]
pub struct Keys<'a, K, V> {
    pub(super) inner: Iter<'a, K, V>,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V> Debug for Keys<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> Clone for Keys<'_, K, V> {
    fn clone(&self) -> Self {
        Keys { inner: self.inner.clone() }
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V> Default for Keys<'_, K, V> {
    fn default() -> Self {
        Keys { inner: Default::default() }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V> Iterator for Keys<'a, K, V> {
    type Item = &'a K;
    fn next(&mut self) -> Option<&'a K> { self.inner.next().map(|(k, _)| k) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
    fn last(mut self) -> Option<&'a K> { self.next_back() }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V> DoubleEndedIterator for Keys<'a, K, V> {
    fn next_back(&mut self) -> Option<&'a K> { self.inner.next_back().map(|(k, _)| k) }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> ExactSizeIterator for Keys<'_, K, V> {
    fn len(&self) -> usize { self.inner.len() }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for Keys<'_, K, V> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V> TrustedLen for Keys<'_, K, V> {}

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "rust1", since = "1.0.0")]
pub struct Values<'a, K, V> {
    pub(super) inner: Iter<'a, K, V>,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K, V: Debug> Debug for Values<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> Clone for Values<'_, K, V> {
    fn clone(&self) -> Self { Values { inner: self.inner.clone() } }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V> Default for Values<'_, K, V> {
    fn default() -> Self { Values { inner: Default::default() } }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V> Iterator for Values<'a, K, V> {
    type Item = &'a V;
    fn next(&mut self) -> Option<&'a V> { self.inner.next().map(|(_, v)| v) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
    fn last(mut self) -> Option<&'a V> { self.next_back() }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V> DoubleEndedIterator for Values<'a, K, V> {
    fn next_back(&mut self) -> Option<&'a V> { self.inner.next_back().map(|(_, v)| v) }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> ExactSizeIterator for Values<'_, K, V> {
    fn len(&self) -> usize { self.inner.len() }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for Values<'_, K, V> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V> TrustedLen for Values<'_, K, V> {}

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "map_values_mut", since = "1.10.0")]
pub struct ValuesMut<'a, K, V> {
    pub(super) inner: IterMut<'a, K, V>,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K, V: Debug> Debug for ValuesMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.iter().map(|(_, v)| v)).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V> Default for ValuesMut<'_, K, V> {
    fn default() -> Self { ValuesMut { inner: Default::default() } }
}

#[stable(feature = "map_values_mut", since = "1.10.0")]
impl<'a, K, V> Iterator for ValuesMut<'a, K, V> {
    type Item = &'a mut V;
    fn next(&mut self) -> Option<&'a mut V> { self.inner.next().map(|(_, v)| v) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
    fn last(mut self) -> Option<&'a mut V> { self.next_back() }
}

#[stable(feature = "map_values_mut", since = "1.10.0")]
impl<'a, K, V> DoubleEndedIterator for ValuesMut<'a, K, V> {
    fn next_back(&mut self) -> Option<&'a mut V> { self.inner.next_back().map(|(_, v)| v) }
}

#[stable(feature = "map_values_mut", since = "1.10.0")]
impl<K, V> ExactSizeIterator for ValuesMut<'_, K, V> {
    fn len(&self) -> usize { self.inner.len() }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for ValuesMut<'_, K, V> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V> TrustedLen for ValuesMut<'_, K, V> {}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
pub struct IntoKeys<
    K,
    V,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    A: AllocatorClone = Global,
> {
    pub(super) inner: IntoIter<K, V, A>,
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K: Debug, V, A: AllocatorClone> Debug for IntoKeys<K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.iter().map(|(k, _)| k)).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V, A: AllocatorClone + Default> Default for IntoKeys<K, V, A> {
    fn default() -> Self { IntoKeys { inner: Default::default() } }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> Iterator for IntoKeys<K, V, A> {
    type Item = K;
    fn next(&mut self) -> Option<K> { self.inner.next().map(|(k, _)| k) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
    fn last(mut self) -> Option<K> { self.next_back() }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> DoubleEndedIterator for IntoKeys<K, V, A> {
    fn next_back(&mut self) -> Option<K> { self.inner.next_back().map(|(k, _)| k) }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> ExactSizeIterator for IntoKeys<K, V, A> {
    fn len(&self) -> usize { self.inner.len() }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> FusedIterator for IntoKeys<K, V, A> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V, A: AllocatorClone> TrustedLen for IntoKeys<K, V, A> {}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
pub struct IntoValues<
    K,
    V,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    A: AllocatorClone = Global,
> {
    pub(super) inner: IntoIter<K, V, A>,
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V: Debug, A: AllocatorClone> Debug for IntoValues<K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.iter().map(|(_, v)| v)).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V, A: AllocatorClone + Default> Default for IntoValues<K, V, A> {
    fn default() -> Self { IntoValues { inner: Default::default() } }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> Iterator for IntoValues<K, V, A> {
    type Item = V;
    fn next(&mut self) -> Option<V> { self.inner.next().map(|(_, v)| v) }
    fn size_hint(&self) -> (usize, Option<usize>) { self.inner.size_hint() }
    fn last(mut self) -> Option<V> { self.next_back() }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> DoubleEndedIterator for IntoValues<K, V, A> {
    fn next_back(&mut self) -> Option<V> { self.inner.next_back().map(|(_, v)| v) }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> ExactSizeIterator for IntoValues<K, V, A> {
    fn len(&self) -> usize { self.inner.len() }
}

#[stable(feature = "map_into_keys_values", since = "1.54.0")]
impl<K, V, A: AllocatorClone> FusedIterator for IntoValues<K, V, A> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V, A: AllocatorClone> TrustedLen for IntoValues<K, V, A> {}

impl<K, V, A: AllocatorClone> BTreeMap<K, V, A> {
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter { front: [].iter(), middle: self.chunks.iter(), back: [].iter(), len: self.len }
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut {
            front: [].iter_mut(),
            middle: self.chunks.iter_mut(),
            back: [].iter_mut(),
            len: self.len,
        }
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn keys(&self) -> Keys<'_, K, V> {
        Keys { inner: self.iter() }
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn values(&self) -> Values<'_, K, V> {
        Values { inner: self.iter() }
    }

    #[stable(feature = "map_values_mut", since = "1.10.0")]
    pub fn values_mut(&mut self) -> ValuesMut<'_, K, V> {
        ValuesMut { inner: self.iter_mut() }
    }

    #[stable(feature = "map_into_keys_values", since = "1.54.0")]
    pub fn into_keys(self) -> IntoKeys<K, V, A> {
        IntoKeys { inner: self.into_iter() }
    }

    #[stable(feature = "map_into_keys_values", since = "1.54.0")]
    pub fn into_values(self) -> IntoValues<K, V, A> {
        IntoValues { inner: self.into_iter() }
    }
}
