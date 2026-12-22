//! JS-native `HashMap<K, V, S, A>` backed by a two-tier JS `Map` kernel.

use crate::alloc::{Allocator, Global};
use crate::borrow::Borrow;
use crate::boxed::Box;
use crate::collections::TryReserveError;
use crate::hash::{BuildHasher, Hash, RandomState};
use crate::marker::PhantomData;
use crate::mem;
use crate::ptr;

use super::raw::{self, DirectKey};

mod drain;
mod entry;
mod iter;
mod traits;

#[stable(feature = "rust1", since = "1.0.0")]
pub use self::drain::{Drain, ExtractIf};
#[stable(feature = "rust1", since = "1.0.0")]
pub use self::entry::{Entry, OccupiedEntry, VacantEntry};
#[unstable(feature = "map_try_insert", issue = "82766")]
pub use self::entry::OccupiedError;
#[stable(feature = "rust1", since = "1.0.0")]
pub use self::iter::{IntoIter, IntoKeys, IntoValues, Iter, IterMut, Keys, Values, ValuesMut};

/// A hash map backed by the JS-native two-tier `Map` kernel.
#[cfg_attr(not(test), rustc_diagnostic_item = "HashMap")]
#[stable(feature = "rust1", since = "1.0.0")]
#[rustc_insignificant_dtor]
pub struct HashMap<
    K,
    V,
    S = RandomState,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    pub(super) raw: *mut (),
    pub(super) hash_builder: S,
    pub(super) alloc: A,
    pub(super) _marker: PhantomData<(K, V)>,
}

impl<K, V> HashMap<K, V, RandomState> {
    /// Creates an empty `HashMap`.
    #[inline]
    #[must_use]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn new() -> HashMap<K, V, RandomState> {
        HashMap::with_hasher(RandomState::new())
    }

    /// Creates an empty `HashMap` with at least the specified capacity.
    #[inline]
    #[must_use]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn with_capacity(_capacity: usize) -> HashMap<K, V, RandomState> {
        HashMap::with_hasher(RandomState::new())
    }
}

impl<K, V, A: Allocator> HashMap<K, V, RandomState, A> {
    /// Creates an empty `HashMap` using the given allocator.
    #[inline]
    #[must_use]
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    pub fn new_in(alloc: A) -> Self {
        HashMap::with_hasher_in(RandomState::new(), alloc)
    }

    /// Creates an empty `HashMap` with at least the specified capacity, using `alloc`.
    #[inline]
    #[must_use]
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    pub fn with_capacity_in(_capacity: usize, alloc: A) -> Self {
        HashMap::with_hasher_in(RandomState::new(), alloc)
    }
}

impl<K, V, S> HashMap<K, V, S> {
    /// Creates an empty `HashMap` which will use the given hash builder.
    #[inline]
    #[must_use]
    #[stable(feature = "hashmap_build_hasher", since = "1.7.0")]
    #[rustc_const_stable(feature = "const_collections_with_hasher", since = "1.85.0")]
    pub const fn with_hasher(hash_builder: S) -> HashMap<K, V, S> {
        HashMap {
            raw: ptr::null_mut(),
            hash_builder,
            alloc: Global,
            _marker: PhantomData,
        }
    }

    /// Creates an empty `HashMap` with at least the specified capacity, using `hasher`.
    #[inline]
    #[must_use]
    #[stable(feature = "hashmap_build_hasher", since = "1.7.0")]
    pub fn with_capacity_and_hasher(_capacity: usize, hasher: S) -> HashMap<K, V, S> {
        HashMap::with_hasher(hasher)
    }
}

impl<K, V, S, A: Allocator> HashMap<K, V, S, A> {
    /// Creates an empty `HashMap` which will use the given hash builder and allocator.
    #[inline]
    #[must_use]
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    pub const fn with_hasher_in(hash_builder: S, alloc: A) -> Self {
        HashMap { raw: ptr::null_mut(), hash_builder, alloc, _marker: PhantomData }
    }

    /// Creates an empty `HashMap` with at least the specified capacity, using `hash_builder` and `alloc`.
    #[inline]
    #[must_use]
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")]
    pub fn with_capacity_and_hasher_in(_capacity: usize, hash_builder: S, alloc: A) -> Self {
        HashMap::with_hasher_in(hash_builder, alloc)
    }

    #[inline]
    pub(super) fn ensure_raw(&mut self) -> *mut () {
        if self.raw.is_null() {
            self.raw = raw::new();
        }
        self.raw
    }

    /// Returns the number of elements the map can hold without reallocating.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn capacity(&self) -> usize {
        self.len()
    }

    /// An iterator visiting all keys in arbitrary order.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn keys(&self) -> Keys<'_, K, V> {
        Keys::new(self.iter())
    }

    /// Creates a consuming iterator visiting all the keys in arbitrary order.
    #[inline]
    #[stable(feature = "map_into_keys_values", since = "1.54.0")]
    pub fn into_keys(self) -> IntoKeys<K, V, A> {
        IntoKeys::new(self.into_iter())
    }

    /// An iterator visiting all values in arbitrary order.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn values(&self) -> Values<'_, K, V> {
        Values::new(self.iter())
    }

    /// An iterator visiting all values mutably in arbitrary order.
    #[inline]
    #[stable(feature = "map_values_mut", since = "1.10.0")]
    pub fn values_mut(&mut self) -> ValuesMut<'_, K, V> {
        ValuesMut::new(self.iter_mut())
    }

    /// Creates a consuming iterator visiting all the values in arbitrary order.
    #[inline]
    #[stable(feature = "map_into_keys_values", since = "1.54.0")]
    pub fn into_values(self) -> IntoValues<K, V, A> {
        IntoValues::new(self.into_iter())
    }

    /// An iterator visiting all key-value pairs in arbitrary order.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter::from_raw(self.raw)
    }

    /// An iterator visiting all key-value pairs in arbitrary order, with mutable value references.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn iter_mut(&mut self) -> IterMut<'_, K, V> {
        IterMut::from_raw(self.raw)
    }

    /// Returns the number of elements in the map.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn len(&self) -> usize {
        if self.raw.is_null() { 0 } else { raw::len(self.raw) }
    }

    /// Returns `true` if the map contains no elements.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clears the map, returning all key-value pairs as an iterator.
    #[inline]
    #[stable(feature = "drain", since = "1.6.0")]
    pub fn drain(&mut self) -> Drain<'_, K, V, A> {
        Drain::from_map(self)
    }

    /// Creates an iterator which uses a closure to determine if an element should be removed.
    #[inline]
    #[stable(feature = "hash_extract_if", since = "1.88.0")]
    pub fn extract_if<F>(&mut self, pred: F) -> ExtractIf<'_, K, V, F, A>
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        ExtractIf::from_map(self, pred)
    }

    /// Retains only the elements specified by the predicate.
    #[inline]
    #[stable(feature = "retain_hash_collection", since = "1.18.0")]
    pub fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&K, &mut V) -> bool,
    {
        if self.raw.is_null() {
            return;
        }
        let pairs = raw::pairs(self.raw);
        let total = raw::arr_len(pairs);
        let mut i = 0;
        while i < total {
            let k: *mut () = raw::arr_get(pairs, i);
            let p: *mut (K, V) = raw::arr_get(pairs, i + 1);
            i += 2;
            let keep = unsafe { f(&(*p).0, &mut (*p).1) };
            if !keep {
                raw::del_kp(self.raw, k, p);
                unsafe { drop(Box::from_raw(p)) };
            }
        }
    }

    /// Clears the map, removing all key-value pairs.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn clear(&mut self) {
        if self.raw.is_null() {
            return;
        }
        let arr = raw::entries(self.raw);
        let n = raw::arr_len(arr);
        raw::clear(self.raw);
        let mut i = 0;
        while i < n {
            let p: *mut (K, V) = raw::arr_get(arr, i);
            unsafe { drop(Box::from_raw(p)) };
            i += 1;
        }
    }

    /// Returns a reference to the map's [`BuildHasher`].
    #[inline]
    #[stable(feature = "hashmap_public_hasher", since = "1.9.0")]
    pub fn hasher(&self) -> &S {
        &self.hash_builder
    }
}

#[stable(feature = "rust1", since = "1.0.0")]
impl<K, V, S, A: Allocator> Drop for HashMap<K, V, S, A> {
    fn drop(&mut self) {
        self.clear();
        self.raw = ptr::null_mut();
    }
}

impl<K, V, S, A> HashMap<K, V, S, A>
where
    K: Eq + Hash,
    S: BuildHasher,
    A: Allocator,
{
    /// Reserves capacity for at least `additional` more elements.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn reserve(&mut self, _additional: usize) {}

    /// Tries to reserve capacity for at least `additional` more elements.
    #[inline]
    #[stable(feature = "try_reserve", since = "1.57.0")]
    pub fn try_reserve(&mut self, _additional: usize) -> Result<(), TryReserveError> {
        Ok(())
    }

    /// Shrinks the capacity of the map as much as possible.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn shrink_to_fit(&mut self) {}

    /// Shrinks the capacity of the map with a lower limit.
    #[inline]
    #[stable(feature = "shrink_to", since = "1.56.0")]
    pub fn shrink_to(&mut self, _min_capacity: usize) {}

    #[inline]
    fn find_ptr<Q: ?Sized>(&self, k: &Q) -> *mut (K, V)
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        if self.raw.is_null() {
            return ptr::null_mut();
        }
        if raw::use_direct_lookup::<K, Q, S>() {
            return raw::dget(self.raw, k.to_js_key());
        }
        if raw::use_direct_storage::<K, S>() {
            // Exotic custom `Borrow<LocalType>` lookup against a Tier 1 stdlib-key map.
            let arr = raw::entries(self.raw);
            let n = raw::arr_len(arr);
            let mut i = 0;
            while i < n {
                let p: *mut (K, V) = raw::arr_get(arr, i);
                if unsafe { (*p).0.borrow() == k } {
                    return p;
                }
                i += 1;
            }
            return ptr::null_mut();
        }
        let h = self.hash_builder.hash_one(k);
        let blen = raw::blen(self.raw, h);
        let mut i = 0;
        while i < blen {
            let p: *mut (K, V) = raw::bget(self.raw, h, i);
            if unsafe { (*p).0.borrow() == k } {
                return p;
            }
            i += 1;
        }
        ptr::null_mut()
    }

    #[inline]
    fn find_bucket_slot<Q: ?Sized>(&self, h: u64, k: &Q) -> Option<(usize, *mut (K, V))>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        if self.raw.is_null() {
            return None;
        }
        let blen = raw::blen(self.raw, h);
        let mut i = 0;
        while i < blen {
            let p: *mut (K, V) = raw::bget(self.raw, h, i);
            if unsafe { (*p).0.borrow() == k } {
                return Some((i, p));
            }
            i += 1;
        }
        None
    }

    /// Gets the given key's corresponding entry in the map for in-place manipulation.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn entry(&mut self, key: K) -> Entry<'_, K, V, A> {
        if raw::use_direct_storage::<K, S>() {
            let jk = key.to_js_key();
            let tok = raw::wrap_key(jk);
            if !self.raw.is_null() {
                let p: *mut (K, V) = raw::dget(self.raw, jk);
                if !p.is_null() {
                    return Entry::Occupied(OccupiedEntry::new(self.raw, p, tok, true, 0));
                }
            }
            Entry::Vacant(VacantEntry::new(&mut self.raw, key, tok, true))
        } else {
            let h = self.hash_builder.hash_one(&key);
            let tok = raw::wrap_hash(h);
            if let Some((idx, p)) = self.find_bucket_slot(h, &key) {
                return Entry::Occupied(OccupiedEntry::new(self.raw, p, tok, false, idx));
            }
            Entry::Vacant(VacantEntry::new(&mut self.raw, key, tok, false))
        }
    }

    /// Returns a reference to the value corresponding to the key.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn get<Q: ?Sized>(&self, k: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        let p = self.find_ptr(k);
        if p.is_null() { None } else { Some(unsafe { &(*p).1 }) }
    }

    /// Returns the key-value pair corresponding to the supplied key.
    #[inline]
    #[stable(feature = "map_get_key_value", since = "1.40.0")]
    pub fn get_key_value<Q: ?Sized>(&self, k: &Q) -> Option<(&K, &V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        let p = self.find_ptr(k);
        if p.is_null() { None } else { Some(unsafe { (&(*p).0, &(*p).1) }) }
    }

    /// Attempts to get mutable references to `N` values in the map at once.
    #[inline]
    #[stable(feature = "map_many_mut", since = "1.86.0")]
    pub fn get_disjoint_mut<Q: ?Sized, const N: usize>(
        &mut self,
        ks: [&Q; N],
    ) -> [Option<&mut V>; N]
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        let mut i = 0;
        while i < N {
            let mut j = i + 1;
            while j < N {
                if ks[i] == ks[j] {
                    panic!("duplicate keys");
                }
                j += 1;
            }
            i += 1;
        }
        unsafe { self.get_disjoint_unchecked_mut(ks) }
    }

    /// Attempts to get mutable references to `N` values in the map at once, without validating
    /// that the keys are unique.
    #[inline]
    #[stable(feature = "map_many_mut", since = "1.86.0")]
    pub unsafe fn get_disjoint_unchecked_mut<Q: ?Sized, const N: usize>(
        &mut self,
        ks: [&Q; N],
    ) -> [Option<&mut V>; N]
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        ks.map(|k| {
            let p = self.find_ptr(k);
            if p.is_null() { None } else { Some(unsafe { &mut (*p).1 }) }
        })
    }

    /// Returns `true` if the map contains a value for the specified key.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn contains_key<Q: ?Sized>(&self, k: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        !self.find_ptr(k).is_null()
    }

    /// Returns a mutable reference to the value corresponding to the key.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn get_mut<Q: ?Sized>(&mut self, k: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        let p = self.find_ptr(k);
        if p.is_null() { None } else { Some(unsafe { &mut (*p).1 }) }
    }

    /// Inserts a key-value pair into the map.
    ///
    /// If the map did not have this key present, `None` is returned.
    /// If the map did have this key present, the value is updated, and the old value is returned.
    /// The key is not updated.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        let raw_map = self.ensure_raw();
        if raw::use_direct_storage::<K, S>() {
            let jk = k.to_js_key();
            let existing: *mut (K, V) = raw::dget(raw_map, jk);
            if !existing.is_null() {
                return Some(mem::replace(unsafe { &mut (*existing).1 }, v));
            }
            let p = Box::into_raw(Box::new((k, v)));
            raw::dset(raw_map, jk, p);
            None
        } else {
            let h = self.hash_builder.hash_one(&k);
            if let Some((_, existing)) = self.find_bucket_slot(h, &k) {
                return Some(mem::replace(unsafe { &mut (*existing).1 }, v));
            }
            let p = Box::into_raw(Box::new((k, v)));
            raw::bpush(raw_map, h, p);
            None
        }
    }

    /// Tries to insert a key-value pair into the map, and returns a mutable reference to the value.
    #[inline]
    #[unstable(feature = "map_try_insert", issue = "82766")]
    pub fn try_insert(&mut self, key: K, value: V) -> Result<&mut V, OccupiedError<'_, K, V, A>> {
        if raw::use_direct_storage::<K, S>() {
            let jk = key.to_js_key();
            let tok = raw::wrap_key(jk);
            if !self.raw.is_null() {
                let p: *mut (K, V) = raw::dget(self.raw, jk);
                if !p.is_null() {
                    return Err(OccupiedError {
                        entry: OccupiedEntry::new(self.raw, p, tok, true, 0),
                        key,
                        value,
                    });
                }
            }
            let raw_map = self.ensure_raw();
            let p = Box::into_raw(Box::new((key, value)));
            raw::dset(raw_map, jk, p);
            Ok(unsafe { &mut (*p).1 })
        } else {
            let h = self.hash_builder.hash_one(&key);
            let tok = raw::wrap_hash(h);
            if let Some((idx, p)) = self.find_bucket_slot(h, &key) {
                return Err(OccupiedError {
                    entry: OccupiedEntry::new(self.raw, p, tok, false, idx),
                    key,
                    value,
                });
            }
            let raw_map = self.ensure_raw();
            let p = Box::into_raw(Box::new((key, value)));
            raw::bpush(raw_map, h, p);
            Ok(unsafe { &mut (*p).1 })
        }
    }

    /// Removes a key from the map, returning the value at the key if it was previously in the map.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn remove<Q: ?Sized>(&mut self, k: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        self.remove_entry(k).map(|(_, v)| v)
    }

    /// Removes a key from the map, returning the stored key and value if the key was previously in
    /// the map.
    #[inline]
    #[stable(feature = "hash_map_remove_entry", since = "1.27.0")]
    pub fn remove_entry<Q: ?Sized>(&mut self, k: &Q) -> Option<(K, V)>
    where
        K: Borrow<Q>,
        Q: Hash + Eq,
    {
        if self.raw.is_null() {
            return None;
        }
        if raw::use_direct_lookup::<K, Q, S>() {
            let p: *mut (K, V) = raw::ddel(self.raw, k.to_js_key());
            if p.is_null() { None } else { Some(unsafe { *Box::from_raw(p) }) }
        } else if raw::use_direct_storage::<K, S>() {
            let pairs = raw::pairs(self.raw);
            let total = raw::arr_len(pairs);
            let mut i = 0;
            while i < total {
                let jk: *mut () = raw::arr_get(pairs, i);
                let p: *mut (K, V) = raw::arr_get(pairs, i + 1);
                i += 2;
                if unsafe { (*p).0.borrow() == k } {
                    raw::del_kp(self.raw, jk, p);
                    return Some(unsafe { *Box::from_raw(p) });
                }
            }
            None
        } else {
            let h = self.hash_builder.hash_one(k);
            let (idx, _) = self.find_bucket_slot(h, k)?;
            let p: *mut (K, V) = raw::bdel(self.raw, h, idx);
            if p.is_null() { None } else { Some(unsafe { *Box::from_raw(p) }) }
        }
    }

    /// Replaces an existing key/value entry in-place (used by `HashSet::replace`).
    #[inline]
    pub(super) fn replace_key(&mut self, k: K, v: V) -> Option<K> {
        let raw_map = self.ensure_raw();
        if raw::use_direct_storage::<K, S>() {
            let jk = k.to_js_key();
            let existing: *mut (K, V) = raw::dget(raw_map, jk);
            if !existing.is_null() {
                unsafe {
                    (*existing).1 = v;
                    return Some(mem::replace(&mut (*existing).0, k));
                }
            }
            let p = Box::into_raw(Box::new((k, v)));
            raw::dset(raw_map, jk, p);
            None
        } else {
            let h = self.hash_builder.hash_one(&k);
            if let Some((_, existing)) = self.find_bucket_slot(h, &k) {
                unsafe {
                    (*existing).1 = v;
                    return Some(mem::replace(&mut (*existing).0, k));
                }
            }
            let p = Box::into_raw(Box::new((k, v)));
            raw::bpush(raw_map, h, p);
            None
        }
    }
}
