//! `Drain` and `ExtractIf` iterators for JS-native `HashMap`.

use crate::alloc::{Allocator, Global};
use crate::boxed::Box;
use crate::fmt::{self, Debug};
use crate::iter::FusedIterator;
use crate::marker::PhantomData;
use crate::ptr;

use super::super::raw;
use super::{HashMap, Iter};

/// A draining iterator over the entries of a `HashMap`.
#[stable(feature = "drain", since = "1.6.0")]
pub struct Drain<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    arr: *mut (),
    idx: usize,
    len: usize,
    _marker: PhantomData<&'a (K, V, A)>,
}

#[stable(feature = "drain", since = "1.6.0")]
unsafe impl<K: Send, V: Send, A: Allocator + Send> Send for Drain<'_, K, V, A> {}
#[stable(feature = "drain", since = "1.6.0")]
unsafe impl<K: Sync, V: Sync, A: Allocator + Sync> Sync for Drain<'_, K, V, A> {}

impl<'a, K, V, A: Allocator> Drain<'a, K, V, A> {
    #[inline]
    pub(super) fn from_map<S>(map: &'a mut HashMap<K, V, S, A>) -> Self {
        if map.raw.is_null() {
            return Self { arr: ptr::null_mut(), idx: 0, len: 0, _marker: PhantomData };
        }
        let arr = raw::entries(map.raw);
        let len = raw::arr_len(arr);
        raw::clear(map.raw);
        Self { arr, idx: 0, len, _marker: PhantomData }
    }

    #[inline]
    pub(crate) fn iter(&self) -> Iter<'_, K, V> {
        Iter::from_parts(self.arr, self.idx, self.len)
    }
}

#[stable(feature = "drain", since = "1.6.0")]
impl<K, V, A: Allocator> Drop for Drain<'_, K, V, A> {
    fn drop(&mut self) {
        while self.idx < self.len {
            let p: *mut (K, V) = raw::arr_get(self.arr, self.idx);
            self.idx += 1;
            unsafe { drop(Box::from_raw(p)) };
        }
    }
}

#[stable(feature = "drain", since = "1.6.0")]
impl<K, V, A: Allocator> Iterator for Drain<'_, K, V, A> {
    type Item = (K, V);

    #[inline]
    fn next(&mut self) -> Option<(K, V)> {
        if self.idx >= self.len {
            return None;
        }
        let p: *mut (K, V) = raw::arr_get(self.arr, self.idx);
        self.idx += 1;
        Some(unsafe { *Box::from_raw(p) })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.len - self.idx;
        (rem, Some(rem))
    }
}

#[stable(feature = "drain", since = "1.6.0")]
impl<K, V, A: Allocator> ExactSizeIterator for Drain<'_, K, V, A> {
    #[inline]
    fn len(&self) -> usize {
        self.len - self.idx
    }
}

#[stable(feature = "fused", since = "1.26.0")]
impl<K, V, A: Allocator> FusedIterator for Drain<'_, K, V, A> {}

#[stable(feature = "std_debug", since = "1.16.0")]
impl<K: Debug, V: Debug, A: Allocator> Debug for Drain<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// A draining, filtering iterator over the entries of a `HashMap`.
#[stable(feature = "hash_extract_if", since = "1.88.0")]
#[must_use = "iterators are lazy and do nothing unless consumed"]
pub struct ExtractIf<
    'a,
    K,
    V,
    F,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    raw: *mut (),
    pairs: *mut (),
    idx: usize,
    total: usize,
    pred: F,
    _marker: PhantomData<&'a mut (K, V, A)>,
}

#[stable(feature = "hash_extract_if", since = "1.88.0")]
unsafe impl<K: Send, V: Send, F: Send, A: Allocator + Send> Send for ExtractIf<'_, K, V, F, A> {}
#[stable(feature = "hash_extract_if", since = "1.88.0")]
unsafe impl<K: Sync, V: Sync, F: Sync, A: Allocator + Sync> Sync for ExtractIf<'_, K, V, F, A> {}

impl<'a, K, V, F, A: Allocator> ExtractIf<'a, K, V, F, A> {
    #[inline]
    pub(super) fn from_map<S>(map: &'a mut HashMap<K, V, S, A>, pred: F) -> Self {
        if map.raw.is_null() {
            return Self {
                raw: ptr::null_mut(),
                pairs: ptr::null_mut(),
                idx: 0,
                total: 0,
                pred,
                _marker: PhantomData,
            };
        }
        let pairs = raw::pairs(map.raw);
        let total = raw::arr_len(pairs);
        Self { raw: map.raw, pairs, idx: 0, total, pred, _marker: PhantomData }
    }
}

#[stable(feature = "hash_extract_if", since = "1.88.0")]
impl<K, V, F, A: Allocator> Iterator for ExtractIf<'_, K, V, F, A>
where
    F: FnMut(&K, &mut V) -> bool,
{
    type Item = (K, V);

    #[inline]
    fn next(&mut self) -> Option<(K, V)> {
        while self.idx < self.total {
            let k: *mut () = raw::arr_get(self.pairs, self.idx);
            let p: *mut (K, V) = raw::arr_get(self.pairs, self.idx + 1);
            self.idx += 2;
            if unsafe { (self.pred)(&(*p).0, &mut (*p).1) } {
                raw::del_kp(self.raw, k, p);
                return Some(unsafe { *Box::from_raw(p) });
            }
        }
        None
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, Some((self.total - self.idx) / 2))
    }
}

#[stable(feature = "hash_extract_if", since = "1.88.0")]
impl<K, V, F, A: Allocator> FusedIterator for ExtractIf<'_, K, V, F, A> where
    F: FnMut(&K, &mut V) -> bool
{
}

#[stable(feature = "hash_extract_if", since = "1.88.0")]
impl<K, V, F, A: Allocator> Debug for ExtractIf<'_, K, V, F, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExtractIf").finish_non_exhaustive()
    }
}
