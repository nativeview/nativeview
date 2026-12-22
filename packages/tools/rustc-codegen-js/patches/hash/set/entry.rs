//! `Entry`, `OccupiedEntry`, and `VacantEntry` for JS-native `HashSet`.

use crate::alloc::{Allocator, Global};
use crate::fmt::{self, Debug};
use crate::hash::{BuildHasher, Hash, RandomState};
use crate::marker::PhantomData;

use super::super::map;

/// A view into a single entry in a set, which may either be vacant or occupied.
#[unstable(feature = "hash_set_entry", issue = "60896")]
pub enum Entry<
    'a,
    T: 'a,
    S = RandomState,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    /// An occupied entry.
    Occupied(OccupiedEntry<'a, T, S, A>),
    /// A vacant entry.
    Vacant(VacantEntry<'a, T, S, A>),
}

#[unstable(feature = "hash_set_entry", issue = "60896")]
impl<T: Debug, S, A: Allocator> Debug for Entry<'_, T, S, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Entry::Vacant(ref v) => f.debug_tuple("Entry").field(v).finish(),
            Entry::Occupied(ref o) => f.debug_tuple("Entry").field(o).finish(),
        }
    }
}

/// A view into an occupied entry in a `HashSet`.
#[unstable(feature = "hash_set_entry", issue = "60896")]
pub struct OccupiedEntry<
    'a,
    T: 'a,
    S = RandomState,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    inner: map::OccupiedEntry<'a, T, (), A>,
    _marker: PhantomData<S>,
}

#[unstable(feature = "hash_set_entry", issue = "60896")]
impl<T: Debug, S, A: Allocator> Debug for OccupiedEntry<'_, T, S, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OccupiedEntry").field("value", self.get()).finish_non_exhaustive()
    }
}

/// A view into a vacant entry in a `HashSet`.
#[unstable(feature = "hash_set_entry", issue = "60896")]
pub struct VacantEntry<
    'a,
    T: 'a,
    S = RandomState,
    #[unstable(feature = "allocator_ext", issue = "163177", implied_by = "allocator_api")] A: Allocator = Global,
> {
    inner: map::VacantEntry<'a, T, (), A>,
    _marker: PhantomData<S>,
}

#[unstable(feature = "hash_set_entry", issue = "60896")]
impl<T: Debug, S, A: Allocator> Debug for VacantEntry<'_, T, S, A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VacantEntry").field(self.get()).finish()
    }
}

impl<'a, T, S, A: Allocator> Entry<'a, T, S, A> {
    #[inline]
    pub(super) fn from_map_entry(entry: map::Entry<'a, T, (), A>) -> Self {
        match entry {
            map::Entry::Occupied(inner) => Entry::Occupied(OccupiedEntry { inner, _marker: PhantomData }),
            map::Entry::Vacant(inner) => Entry::Vacant(VacantEntry { inner, _marker: PhantomData }),
        }
    }

    /// Sets the value of the entry, and returns an `OccupiedEntry`.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn insert(self) -> OccupiedEntry<'a, T, S, A>
    where
        T: Hash,
        S: BuildHasher,
    {
        match self {
            Entry::Occupied(entry) => entry,
            Entry::Vacant(entry) => OccupiedEntry {
                inner: entry.inner.insert_entry(()),
                _marker: PhantomData,
            },
        }
    }

    /// Ensures a value is in the entry by inserting if it was vacant.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn or_insert(self)
    where
        T: Hash,
        S: BuildHasher,
    {
        if let Entry::Vacant(entry) = self {
            entry.insert();
        }
    }

    /// Returns a reference to this entry's value.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn get(&self) -> &T {
        match *self {
            Entry::Occupied(ref entry) => entry.get(),
            Entry::Vacant(ref entry) => entry.get(),
        }
    }
}

impl<T, S, A: Allocator> OccupiedEntry<'_, T, S, A> {
    /// Gets a reference to the value in the entry.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn get(&self) -> &T {
        self.inner.key()
    }

    /// Takes the value out of the entry, and returns it.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn remove(self) -> T {
        self.inner.remove_entry().0
    }
}

impl<T, S, A: Allocator> VacantEntry<'_, T, S, A> {
    /// Gets a reference to the value that would be used when inserting through the `VacantEntry`.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn get(&self) -> &T {
        self.inner.key()
    }

    /// Take ownership of the value.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn into_value(self) -> T {
        self.inner.into_key()
    }

    /// Sets the value of the entry with the `VacantEntry`'s value.
    #[inline]
    #[unstable(feature = "hash_set_entry", issue = "60896")]
    pub fn insert(self)
    where
        T: Hash,
        S: BuildHasher,
    {
        self.inner.insert(());
    }
}
