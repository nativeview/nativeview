use core::borrow::Borrow;
use core::error::Error;
use core::fmt::{self, Debug};
use core::marker::PhantomData;
use core::ops::Bound;

use super::{BTreeMap, insert_into_chunks, remove_from_chunks};
use crate::alloc::{AllocatorClone, Global};
use crate::vec::Vec;

#[unstable(feature = "btree_cursors", issue = "107540")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnorderedKeyError {}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl fmt::Display for UnorderedKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("key is out of order")
    }
}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl Error for UnorderedKeyError {}

fn normalize_gap<K, V>(chunks: &[Vec<(K, V)>], mut ci: usize, mut ei: usize) -> (usize, usize) {
    while ci < chunks.len() && ei >= chunks[ci].len() {
        ci += 1;
        ei = 0;
    }
    if ci >= chunks.len() { (chunks.len(), 0) } else { (ci, ei) }
}

fn step_next<K, V>(
    chunks: &[Vec<(K, V)>],
    ci: usize,
    ei: usize,
) -> Option<((usize, usize), (usize, usize))> {
    let (ci, ei) = normalize_gap(chunks, ci, ei);
    if ci >= chunks.len() {
        return None;
    }
    let next_gap = if ei + 1 < chunks[ci].len() { (ci, ei + 1) } else { (ci + 1, 0) };
    Some(((ci, ei), next_gap))
}

fn step_prev<K, V>(chunks: &[Vec<(K, V)>], ci: usize, ei: usize) -> Option<(usize, usize)> {
    if ei > 0 {
        return Some((ci, ei - 1));
    }
    if ci == 0 {
        return None;
    }
    let prev_ci = ci - 1;
    let prev_ei = chunks[prev_ci].len().checked_sub(1)?;
    Some((prev_ci, prev_ei))
}

#[unstable(feature = "btree_cursors", issue = "107540")]
pub struct Cursor<'a, K: 'a, V: 'a> {
    pub(super) chunks: &'a [Vec<(K, V)>],
    pub(super) ci: usize,
    pub(super) ei: usize,
}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl<K, V> Clone for Cursor<'_, K, V> {
    fn clone(&self) -> Self {
        Cursor { chunks: self.chunks, ci: self.ci, ei: self.ei }
    }
}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl<K: Debug, V: Debug> Debug for Cursor<'_, K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Cursor")
    }
}

impl<'a, K, V> Cursor<'a, K, V> {
    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn next(&mut self) -> Option<(&'a K, &'a V)> {
        let ((ci, ei), (nci, nei)) = step_next(self.chunks, self.ci, self.ei)?;
        self.ci = nci;
        self.ei = nei;
        let (k, v) = &self.chunks[ci][ei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn prev(&mut self) -> Option<(&'a K, &'a V)> {
        let (pci, pei) = step_prev(self.chunks, self.ci, self.ei)?;
        self.ci = pci;
        self.ei = pei;
        let (k, v) = &self.chunks[pci][pei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_next(&self) -> Option<(&'a K, &'a V)> {
        let ((ci, ei), _) = step_next(self.chunks, self.ci, self.ei)?;
        let (k, v) = &self.chunks[ci][ei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_prev(&self) -> Option<(&'a K, &'a V)> {
        let (pci, pei) = step_prev(self.chunks, self.ci, self.ei)?;
        let (k, v) = &self.chunks[pci][pei];
        Some((k, v))
    }
}

#[unstable(feature = "btree_cursors", issue = "107540")]
pub struct CursorMut<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A = Global,
> {
    pub(super) inner: CursorMutKey<'a, K, V, A>,
}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl<K: Debug, V: Debug, A> Debug for CursorMut<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CursorMut")
    }
}

#[unstable(feature = "btree_cursors", issue = "107540")]
pub struct CursorMutKey<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A = Global,
> {
    pub(super) chunks: &'a mut Vec<Vec<(K, V)>>,
    pub(super) len: &'a mut usize,
    pub(super) ci: usize,
    pub(super) ei: usize,
    pub(super) _alloc: PhantomData<&'a mut A>,
}

#[unstable(feature = "btree_cursors", issue = "107540")]
impl<K: Debug, V: Debug, A> Debug for CursorMutKey<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CursorMutKey")
    }
}

impl<'a, K, V, A> CursorMut<'a, K, V, A> {
    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn next(&mut self) -> Option<(&K, &mut V)> {
        self.inner.next().map(|(k, v)| (&*k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn prev(&mut self) -> Option<(&K, &mut V)> {
        self.inner.prev().map(|(k, v)| (&*k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_next(&mut self) -> Option<(&K, &mut V)> {
        self.inner.peek_next().map(|(k, v)| (&*k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_prev(&mut self) -> Option<(&K, &mut V)> {
        self.inner.peek_prev().map(|(k, v)| (&*k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn as_cursor(&self) -> Cursor<'_, K, V> {
        self.inner.as_cursor()
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub unsafe fn with_mutable_key(self) -> CursorMutKey<'a, K, V, A> {
        self.inner
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub unsafe fn insert_after_unchecked(&mut self, key: K, value: V) {
        // SAFETY: forwarded from caller.
        unsafe { self.inner.insert_after_unchecked(key, value) }
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub unsafe fn insert_before_unchecked(&mut self, key: K, value: V) {
        // SAFETY: forwarded from caller.
        unsafe { self.inner.insert_before_unchecked(key, value) }
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn insert_after(&mut self, key: K, value: V) -> Result<(), UnorderedKeyError>
    where
        K: Ord,
    {
        self.inner.insert_after(key, value)
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn insert_before(&mut self, key: K, value: V) -> Result<(), UnorderedKeyError>
    where
        K: Ord,
    {
        self.inner.insert_before(key, value)
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn remove_next(&mut self) -> Option<(K, V)> {
        self.inner.remove_next()
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn remove_prev(&mut self) -> Option<(K, V)> {
        self.inner.remove_prev()
    }
}

impl<'a, K, V, A> CursorMutKey<'a, K, V, A> {
    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn next(&mut self) -> Option<(&mut K, &mut V)> {
        let ((ci, ei), (nci, nei)) = step_next(self.chunks, self.ci, self.ei)?;
        self.ci = nci;
        self.ei = nei;
        let (k, v) = &mut self.chunks[ci][ei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn prev(&mut self) -> Option<(&mut K, &mut V)> {
        let (pci, pei) = step_prev(self.chunks, self.ci, self.ei)?;
        self.ci = pci;
        self.ei = pei;
        let (k, v) = &mut self.chunks[pci][pei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_next(&mut self) -> Option<(&mut K, &mut V)> {
        let ((ci, ei), _) = step_next(self.chunks, self.ci, self.ei)?;
        let (k, v) = &mut self.chunks[ci][ei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn peek_prev(&mut self) -> Option<(&mut K, &mut V)> {
        let (pci, pei) = step_prev(self.chunks, self.ci, self.ei)?;
        let (k, v) = &mut self.chunks[pci][pei];
        Some((k, v))
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn as_cursor(&self) -> Cursor<'_, K, V> {
        Cursor { chunks: self.chunks, ci: self.ci, ei: self.ei }
    }

    fn insert_at_gap(&mut self, key: K, value: V) -> (usize, usize) {
        let (ci, ei) = if self.ci < self.chunks.len() {
            (self.ci, self.ei)
        } else if let Some(last) = self.chunks.len().checked_sub(1) {
            (last, self.chunks[last].len())
        } else {
            (0, 0)
        };
        insert_into_chunks(self.chunks, self.len, ci, ei, key, value)
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub unsafe fn insert_after_unchecked(&mut self, key: K, value: V) {
        let (ci, ei) = self.insert_at_gap(key, value);
        self.ci = ci;
        self.ei = ei;
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub unsafe fn insert_before_unchecked(&mut self, key: K, value: V) {
        let (ci, ei) = self.insert_at_gap(key, value);
        let (nci, nei) = if ei + 1 < self.chunks[ci].len() { (ci, ei + 1) } else { (ci + 1, 0) };
        self.ci = nci;
        self.ei = nei;
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn insert_after(&mut self, key: K, value: V) -> Result<(), UnorderedKeyError>
    where
        K: Ord,
    {
        if let Some((prev_k, _)) = self.as_cursor().peek_prev()
            && *prev_k >= key
        {
            return Err(UnorderedKeyError {});
        }
        if let Some((next_k, _)) = self.as_cursor().peek_next()
            && key >= *next_k
        {
            return Err(UnorderedKeyError {});
        }
        // SAFETY: order verified against both neighbors above.
        unsafe { self.insert_after_unchecked(key, value) };
        Ok(())
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn insert_before(&mut self, key: K, value: V) -> Result<(), UnorderedKeyError>
    where
        K: Ord,
    {
        if let Some((prev_k, _)) = self.as_cursor().peek_prev()
            && *prev_k >= key
        {
            return Err(UnorderedKeyError {});
        }
        if let Some((next_k, _)) = self.as_cursor().peek_next()
            && key >= *next_k
        {
            return Err(UnorderedKeyError {});
        }
        // SAFETY: order verified against both neighbors above.
        unsafe { self.insert_before_unchecked(key, value) };
        Ok(())
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn remove_next(&mut self) -> Option<(K, V)> {
        let ((ci, ei), _) = step_next(self.chunks, self.ci, self.ei)?;
        let kv = remove_from_chunks(self.chunks, self.len, ci, ei);
        let (nci, nei) = normalize_gap(self.chunks, ci, ei);
        self.ci = nci;
        self.ei = nei;
        Some(kv)
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn remove_prev(&mut self) -> Option<(K, V)> {
        let (pci, pei) = step_prev(self.chunks, self.ci, self.ei)?;
        let kv = remove_from_chunks(self.chunks, self.len, pci, pei);
        let (nci, nei) = normalize_gap(self.chunks, pci, pei);
        self.ci = nci;
        self.ei = nei;
        Some(kv)
    }
}

impl<K, V, A: AllocatorClone> BTreeMap<K, V, A> {
    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn lower_bound<Q: ?Sized>(&self, bound: Bound<&Q>) -> Cursor<'_, K, V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.lower_gap(bound);
        Cursor { chunks: &self.chunks, ci, ei }
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn lower_bound_mut<Q: ?Sized>(&mut self, bound: Bound<&Q>) -> CursorMut<'_, K, V, A>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.lower_gap(bound);
        CursorMut {
            inner: CursorMutKey {
                chunks: &mut self.chunks,
                len: &mut self.len,
                ci,
                ei,
                _alloc: PhantomData,
            },
        }
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn upper_bound<Q: ?Sized>(&self, bound: Bound<&Q>) -> Cursor<'_, K, V>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.upper_gap(bound);
        Cursor { chunks: &self.chunks, ci, ei }
    }

    #[unstable(feature = "btree_cursors", issue = "107540")]
    pub fn upper_bound_mut<Q: ?Sized>(&mut self, bound: Bound<&Q>) -> CursorMut<'_, K, V, A>
    where
        K: Borrow<Q> + Ord,
        Q: Ord,
    {
        let (ci, ei) = self.upper_gap(bound);
        CursorMut {
            inner: CursorMutKey {
                chunks: &mut self.chunks,
                len: &mut self.len,
                ci,
                ei,
                _alloc: PhantomData,
            },
        }
    }
}
