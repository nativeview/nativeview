//! Standard trait implementations for JS-native `HashMap`.

use crate::alloc::Allocator;
use crate::borrow::Borrow;
use crate::boxed::Box;
use crate::fmt::{self, Debug};
use crate::hash::{BuildHasher, Hash, RandomState};
use crate::ops::Index;

use super::super::raw;
use super::{HashMap, IntoIter, Iter, IterMut};

#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Send, V: Send, S: Send, A: Allocator + Send> Send for HashMap<K, V, S, A> {}

#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Sync, V: Sync, S: Sync, A: Allocator + Sync> Sync for HashMap<K, V, S, A> {}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A> Clone for HashMap<K, V, S, A>
where
    K: Clone,
    V: Clone,
    S: Clone,
    A: Allocator + Clone,
{
    #[inline]
    fn clone(&self) -> Self {
        let mut out = HashMap::with_hasher_in(self.hash_builder.clone(), self.alloc.clone());
        if !self.raw.is_null() {
            let pairs = raw::pairs(self.raw);
            let total = raw::arr_len(pairs);
            if total > 0 {
                let raw_out = out.ensure_raw();
                let mut i = 0;
                while i < total {
                    let jk: *mut () = raw::arr_get(pairs, i);
                    let p: *mut (K, V) = raw::arr_get(pairs, i + 1);
                    i += 2;
                    let cloned = unsafe { ((*p).0.clone(), (*p).1.clone()) };
                    let np = Box::into_raw(Box::new(cloned));
                    if raw::use_direct_storage::<K, S>() {
                        raw::dset(raw_out, jk, np);
                    } else {
                        raw::bpush_tok(raw_out, raw::wrap_key(jk), np);
                    }
                }
            }
        }
        out
    }

    #[inline]
    fn clone_from(&mut self, source: &Self) {
        self.clear();
        self.hash_builder.clone_from(&source.hash_builder);
        if !source.raw.is_null() {
            let pairs = raw::pairs(source.raw);
            let total = raw::arr_len(pairs);
            if total > 0 {
                let raw_out = self.ensure_raw();
                let mut i = 0;
                while i < total {
                    let jk: *mut () = raw::arr_get(pairs, i);
                    let p: *mut (K, V) = raw::arr_get(pairs, i + 1);
                    i += 2;
                    let cloned = unsafe { ((*p).0.clone(), (*p).1.clone()) };
                    let np = Box::into_raw(Box::new(cloned));
                    if raw::use_direct_storage::<K, S>() {
                        raw::dset(raw_out, jk, np);
                    } else {
                        raw::bpush_tok(raw_out, raw::wrap_key(jk), np);
                    }
                }
            }
        }
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A> PartialEq for HashMap<K, V, S, A>
where
    K: Eq + Hash,
    V: PartialEq,
    S: BuildHasher,
    A: Allocator,
{
    fn eq(&self, other: &HashMap<K, V, S, A>) -> bool {
        if self.len() != other.len() {
            return false;
        }
        self.iter().all(|(key, value)| other.get(key).is_some_and(|v| *value == *v))
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A> Eq for HashMap<K, V, S, A>
where
    K: Eq + Hash,
    V: Eq,
    S: BuildHasher,
    A: Allocator,
{
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A> Debug for HashMap<K, V, S, A>
where
    K: Debug,
    V: Debug,
    A: Allocator,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
#[rustc_const_unstable(feature = "const_default", issue = "143894")]
const impl<K, V, S> Default for HashMap<K, V, S>
where
    S: [const] Default,
{
    #[inline]
    fn default() -> HashMap<K, V, S> {
        HashMap::with_hasher(Default::default())
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, Q: ?Sized, V, S, A> Index<&Q> for HashMap<K, V, S, A>
where
    K: Eq + Hash + Borrow<Q>,
    Q: Eq + Hash,
    S: BuildHasher,
    A: Allocator,
{
    type Output = V;

    #[inline]
    fn index(&self, key: &Q) -> &V {
        self.get(key).expect("no entry found for key")
    }
}

#[stable(feature = "std_collections_from_array", since = "1.56.0")]
impl<K, V, const N: usize> From<[(K, V); N]> for HashMap<K, V, RandomState>
where
    K: Eq + Hash,
{
    fn from(arr: [(K, V); N]) -> Self {
        Self::from_iter(arr)
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V, S, A: Allocator> IntoIterator for &'a HashMap<K, V, S, A> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    #[inline]
    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<'a, K, V, S, A: Allocator> IntoIterator for &'a mut HashMap<K, V, S, A> {
    type Item = (&'a K, &'a mut V);
    type IntoIter = IterMut<'a, K, V>;

    #[inline]
    fn into_iter(self) -> IterMut<'a, K, V> {
        self.iter_mut()
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A: Allocator> IntoIterator for HashMap<K, V, S, A> {
    type Item = (K, V);
    type IntoIter = IntoIter<K, V, A>;

    #[inline]
    fn into_iter(self) -> IntoIter<K, V, A> {
        IntoIter::from_map(self)
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S> FromIterator<(K, V)> for HashMap<K, V, S>
where
    K: Eq + Hash,
    S: BuildHasher + Default,
{
    fn from_iter<T: IntoIterator<Item = (K, V)>>(iter: T) -> HashMap<K, V, S> {
        let mut map = HashMap::with_hasher(Default::default());
        map.extend(iter);
        map
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A> Extend<(K, V)> for HashMap<K, V, S, A>
where
    K: Eq + Hash,
    S: BuildHasher,
    A: Allocator,
{
    #[inline]
    fn extend<T: IntoIterator<Item = (K, V)>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }

    #[inline]
    fn extend_one(&mut self, (k, v): (K, V)) {
        self.insert(k, v);
    }

    #[inline]
    fn extend_reserve(&mut self, additional: usize) {
        self.reserve(additional);
    }
}

#[stable(feature = "hash_extend_copy", since = "1.4.0")]
impl<'a, K, V, S, A> Extend<(&'a K, &'a V)> for HashMap<K, V, S, A>
where
    K: Eq + Hash + Copy,
    V: Copy,
    S: BuildHasher,
    A: Allocator,
{
    #[inline]
    fn extend<T: IntoIterator<Item = (&'a K, &'a V)>>(&mut self, iter: T) {
        for (&k, &v) in iter {
            self.insert(k, v);
        }
    }

    #[inline]
    fn extend_one(&mut self, (&k, &v): (&'a K, &'a V)) {
        self.insert(k, v);
    }

    #[inline]
    fn extend_reserve(&mut self, additional: usize) {
        self.reserve(additional);
    }
}
