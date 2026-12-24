#![allow(missing_docs)]

use core::borrow::Borrow;
use core::mem::{self, ManuallyDrop};
use core::ops::{Bound, RangeBounds};

use super::dedup_sorted_iter::DedupSortedIter;
use super::set_val::SetValZST;
use crate::alloc::{AllocatorClone, Global};
use crate::vec::Vec;

mod cursor;
mod entry;
mod iter;
mod traits;
mod views;

#[unstable(feature = "btree_cursors", issue = "107540")]
pub use cursor::{Cursor, CursorMut, CursorMutKey, UnorderedKeyError};
#[stable(feature = "rust1", since = "1.0.0")]
pub use entry::{Entry, OccupiedEntry, OccupiedError, VacantEntry};
pub(super) use iter::ExtractIfInner;
#[stable(feature = "rust1", since = "1.0.0")]
pub use iter::{ExtractIf, IntoIter, Iter, IterMut, Range, RangeMut};
#[stable(feature = "rust1", since = "1.0.0")]
pub use views::{IntoKeys, IntoValues, Keys, Values, ValuesMut};

const CHUNK_MAX: usize = 64;
const CHUNK_SPLIT: usize = 32;

pub(super) fn insert_into_chunks<K, V>(
    chunks: &mut Vec<Vec<(K, V)>>,
    len: &mut usize,
    mut ci: usize,
    mut ei: usize,
    key: K,
    value: V,
) -> (usize, usize) {
    if chunks.is_empty() {
        let mut c = Vec::new();
        c.push((key, value));
        chunks.push(c);
        *len += 1;
        return (0, 0);
    }
    chunks[ci].insert(ei, (key, value));
    *len += 1;
    if chunks[ci].len() > CHUNK_MAX {
        let right = chunks[ci].split_off(CHUNK_SPLIT);
        chunks.insert(ci + 1, right);
        if ei >= CHUNK_SPLIT {
            ci += 1;
            ei -= CHUNK_SPLIT;
        }
    }
    (ci, ei)
}

pub(super) fn remove_from_chunks<K, V>(
    chunks: &mut Vec<Vec<(K, V)>>,
    len: &mut usize,
    ci: usize,
    ei: usize,
) -> (K, V) {
    let kv = chunks[ci].remove(ei);
    *len -= 1;
    if chunks[ci].is_empty() {
        chunks.remove(ci);
    }
    kv
}

#[stable(feature = "rust1", since = "1.0.0")]
#[cfg_attr(not(test), rustc_diagnostic_item = "BTreeMap")]
#[rustc_insignificant_dtor]
pub struct BTreeMap<
    K,
    V,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    A: AllocatorClone = Global,
> {
    pub(super) chunks: Vec<Vec<(K, V)>>,
    pub(super) len: usize,
    pub(super) alloc: ManuallyDrop<A>,
}

impl<K, V> BTreeMap<K, V> {
    #[stable(feature = "rust1", since = "1.0.0")]
    #[rustc_const_stable(feature = "const_btree_new", since = "1.66.0")]
    #[inline]
    #[must_use]
    pub const fn new() -> BTreeMap<K, V> {
        BTreeMap { chunks: Vec::new(), len: 0, alloc: ManuallyDrop::new(Global) }
    }
}

impl<K, V, A: AllocatorClone> BTreeMap<K, V, A> {
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn clear(&mut self) {
        self.chunks.clear();
        self.len = 0;
    }

    #[unstable(feature = "btreemap_alloc", issue = "163177")]
    #[must_use]
    pub const fn new_in(alloc: A) -> BTreeMap<K, V, A> {
        BTreeMap { chunks: Vec::new(), len: 0, alloc: ManuallyDrop::new(alloc) }
    }

    #[unstable(feature = "btreemap_alloc", issue = "163177")]
    #[inline]
    pub fn allocator(&self) -> &A {
        &self.alloc
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    #[rustc_const_stable(feature = "const_btree_len", since = "1.101.0")]
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    #[rustc_const_stable(feature = "const_btree_len", since = "1.101.0")]
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn insert_at(&mut self, ci: usize, ei: usize, key: K, value: V) -> (usize, usize) {
        insert_into_chunks(&mut self.chunks, &mut self.len, ci, ei, key, value)
    }

    pub(super) fn remove_at(&mut self, ci: usize, ei: usize) -> (K, V) {
        remove_from_chunks(&mut self.chunks, &mut self.len, ci, ei)
    }

    fn locate<Q: ?Sized>(&self, key: &Q) -> Result<(usize, usize), (usize, usize)>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        if self.chunks.is_empty() {
            return Err((0, 0));
        }
        let ci = self.chunks.partition_point(|c| c[c.len() - 1].0.borrow() < key);
        if ci == self.chunks.len() {
            let last = ci - 1;
            return Err((last, self.chunks[last].len()));
        }
        match self.chunks[ci].binary_search_by(|(k, _)| k.borrow().cmp(key)) {
            Ok(ei) => Ok((ci, ei)),
            Err(ei) => Err((ci, ei)),
        }
    }

    pub(super) fn lower_gap<Q: ?Sized>(&self, bound: Bound<&Q>) -> (usize, usize)
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        match bound {
            Bound::Unbounded => (0, 0),
            Bound::Included(q) => match self.locate(q) {
                Ok(pos) => pos,
                Err((ci, ei)) => {
                    if ci < self.chunks.len() && ei >= self.chunks[ci].len() {
                        (ci + 1, 0)
                    } else {
                        (ci, ei)
                    }
                }
            },
            Bound::Excluded(q) => match self.locate(q) {
                Ok((ci, ei)) => {
                    if ei + 1 < self.chunks[ci].len() { (ci, ei + 1) } else { (ci + 1, 0) }
                }
                Err((ci, ei)) => {
                    if ci < self.chunks.len() && ei >= self.chunks[ci].len() {
                        (ci + 1, 0)
                    } else {
                        (ci, ei)
                    }
                }
            },
        }
    }

    pub(super) fn upper_gap<Q: ?Sized>(&self, bound: Bound<&Q>) -> (usize, usize)
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        match bound {
            Bound::Unbounded => (self.chunks.len(), 0),
            Bound::Included(q) => match self.locate(q) {
                Ok((ci, ei)) => {
                    if ei + 1 < self.chunks[ci].len() { (ci, ei + 1) } else { (ci + 1, 0) }
                }
                Err((ci, ei)) => {
                    if ci < self.chunks.len() && ei >= self.chunks[ci].len() {
                        (ci + 1, 0)
                    } else {
                        (ci, ei)
                    }
                }
            },
            Bound::Excluded(q) => match self.locate(q) {
                Ok(pos) => pos,
                Err((ci, ei)) => {
                    if ci < self.chunks.len() && ei >= self.chunks[ci].len() {
                        (ci + 1, 0)
                    } else {
                        (ci, ei)
                    }
                }
            },
        }
    }

    fn range_bounds_gaps<T: ?Sized, R: RangeBounds<T>>(&self, range: &R) -> ((usize, usize), (usize, usize))
    where
        T: Ord,
        K: Borrow<T> + Ord,
    {
        match (range.start_bound(), range.end_bound()) {
            (Bound::Excluded(s), Bound::Excluded(e)) if s == e => {
                panic!("range start and end are equal and excluded in BTreeMap");
            }
            (Bound::Included(s) | Bound::Excluded(s), Bound::Included(e) | Bound::Excluded(e))
                if s > e =>
            {
                panic!("range start is greater than range end in BTreeMap");
            }
            _ => {}
        }
        let start = self.lower_gap(range.start_bound());
        let end = self.upper_gap(range.end_bound());
        (start, end)
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    #[must_use]
    pub fn get<Q: ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.locate(key).ok()?;
        Some(&self.chunks[ci][ei].1)
    }

    #[stable(feature = "map_get_key_value", since = "1.40.0")]
    #[must_use]
    pub fn get_key_value<Q: ?Sized>(&self, k: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.locate(k).ok()?;
        let (k, v) = &self.chunks[ci][ei];
        Some((k, v))
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    #[must_use]
    pub fn first_key_value(&self) -> Option<(&K, &V)>
    where
        K: Ord,
    {
        let (k, v) = self.chunks.first()?.first()?;
        Some((k, v))
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    #[must_use]
    pub fn first_entry(&mut self) -> Option<OccupiedEntry<'_, K, V, A>>
    where
        K: Ord,
    {
        if self.is_empty() { None } else { Some(OccupiedEntry { map: self, ci: 0, ei: 0 }) }
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    pub fn pop_first(&mut self) -> Option<(K, V)>
    where
        K: Ord,
    {
        if self.is_empty() { None } else { Some(self.remove_at(0, 0)) }
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    #[must_use]
    pub fn last_key_value(&self) -> Option<(&K, &V)>
    where
        K: Ord,
    {
        let (k, v) = self.chunks.last()?.last()?;
        Some((k, v))
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    #[must_use]
    pub fn last_entry(&mut self) -> Option<OccupiedEntry<'_, K, V, A>>
    where
        K: Ord,
    {
        let ci = self.chunks.len().checked_sub(1)?;
        let ei = self.chunks[ci].len().checked_sub(1)?;
        Some(OccupiedEntry { map: self, ci, ei })
    }

    #[stable(feature = "map_first_last", since = "1.66.0")]
    pub fn pop_last(&mut self) -> Option<(K, V)>
    where
        K: Ord,
    {
        let ci = self.chunks.len().checked_sub(1)?;
        let ei = self.chunks[ci].len().checked_sub(1)?;
        Some(self.remove_at(ci, ei))
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    #[must_use]
    pub fn contains_key<Q: ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        self.locate(key).is_ok()
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    #[must_use]
    pub fn get_mut<Q: ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.locate(key).ok()?;
        Some(&mut self.chunks[ci][ei].1)
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn insert(&mut self, key: K, value: V) -> Option<V>
    where
        K: Ord,
    {
        match self.locate(&key) {
            Ok((ci, ei)) => Some(mem::replace(&mut self.chunks[ci][ei].1, value)),
            Err((ci, ei)) => {
                self.insert_at(ci, ei, key, value);
                None
            }
        }
    }

    #[unstable(feature = "map_try_insert", issue = "82766")]
    pub fn try_insert(&mut self, key: K, value: V) -> Result<&mut V, OccupiedError<'_, K, V, A>>
    where
        K: Ord,
    {
        match self.locate(&key) {
            Ok((ci, ei)) => {
                Err(OccupiedError { entry: OccupiedEntry { map: self, ci, ei }, key, value })
            }
            Err((ci, ei)) => {
                let (nci, nei) = self.insert_at(ci, ei, key, value);
                Ok(&mut self.chunks[nci][nei].1)
            }
        }
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn remove<Q: ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        self.remove_entry(key).map(|(_, v)| v)
    }

    #[stable(feature = "btreemap_remove_entry", since = "1.45.0")]
    pub fn remove_entry<Q: ?Sized>(&mut self, key: &Q) -> Option<(K, V)>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.locate(key).ok()?;
        Some(self.remove_at(ci, ei))
    }

    #[stable(feature = "btree_retain", since = "1.53.0")]
    pub fn retain<F>(&mut self, mut f: F)
    where
        K: Ord,
        F: FnMut(&K, &mut V) -> bool,
    {
        let mut new_len = 0;
        self.chunks.retain_mut(|chunk| {
            chunk.retain_mut(|(k, v)| f(k, v));
            new_len += chunk.len();
            !chunk.is_empty()
        });
        self.len = new_len;
    }

    #[stable(feature = "btree_append", since = "1.11.0")]
    pub fn append(&mut self, other: &mut Self)
    where
        K: Ord,
    {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            mem::swap(self, other);
            return;
        }
        let other_owned = mem::replace(other, BTreeMap::new_in((*self.alloc).clone()));
        for (k, v) in other_owned {
            self.insert(k, v);
        }
    }

    #[unstable(feature = "btree_map_merge", issue = "151958")]
    pub fn merge(&mut self, other: Self, mut conflict: impl FnMut(&K, V, V) -> V)
    where
        K: Ord,
    {
        for (k, v2) in other {
            match self.locate(&k) {
                Ok((ci, ei)) => {
                    let (old_k, old_v) = self.remove_at(ci, ei);
                    let merged = conflict(&old_k, old_v, v2);
                    self.insert(old_k, merged);
                }
                Err((ci, ei)) => {
                    self.insert_at(ci, ei, k, v2);
                }
            }
        }
    }

    #[stable(feature = "btree_range", since = "1.17.0")]
    pub fn range<T: ?Sized, R>(&self, range: R) -> Range<'_, K, V>
    where
        T: Ord,
        K: Borrow<T> + Ord,
        R: RangeBounds<T>,
    {
        let ((sci, sei), (eci, eei)) = self.range_bounds_gaps(&range);
        if (sci, sei) >= (eci, eei) || sci >= self.chunks.len() {
            return Range::default();
        }
        if sci == eci {
            Range {
                front: self.chunks[sci][sei..eei].iter(),
                middle: [].iter(),
                back: [].iter(),
            }
        } else {
            let back = if eci < self.chunks.len() { self.chunks[eci][..eei].iter() } else { [].iter() };
            let mid_end = eci.min(self.chunks.len());
            Range {
                front: self.chunks[sci][sei..].iter(),
                middle: self.chunks[sci + 1..mid_end].iter(),
                back,
            }
        }
    }

    #[stable(feature = "btree_range", since = "1.17.0")]
    pub fn range_mut<T: ?Sized, R>(&mut self, range: R) -> RangeMut<'_, K, V>
    where
        T: Ord,
        K: Borrow<T> + Ord,
        R: RangeBounds<T>,
    {
        let ((sci, sei), (eci, eei)) = self.range_bounds_gaps(&range);
        if (sci, sei) >= (eci, eei) || sci >= self.chunks.len() {
            return RangeMut::default();
        }
        if sci == eci {
            RangeMut {
                front: self.chunks[sci][sei..eei].iter_mut(),
                middle: [].iter_mut(),
                back: [].iter_mut(),
            }
        } else {
            let (_, tail) = self.chunks.split_at_mut(sci);
            let (first, rest) = tail.split_first_mut().unwrap();
            let rel_end = eci - sci - 1;
            if rel_end < rest.len() {
                let (mid, after) = rest.split_at_mut(rel_end);
                let last = &mut after[0];
                RangeMut {
                    front: first[sei..].iter_mut(),
                    middle: mid.iter_mut(),
                    back: last[..eei].iter_mut(),
                }
            } else {
                RangeMut {
                    front: first[sei..].iter_mut(),
                    middle: rest.iter_mut(),
                    back: [].iter_mut(),
                }
            }
        }
    }

    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V, A>
    where
        K: Ord,
    {
        match self.locate(&key) {
            Ok((ci, ei)) => Entry::Occupied(OccupiedEntry { map: self, ci, ei }),
            Err((ci, ei)) => Entry::Vacant(VacantEntry { map: self, key, ci, ei }),
        }
    }

    #[stable(feature = "btree_split_off", since = "1.11.0")]
    #[must_use = "use `.retain()` to remove elements without constructing a new map"]
    pub fn split_off<Q: ?Sized + Ord>(&mut self, key: &Q) -> Self
    where
        K: Borrow<Q> + Ord,
    {
        let mut right = BTreeMap::new_in((*self.alloc).clone());
        let (ci, ei) = self.lower_gap(Bound::Included(key));
        if ci >= self.chunks.len() {
            return right;
        }
        if ei == 0 {
            right.chunks = self.chunks.split_off(ci);
        } else {
            let tail_part = self.chunks[ci].split_off(ei);
            let rest = self.chunks.split_off(ci + 1);
            right.chunks.push(tail_part);
            right.chunks.extend(rest);
        }
        right.len = right.chunks.iter().map(Vec::len).sum();
        self.len -= right.len;
        right
    }

    #[stable(feature = "btree_extract_if", since = "1.91.0")]
    pub fn extract_if<F, R>(&mut self, range: R, pred: F) -> ExtractIf<'_, K, V, R, F, A>
    where
        K: Ord,
        R: RangeBounds<K>,
        F: FnMut(&K, &mut V) -> bool,
    {
        let (inner, alloc) = self.extract_if_inner(range);
        ExtractIf { pred, inner, alloc }
    }

    pub(super) fn extract_if_inner<R>(&mut self, range: R) -> (ExtractIfInner<'_, K, V, R>, A)
    where
        K: Ord,
        R: RangeBounds<K>,
    {
        let ((sci, sei), _) = self.range_bounds_gaps(&range);
        let alloc = (*self.alloc).clone();
        (
            ExtractIfInner { chunks: &mut self.chunks, len: &mut self.len, ci: sci, ei: sei, range },
            alloc,
        )
    }

    pub(crate) fn bulk_build_from_sorted_iter<I>(iter: I, alloc: A) -> Self
    where
        K: Ord,
        I: IntoIterator<Item = (K, V)>,
    {
        let mut chunks: Vec<Vec<(K, V)>> = Vec::new();
        let mut len = 0usize;
        for (k, v) in DedupSortedIter::new(iter.into_iter()) {
            if chunks.last().is_none_or(|c| c.len() >= CHUNK_SPLIT) {
                chunks.push(Vec::new());
            }
            chunks.last_mut().unwrap().push((k, v));
            len += 1;
        }
        BTreeMap { chunks, len, alloc: ManuallyDrop::new(alloc) }
    }
}

impl<K, A: AllocatorClone> BTreeMap<K, SetValZST, A> {
    pub(super) fn replace(&mut self, key: K) -> Option<K>
    where
        K: Ord,
    {
        match self.locate(&key) {
            Ok((ci, ei)) => Some(mem::replace(&mut self.chunks[ci][ei].0, key)),
            Err((ci, ei)) => {
                self.insert_at(ci, ei, key, SetValZST);
                None
            }
        }
    }

    pub(super) fn get_or_insert_with<Q: ?Sized, F>(&mut self, q: &Q, f: F) -> &K
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
        F: FnOnce(&Q) -> K,
    {
        match self.locate(q) {
            Ok((ci, ei)) => &self.chunks[ci][ei].0,
            Err((ci, ei)) => {
                let key = f(q);
                assert!(*key.borrow() == *q, "new value is not equal");
                let (nci, nei) = self.insert_at(ci, ei, key, SetValZST);
                &self.chunks[nci][nei].0
            }
        }
    }
}
