//! `Entry`, `OccupiedEntry`, `VacantEntry`, and `OccupiedError` for JS-native `HashMap`.

use crate::alloc::{Allocator, Global};
use crate::boxed::Box;
use crate::fmt::{self, Debug};
use crate::marker::PhantomData;
use crate::mem;

use super::super::raw;

/// A view into a single entry in a map, which may either be vacant or occupied.
#[stable(feature = "rust1", since = "1.0.0")]
pub enum Entry<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    /// An occupied entry.
    #[stable(feature = "rust1", since = "1.0.0")]
    Occupied(#[stable(feature = "rust1", since = "1.0.0")] OccupiedEntry<'a, K, V, A>),
    /// A vacant entry.
    #[stable(feature = "rust1", since = "1.0.0")]
    Vacant(#[stable(feature = "rust1", since = "1.0.0")] VacantEntry<'a, K, V, A>),
}

#[stable(feature = "debug_hash_map", since = "1.12.0")]
impl<K: Debug, V: Debug, A: Allocator> Debug for Entry<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Entry::Vacant(ref v) => f.debug_tuple("Entry").field(v).finish(),
            Entry::Occupied(ref o) => f.debug_tuple("Entry").field(o).finish(),
        }
    }
}

/// A view into an occupied entry in a `HashMap`.
#[stable(feature = "rust1", since = "1.0.0")]
pub struct OccupiedEntry<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    raw: *mut (),
    entry: *mut (K, V),
    key_tok: *mut (),
    is_direct: bool,
    bucket_idx: usize,
    _marker: PhantomData<&'a mut (K, V, A)>,
}

#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Send, V: Send, A: Allocator + Send> Send for OccupiedEntry<'_, K, V, A> {}
#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Sync, V: Sync, A: Allocator + Sync> Sync for OccupiedEntry<'_, K, V, A> {}

#[stable(feature = "debug_hash_map", since = "1.12.0")]
impl<K: Debug, V: Debug, A: Allocator> Debug for OccupiedEntry<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedEntry")
            .field("key", self.key())
            .field("value", self.get())
            .finish_non_exhaustive()
    }
}

/// A view into a vacant entry in a `HashMap`.
#[stable(feature = "rust1", since = "1.0.0")]
pub struct VacantEntry<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    raw_slot: &'a mut *mut (),
    key: K,
    key_tok: *mut (),
    is_direct: bool,
    _marker: PhantomData<&'a mut (V, A)>,
}

#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Send, V: Send, A: Allocator + Send> Send for VacantEntry<'_, K, V, A> {}
#[stable(feature = "rust1", since = "1.0.0")]
unsafe impl<K: Sync, V: Sync, A: Allocator + Sync> Sync for VacantEntry<'_, K, V, A> {}

#[stable(feature = "debug_hash_map", since = "1.12.0")]
impl<K: Debug, V, A: Allocator> Debug for VacantEntry<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VacantEntry").field(self.key()).finish()
    }
}

/// The error returned by `HashMap::try_insert` when the key already exists.
#[unstable(feature = "map_try_insert", issue = "82766")]
#[non_exhaustive]
pub struct OccupiedError<
    'a,
    K: 'a,
    V: 'a,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    /// The entry in the map that was already occupied.
    pub entry: OccupiedEntry<'a, K, V, A>,
    /// The key which was not inserted, because the entry was already occupied.
    pub key: K,
    /// The value which was not inserted, because the entry was already occupied.
    pub value: V,
}

#[unstable(feature = "map_try_insert", issue = "82766")]
impl<K: Debug, V: Debug, A: Allocator> Debug for OccupiedError<'_, K, V, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedError")
            .field("key", self.entry.key())
            .field("uninserted_key", &self.key)
            .field("old_value", self.entry.get())
            .field("new_value", &self.value)
            .finish_non_exhaustive()
    }
}

impl<'a, K, V, A: Allocator> Entry<'a, K, V, A> {
    /// Ensures a value is in the entry by inserting the default if empty.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn or_insert(self, default: V) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(default),
        }
    }

    /// Ensures a value is in the entry by inserting the result of the default function if empty.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn or_insert_with<F: FnOnce() -> V>(self, default: F) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(default()),
        }
    }

    /// Ensures a value is in the entry by inserting the result of the fallible default function.
    #[inline]
    #[unstable(feature = "or_try_insert", issue = "140933")]
    pub fn or_try_insert_with<F: FnOnce() -> Result<V, E>, E>(
        self,
        default: F,
    ) -> Result<&'a mut V, E> {
        match self {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => Ok(entry.insert(default()?)),
        }
    }

    /// Ensures a value is in the entry by inserting, if empty, the result of the default function.
    #[inline]
    #[stable(feature = "or_insert_with_key", since = "1.50.0")]
    pub fn or_insert_with_key<F: FnOnce(&K) -> V>(self, default: F) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let value = default(entry.key());
                entry.insert(value)
            }
        }
    }

    /// Fallible variant of `or_insert_with_key`.
    #[inline]
    #[unstable(feature = "or_try_insert", issue = "140933")]
    pub fn or_try_insert_with_key<F: FnOnce(&K) -> Result<V, E>, E>(
        self,
        default: F,
    ) -> Result<&'a mut V, E> {
        match self {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let value = default(entry.key())?;
                Ok(entry.insert(value))
            }
        }
    }

    /// Returns a reference to this entry's key.
    #[inline]
    #[stable(feature = "map_entry_keys", since = "1.10.0")]
    pub fn key(&self) -> &K {
        match *self {
            Entry::Occupied(ref entry) => entry.key(),
            Entry::Vacant(ref entry) => entry.key(),
        }
    }

    /// Provides in-place mutable access to an occupied entry before any potential inserts.
    #[inline]
    #[stable(feature = "entry_and_modify", since = "1.26.0")]
    pub fn and_modify<F>(self, f: F) -> Self
    where
        F: FnOnce(&mut V),
    {
        match self {
            Entry::Occupied(mut entry) => {
                f(entry.get_mut());
                Entry::Occupied(entry)
            }
            Entry::Vacant(entry) => Entry::Vacant(entry),
        }
    }

    /// Sets the value of the entry, and returns an `OccupiedEntry`.
    #[inline]
    #[stable(feature = "entry_insert", since = "1.83.0")]
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V, A> {
        match self {
            Entry::Occupied(mut entry) => {
                entry.insert(value);
                entry
            }
            Entry::Vacant(entry) => entry.insert_entry(value),
        }
    }
}

impl<'a, K, V: Default, A: Allocator> Entry<'a, K, V, A> {
    /// Ensures a value is in the entry by inserting the default value if empty.
    #[inline]
    #[stable(feature = "entry_or_default", since = "1.28.0")]
    pub fn or_default(self) -> &'a mut V {
        match self {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(Default::default()),
        }
    }
}

impl<'a, K, V, A: Allocator> OccupiedEntry<'a, K, V, A> {
    #[inline]
    pub(super) fn new(
        raw: *mut (),
        entry: *mut (K, V),
        key_tok: *mut (),
        is_direct: bool,
        bucket_idx: usize,
    ) -> Self {
        Self { raw, entry, key_tok, is_direct, bucket_idx, _marker: PhantomData }
    }

    /// Gets a reference to the key in the entry.
    #[inline]
    #[stable(feature = "map_entry_keys", since = "1.10.0")]
    pub fn key(&self) -> &K {
        unsafe { &(*self.entry).0 }
    }

    #[inline]
    pub(crate) fn into_mut_key(self) -> &'a K {
        unsafe { &(*self.entry).0 }
    }

    /// Takes ownership of the key and value from the map.
    #[inline]
    #[stable(feature = "map_entry_recover_keys2", since = "1.12.0")]
    pub fn remove_entry(self) -> (K, V) {
        if self.is_direct {
            let _: *mut (K, V) = raw::ddel_tok(self.raw, self.key_tok);
        } else {
            let _: *mut (K, V) = raw::bdel_tok(self.raw, self.key_tok, self.bucket_idx);
        }
        unsafe { *Box::from_raw(self.entry) }
    }

    /// Gets a reference to the value in the entry.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn get(&self) -> &V {
        unsafe { &(*self.entry).1 }
    }

    /// Gets a mutable reference to the value in the entry.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn get_mut(&mut self) -> &mut V {
        unsafe { &mut (*self.entry).1 }
    }

    /// Converts the `OccupiedEntry` into a mutable reference to the value in the entry.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn into_mut(self) -> &'a mut V {
        unsafe { &mut (*self.entry).1 }
    }

    /// Sets the value of the entry, and returns the entry's old value.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn insert(&mut self, value: V) -> V {
        mem::replace(unsafe { &mut (*self.entry).1 }, value)
    }

    /// Takes the value out of the entry, and returns it.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn remove(self) -> V {
        self.remove_entry().1
    }
}

impl<'a, K, V, A: Allocator> VacantEntry<'a, K, V, A> {
    #[inline]
    pub(super) fn new(
        raw_slot: &'a mut *mut (),
        key: K,
        key_tok: *mut (),
        is_direct: bool,
    ) -> Self {
        Self { raw_slot, key, key_tok, is_direct, _marker: PhantomData }
    }

    /// Gets a reference to the key that would be used when inserting a value.
    #[inline]
    #[stable(feature = "map_entry_keys", since = "1.10.0")]
    pub fn key(&self) -> &K {
        &self.key
    }

    /// Take ownership of the key.
    #[inline]
    #[stable(feature = "map_entry_recover_keys2", since = "1.12.0")]
    pub fn into_key(self) -> K {
        self.key
    }

    /// Sets the value of the entry with the `VacantEntry`'s key, and returns a mutable reference.
    #[inline]
    #[stable(feature = "rust1", since = "1.0.0")]
    pub fn insert(self, value: V) -> &'a mut V {
        self.insert_entry(value).into_mut()
    }

    /// Sets the value of the entry with the `VacantEntry`'s key, and returns an `OccupiedEntry`.
    #[inline]
    #[stable(feature = "entry_insert", since = "1.83.0")]
    pub fn insert_entry(self, value: V) -> OccupiedEntry<'a, K, V, A> {
        if self.raw_slot.is_null() {
            *self.raw_slot = raw::new();
        }
        let raw_map = *self.raw_slot;
        let ptr = Box::into_raw(Box::new((self.key, value)));
        let bucket_idx = if self.is_direct {
            raw::dset_tok(raw_map, self.key_tok, ptr);
            0
        } else {
            raw::bpush_tok(raw_map, self.key_tok, ptr)
        };
        OccupiedEntry::new(raw_map, ptr, self.key_tok, self.is_direct, bucket_idx)
    }
}
