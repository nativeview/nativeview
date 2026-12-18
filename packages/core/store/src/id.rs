//! Strongly typed generational node, dense slot index, table-set, and resource identities.

use core::marker::PhantomData;
use core::ops::{Index, IndexMut};
use core::sync::atomic::{AtomicU64, Ordering};

pub use nativeview_abi::{NodeId, NodeIndex};

use crate::table::TableSlot;

/// Bitset of attached table slots on a node (up to 128 tables).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TableSet(pub u128);

impl TableSet {
    /// Empty bitset with no attached tables.
    pub const EMPTY: Self = Self(0);

    /// The set of `slots`.
    #[inline]
    pub const fn of<const N: usize>(slots: [TableSlot; N]) -> Self {
        let mut bits = 0;
        let mut i = 0;
        while i < N {
            bits |= slots[i].bit();
            i += 1;
        }
        Self(bits)
    }

    /// Returns the raw 128-bit table-slot bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u128 {
        self.0
    }

    /// Returns `true` if no table slots are set.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if `slot` is present in this set.
    #[inline(always)]
    pub const fn contains(self, slot: TableSlot) -> bool {
        (self.0 & slot.bit()) != 0
    }

    /// Returns `true` if `self` and `other` share at least one table slot.
    #[inline(always)]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Sets the bit for `slot`.
    #[inline(always)]
    pub fn insert(&mut self, slot: TableSlot) {
        self.0 |= slot.bit();
    }

    /// Clears the bit for `slot`.
    #[inline(always)]
    pub fn remove(&mut self, slot: TableSlot) {
        self.0 &= !slot.bit();
    }

    /// Iterates every set [`TableSlot`] in ascending slot order.
    #[inline]
    pub const fn iter_slots(self) -> TableSetIter {
        TableSetIter(self.0)
    }
}

/// Zero-allocation iterator over set bits in a [`TableSet`].
#[derive(Debug, Clone, Copy)]
pub struct TableSetIter(u128);

impl Iterator for TableSetIter {
    type Item = TableSlot;

    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.0 == 0 {
            return None;
        }
        let tz = self.0.trailing_zeros() as u8;
        self.0 &= self.0 - 1;
        Some(TableSlot(tz))
    }
}

/// Trait for dense `u32`-backed index newtypes usable with [`IndexVec`].
pub trait Idx: Copy {
    /// Converts this index into a `usize` slice offset.
    fn as_usize(self) -> usize;
    /// Constructs an index from a `usize` slice offset.
    fn from_usize(v: usize) -> Self;
}

impl Idx for NodeIndex {
    #[inline(always)]
    fn as_usize(self) -> usize {
        self.0 as usize
    }

    #[inline(always)]
    fn from_usize(v: usize) -> Self {
        Self(v as u32)
    }
}

/// Lightweight typed `Vec<T>` indexed exclusively by `I` (zero runtime overhead).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexVec<I: Idx, T> {
    raw: Vec<T>,
    _marker: PhantomData<fn() -> I>,
}

impl<I: Idx, T> Default for IndexVec<I, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: Idx, T> IndexVec<I, T> {
    /// Creates an empty [`IndexVec`] without allocating.
    #[inline]
    pub const fn new() -> Self {
        Self {
            raw: Vec::new(),
            _marker: PhantomData,
        }
    }

    /// Wraps an existing `Vec<T>` as a typed [`IndexVec`].
    #[inline]
    pub fn from_vec(raw: Vec<T>) -> Self {
        Self {
            raw,
            _marker: PhantomData,
        }
    }

    /// Returns the number of elements in the vector.
    #[inline(always)]
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// Returns `true` if the vector contains no elements.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// Returns a shared reference to the element at `idx`, or `None` if out of bounds.
    #[inline(always)]
    pub fn get(&self, idx: I) -> Option<&T> {
        self.raw.get(idx.as_usize())
    }

    /// Returns a mutable reference to the element at `idx`, or `None` if out of bounds.
    #[inline(always)]
    pub fn get_mut(&mut self, idx: I) -> Option<&mut T> {
        self.raw.get_mut(idx.as_usize())
    }

    /// Reserves capacity for at least `additional` more elements.
    #[inline]
    pub fn reserve(&mut self, additional: usize) {
        self.raw.reserve(additional);
    }

    /// Returns the total allocated capacity in elements.
    #[inline]
    pub fn capacity(&self) -> usize {
        self.raw.capacity()
    }

    /// Fallibly reserves capacity for at least `additional` more elements.
    #[inline]
    pub fn try_reserve(
        &mut self,
        additional: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        self.raw.try_reserve(additional)
    }

    /// Fallibly reserves exact capacity for `additional` more elements.
    #[inline]
    pub fn try_reserve_exact(
        &mut self,
        additional: usize,
    ) -> Result<(), std::collections::TryReserveError> {
        self.raw.try_reserve_exact(additional)
    }

    /// Appends `value` and returns its newly assigned typed index.
    #[inline]
    pub fn push(&mut self, value: T) -> I {
        let idx = I::from_usize(self.raw.len());
        self.raw.push(value);
        idx
    }

    /// Resizes the vector to `new_len`, filling new slots with clones of `value`.
    #[inline]
    pub fn resize(&mut self, new_len: usize, value: T)
    where
        T: Clone,
    {
        self.raw.resize(new_len, value);
    }

    /// Truncates the vector to at most `len` elements.
    #[inline]
    pub fn truncate(&mut self, len: usize) {
        self.raw.truncate(len);
    }

    /// Returns the underlying elements as a contiguous slice.
    #[inline(always)]
    pub fn as_slice(&self) -> &[T] {
        &self.raw
    }

    /// Returns the underlying elements as a mutable contiguous slice.
    #[inline(always)]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.raw
    }
}

impl<I: Idx, T> Index<I> for IndexVec<I, T> {
    type Output = T;

    #[inline(always)]
    fn index(&self, idx: I) -> &Self::Output {
        &self.raw[idx.as_usize()]
    }
}

impl<I: Idx, T> IndexMut<I> for IndexVec<I, T> {
    #[inline(always)]
    fn index_mut(&mut self, idx: I) -> &mut Self::Output {
        &mut self.raw[idx.as_usize()]
    }
}

/// Generational handle of a variable-length flat blob in [`crate::ResourceStore`].
///
/// Layout matches [`NodeId`]: low 24 bits hold the dense slot index (`1..=MAX_INDEX`; slot `0` is
/// reserved) and high 8 bits hold the wrap-around generation counter so recycled slots never alias
/// stale handles (ABA protection). Raw `0` means "none".
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct ResourceId(pub u32);

impl ResourceId {
    /// Null sentinel indicating no resource is attached.
    pub const NONE: Self = Self(0);
    /// Bitmask selecting the 24-bit dense slot index.
    pub const INDEX_MASK: u32 = 0x00FF_FFFF;
    /// Maximum valid slot index (`16,777,215` concurrent live resources per surface).
    pub const MAX_INDEX: u32 = Self::INDEX_MASK;
    /// Generation no [`crate::ResourceStore`] ever assigns: it marks the resources a surface
    /// runtime publishes on its own (the animated border shapes of publish-time overrides), so
    /// their ids never collide with store resources, local or wire-defined.
    pub const PUBLISHED_GENERATION: u8 = u8::MAX;

    /// Packs a 24-bit dense slot `index` and 8-bit `generation` into a [`ResourceId`].
    #[inline(always)]
    pub const fn new(index: u32, generation: u8) -> Self {
        Self((index & Self::INDEX_MASK) | ((generation as u32) << 24))
    }

    /// Returns the raw packed `u32` representation.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Extracts the 24-bit dense slot index.
    #[inline(always)]
    pub const fn index(self) -> usize {
        (self.0 & Self::INDEX_MASK) as usize
    }

    /// Extracts the 8-bit ABA generation counter.
    #[inline(always)]
    pub const fn generation(self) -> u8 {
        (self.0 >> 24) as u8
    }

    /// The generation after `generation` for a recycled store slot, skipping
    /// [`Self::PUBLISHED_GENERATION`].
    #[inline(always)]
    pub const fn next_generation(generation: u8) -> u8 {
        let next = generation.wrapping_add(1);
        if next == Self::PUBLISHED_GENERATION { 0 } else { next }
    }

    /// Returns `true` if this handle is [`Self::NONE`] (`0`).
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Atomically allocates the next non-zero `u64` identifier, skipping `0` on wrap-around.
#[inline]
pub fn next_nonzero_u64(counter: &AtomicU64) -> u64 {
    loop {
        let prev = counter.fetch_add(1, Ordering::Relaxed);
        if prev != 0 {
            return prev;
        }
    }
}
