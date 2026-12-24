use core::fmt::{self, Debug};
use core::iter::{FusedIterator, TrustedLen};
use core::ops::{Bound, RangeBounds};
use core::slice;

use super::remove_from_chunks;
use crate::alloc::{AllocatorClone, Global};
use crate::vec::{self, Vec};

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "rust1", since = "1.0.0")]
pub struct Iter<'a, K: 'a, V: 'a> {
    pub(super) front: slice::Iter<'a, (K, V)>,
    pub(super) middle: slice::Iter<'a, Vec<(K, V)>>,
    pub(super) back: slice::Iter<'a, (K, V)>,
    pub(super) len: usize,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V: Debug> Debug for Iter<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<'a, K: 'a, V: 'a> Default for Iter<'a, K, V> {
    fn default() -> Self {
        Iter { front: [].iter(), middle: [].iter(), back: [].iter(), len: 0 }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> Clone for Iter<'_, K, V> {
    fn clone(&self) -> Self {
        Iter {
            front: self.front.clone(),
            middle: self.middle.clone(),
            back: self.back.clone(),
            len: self.len,
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K: 'a, V: 'a> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<(&'a K, &'a V)> {
        loop {
            if let Some((k, v)) = self.front.next() {
                self.len -= 1;
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next() {
                self.front = chunk.iter();
                continue;
            }
            let (k, v) = self.back.next()?;
            self.len -= 1;
            return Some((k, v));
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }

    fn last(mut self) -> Option<(&'a K, &'a V)> {
        self.next_back()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K: 'a, V: 'a> DoubleEndedIterator for Iter<'a, K, V> {
    fn next_back(&mut self) -> Option<(&'a K, &'a V)> {
        loop {
            if let Some((k, v)) = self.back.next_back() {
                self.len -= 1;
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next_back() {
                self.back = chunk.iter();
                continue;
            }
            let (k, v) = self.front.next_back()?;
            self.len -= 1;
            return Some((k, v));
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> ExactSizeIterator for Iter<'_, K, V> {
    fn len(&self) -> usize {
        self.len
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for Iter<'_, K, V> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V> TrustedLen for Iter<'_, K, V> {}

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "rust1", since = "1.0.0")]
pub struct IterMut<'a, K: 'a, V: 'a> {
    pub(super) front: slice::IterMut<'a, (K, V)>,
    pub(super) middle: slice::IterMut<'a, Vec<(K, V)>>,
    pub(super) back: slice::IterMut<'a, (K, V)>,
    pub(super) len: usize,
}

impl<K, V> IterMut<'_, K, V> {
    pub(super) fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            front: self.front.as_slice().iter(),
            middle: self.middle.as_slice().iter(),
            back: self.back.as_slice().iter(),
            len: self.len,
        }
    }
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V: Debug> Debug for IterMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<'a, K: 'a, V: 'a> Default for IterMut<'a, K, V> {
    fn default() -> Self {
        IterMut { front: [].iter_mut(), middle: [].iter_mut(), back: [].iter_mut(), len: 0 }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K: 'a, V: 'a> Iterator for IterMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);

    fn next(&mut self) -> Option<(&'a K, &'a mut V)> {
        loop {
            if let Some((k, v)) = self.front.next() {
                self.len -= 1;
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next() {
                self.front = chunk.iter_mut();
                continue;
            }
            let (k, v) = self.back.next()?;
            self.len -= 1;
            return Some((k, v));
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }

    fn last(mut self) -> Option<(&'a K, &'a mut V)> {
        self.next_back()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K: 'a, V: 'a> DoubleEndedIterator for IterMut<'a, K, V> {
    fn next_back(&mut self) -> Option<(&'a K, &'a mut V)> {
        loop {
            if let Some((k, v)) = self.back.next_back() {
                self.len -= 1;
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next_back() {
                self.back = chunk.iter_mut();
                continue;
            }
            let (k, v) = self.front.next_back()?;
            self.len -= 1;
            return Some((k, v));
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V> ExactSizeIterator for IterMut<'_, K, V> {
    fn len(&self) -> usize {
        self.len
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for IterMut<'_, K, V> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V> TrustedLen for IterMut<'_, K, V> {}

#[stable(feature = "rust1", since = "1.0.0")]
pub struct IntoIter<
    K,
    V,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    A: AllocatorClone = Global,
> {
    pub(super) front: vec::IntoIter<(K, V)>,
    pub(super) middle: vec::IntoIter<Vec<(K, V)>>,
    pub(super) back: vec::IntoIter<(K, V)>,
    pub(super) len: usize,
    pub(super) _alloc: A,
}

impl<K, V, A: AllocatorClone> IntoIter<K, V, A> {
    pub(super) fn iter(&self) -> Iter<'_, K, V> {
        Iter {
            front: self.front.as_slice().iter(),
            middle: self.middle.as_slice().iter(),
            back: self.back.as_slice().iter(),
            len: self.len,
        }
    }
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V: Debug, A: AllocatorClone> Debug for IntoIter<K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V, A> Default for IntoIter<K, V, A>
where
    A: AllocatorClone + Default,
{
    fn default() -> Self {
        IntoIter {
            front: Vec::new().into_iter(),
            middle: Vec::new().into_iter(),
            back: Vec::new().into_iter(),
            len: 0,
            _alloc: Default::default(),
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, A: AllocatorClone> Iterator for IntoIter<K, V, A> {
    type Item = (K, V);

    fn next(&mut self) -> Option<(K, V)> {
        loop {
            if let Some(kv) = self.front.next() {
                self.len -= 1;
                return Some(kv);
            }
            if let Some(chunk) = self.middle.next() {
                self.front = chunk.into_iter();
                continue;
            }
            let kv = self.back.next()?;
            self.len -= 1;
            return Some(kv);
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, A: AllocatorClone> DoubleEndedIterator for IntoIter<K, V, A> {
    fn next_back(&mut self) -> Option<(K, V)> {
        loop {
            if let Some(kv) = self.back.next_back() {
                self.len -= 1;
                return Some(kv);
            }
            if let Some(chunk) = self.middle.next_back() {
                self.back = chunk.into_iter();
                continue;
            }
            let kv = self.front.next_back()?;
            self.len -= 1;
            return Some(kv);
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, A: AllocatorClone> ExactSizeIterator for IntoIter<K, V, A> {
    fn len(&self) -> usize {
        self.len
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V, A: AllocatorClone> FusedIterator for IntoIter<K, V, A> {}

#[unstable(feature = "trusted_len", issue = "37572")]
unsafe impl<K, V, A: AllocatorClone> TrustedLen for IntoIter<K, V, A> {}

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "btree_range", since = "1.17.0")]
pub struct Range<'a, K: 'a, V: 'a> {
    pub(super) front: slice::Iter<'a, (K, V)>,
    pub(super) middle: slice::Iter<'a, Vec<(K, V)>>,
    pub(super) back: slice::Iter<'a, (K, V)>,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V: Debug> Debug for Range<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V> Default for Range<'_, K, V> {
    fn default() -> Self {
        Range { front: [].iter(), middle: [].iter(), back: [].iter() }
    }
}

#[stable(feature = "btree_range", since = "1.17.0")]
impl<K, V> Clone for Range<'_, K, V> {
    fn clone(&self) -> Self {
        Range {
            front: self.front.clone(),
            middle: self.middle.clone(),
            back: self.back.clone(),
        }
    }
}

#[stable(feature = "btree_range", since = "1.17.0")]
impl<'a, K: 'a, V: 'a> Iterator for Range<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<(&'a K, &'a V)> {
        loop {
            if let Some((k, v)) = self.front.next() {
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next() {
                self.front = chunk.iter();
                continue;
            }
            return self.back.next().map(|(k, v)| (k, v));
        }
    }

    fn last(mut self) -> Option<(&'a K, &'a V)> {
        self.next_back()
    }
}

#[stable(feature = "btree_range", since = "1.17.0")]
impl<'a, K: 'a, V: 'a> DoubleEndedIterator for Range<'a, K, V> {
    fn next_back(&mut self) -> Option<(&'a K, &'a V)> {
        loop {
            if let Some((k, v)) = self.back.next_back() {
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next_back() {
                self.back = chunk.iter();
                continue;
            }
            return self.front.next_back().map(|(k, v)| (k, v));
        }
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for Range<'_, K, V> {}

#[must_use = "iterators are lazy and do nothing unless consumed"]
#[stable(feature = "btree_range", since = "1.17.0")]
pub struct RangeMut<'a, K: 'a, V: 'a> {
    pub(super) front: slice::IterMut<'a, (K, V)>,
    pub(super) middle: slice::IterMut<'a, Vec<(K, V)>>,
    pub(super) back: slice::IterMut<'a, (K, V)>,
}

#[stable(feature = "collection_debug", since = "1.17.0")]
impl<K: Debug, V: Debug> Debug for RangeMut<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = Range {
            front: self.front.as_slice().iter(),
            middle: self.middle.as_slice().iter(),
            back: self.back.as_slice().iter(),
        };
        f.debug_list().entries(r).finish()
    }
}

#[stable(feature = "default_iters", since = "1.70.0")]
impl<K, V> Default for RangeMut<'_, K, V> {
    fn default() -> Self {
        RangeMut { front: [].iter_mut(), middle: [].iter_mut(), back: [].iter_mut() }
    }
}

#[stable(feature = "btree_range", since = "1.17.0")]
impl<'a, K: 'a, V: 'a> Iterator for RangeMut<'a, K, V> {
    type Item = (&'a K, &'a mut V);

    fn next(&mut self) -> Option<(&'a K, &'a mut V)> {
        loop {
            if let Some((k, v)) = self.front.next() {
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next() {
                self.front = chunk.iter_mut();
                continue;
            }
            return self.back.next().map(|(k, v)| (&*k, v));
        }
    }

    fn last(mut self) -> Option<(&'a K, &'a mut V)> {
        self.next_back()
    }
}

#[stable(feature = "btree_range", since = "1.17.0")]
impl<'a, K: 'a, V: 'a> DoubleEndedIterator for RangeMut<'a, K, V> {
    fn next_back(&mut self) -> Option<(&'a K, &'a mut V)> {
        loop {
            if let Some((k, v)) = self.back.next_back() {
                return Some((k, v));
            }
            if let Some(chunk) = self.middle.next_back() {
                self.back = chunk.iter_mut();
                continue;
            }
            return self.front.next_back().map(|(k, v)| (&*k, v));
        }
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V> FusedIterator for RangeMut<'_, K, V> {}

#[stable(feature = "btree_extract_if", since = "1.91.0")]
#[must_use = "iterators are lazy and do nothing unless consumed; \
    use `retain` or `extract_if().for_each(drop)` to remove and discard elements"]
pub struct ExtractIf<
    'a,
    K,
    V,
    R,
    F,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    A: AllocatorClone = Global,
> {
    pub(super) pred: F,
    pub(super) inner: ExtractIfInner<'a, K, V, R>,
    pub(super) alloc: A,
}

pub(in super::super) struct ExtractIfInner<'a, K, V, R> {
    pub(super) chunks: &'a mut Vec<Vec<(K, V)>>,
    pub(super) len: &'a mut usize,
    pub(super) ci: usize,
    pub(super) ei: usize,
    pub(super) range: R,
}

#[stable(feature = "btree_extract_if", since = "1.91.0")]
impl<K: Debug, V: Debug, R, F, A: AllocatorClone> Debug for ExtractIf<'_, K, V, R, F, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractIf").field("peek", &self.inner.peek()).finish_non_exhaustive()
    }
}

#[stable(feature = "btree_extract_if", since = "1.91.0")]
impl<K, V, R, F, A: AllocatorClone> Iterator for ExtractIf<'_, K, V, R, F, A>
where
    K: PartialOrd,
    R: RangeBounds<K>,
    F: FnMut(&K, &mut V) -> bool,
{
    type Item = (K, V);

    fn next(&mut self) -> Option<(K, V)> {
        self.inner.next(&mut self.pred, self.alloc.clone())
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

#[stable(feature = "btree_extract_if", since = "1.91.0")]
impl<K, V, R, F, A: AllocatorClone> FusedIterator for ExtractIf<'_, K, V, R, F, A>
where
    K: PartialOrd,
    R: RangeBounds<K>,
    F: FnMut(&K, &mut V) -> bool,
{
}

impl<'a, K, V, R> ExtractIfInner<'a, K, V, R> {
    pub(in super::super) fn peek(&self) -> Option<(&K, &V)> {
        let (k, v) = self.chunks.get(self.ci)?.get(self.ei)?;
        Some((k, v))
    }

    pub(in super::super) fn next<F, A: AllocatorClone>(&mut self, pred: &mut F, _alloc: A) -> Option<(K, V)>
    where
        K: PartialOrd,
        R: RangeBounds<K>,
        F: FnMut(&K, &mut V) -> bool,
    {
        while self.ci < self.chunks.len() {
            if self.ei >= self.chunks[self.ci].len() {
                self.ci += 1;
                self.ei = 0;
                continue;
            }
            let (k, v) = &mut self.chunks[self.ci][self.ei];
            let in_end = match self.range.end_bound() {
                Bound::Included(end) => *k <= *end,
                Bound::Excluded(end) => *k < *end,
                Bound::Unbounded => true,
            };
            if !in_end {
                self.ci = self.chunks.len();
                self.ei = 0;
                return None;
            }
            if pred(k, v) {
                let kv = remove_from_chunks(self.chunks, self.len, self.ci, self.ei);
                if self.ci < self.chunks.len() && self.ei >= self.chunks[self.ci].len() {
                    self.ci += 1;
                    self.ei = 0;
                }
                return Some(kv);
            }
            self.ei += 1;
        }
        None
    }

    pub(in super::super) fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some(*self.len))
    }
}
