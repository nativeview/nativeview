//! Typed `#[repr(transparent)]` domain handles, compile-time `XXH64` typed keys,
//! identity hasher for pre-hashed keys, and target-adaptive shared ownership aliases.

use core::any::Any;
use core::fmt;
use core::hash::{BuildHasher, Hasher};
use core::marker::PhantomData;
use core::mem::{align_of, size_of};
use core::num::NonZeroU32;

use nativeview_codec::{ByteReader, ByteSink, CodecError, NvCodec, NvDecode, NvEncode};
use nativeview_hash::{const_id, xxh64, Xxh64Hasher};
use nativeview_crdt::OpId;

/// Domain-separated seed for compile-time [`RoomId`] hashing.
pub const ROOM_ID_SEED: u64 = const_id("nv.sync.room_id");

/// Domain-separated seed for compile-time [`StateKey`] hashing.
pub const STATE_KEY_SEED: u64 = const_id("nv.sync.state_key");

/// Domain-separated seed for [`StateKey::orset`] namespace addressing.
pub const ORSET_KEY_SEED: u64 = const_id("nv.sync.orset_key");

/// Domain-separated seed for [`SyncKeyScope::at`] per-item key derivation.
const SCOPED_ITEM_SEED: u64 = const_id("nv.sync.scoped_item");

/// Target-adaptive `Send` marker (`Send` on native, unconstrained on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + ?Sized> MaybeSend for T {}

/// Target-adaptive `Send` marker (`Send` on native, unconstrained on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T: ?Sized> MaybeSend for T {}

/// Target-adaptive `Sync` marker (`Sync` on native, unconstrained on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub trait MaybeSync: Sync {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Sync + ?Sized> MaybeSync for T {}

/// Target-adaptive `Sync` marker (`Sync` on native, unconstrained on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub trait MaybeSync {}
#[cfg(target_arch = "wasm32")]
impl<T: ?Sized> MaybeSync for T {}

/// Reference-counted shared pointer (`Arc<T>` on native, `Rc<T>` on `wasm32`).
#[cfg(not(target_arch = "wasm32"))]
pub type Shared<T> = std::sync::Arc<T>;

/// Reference-counted shared pointer (`Arc<T>` on native, `Rc<T>` on `wasm32`).
#[cfg(target_arch = "wasm32")]
pub type Shared<T> = std::rc::Rc<T>;

#[cfg(not(target_arch = "wasm32"))]
type SharedAnyInner = std::sync::Arc<dyn Any + Send + Sync>;

#[cfg(target_arch = "wasm32")]
type SharedAnyInner = std::rc::Rc<dyn Any>;

/// Type-erased shared value handle used for typed LWW/presence snapshot caches.
#[derive(Clone)]
pub struct SharedAny(SharedAnyInner);

impl SharedAny {
    #[inline]
    pub(crate) fn from_shared<T: MaybeSend + MaybeSync + 'static>(val: Shared<T>) -> Self {
        Self(val)
    }

    #[inline]
    pub(crate) fn downcast<T: MaybeSend + MaybeSync + 'static>(&self) -> Option<Shared<T>> {
        Shared::clone(&self.0).downcast::<T>().ok()
    }
}

/// Compile-time or runtime 64-bit room identifier derived via canonical `XXH64`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct RoomId(
    /// Raw 64-bit `XXH64` room identifier.
    pub u64,
);

impl RoomId {
    /// Zero sentinel [`RoomId`].
    pub const ZERO: Self = Self(0);

    /// Computes a deterministic `RoomId` from `name` at compile time (`xxh64`).
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(xxh64(name.as_bytes(), ROOM_ID_SEED))
    }

    /// Wraps a raw 64-bit room identifier.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying raw `u64` identifier.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "room:{:016x}", self.0)
    }
}

/// 64-bit state slot identifier addressing a CRDT register, list, set, or counter inside a
/// [`crate::SyncDoc`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct StateKey(
    /// Raw 64-bit `XXH64` state slot identifier.
    pub u64,
);

impl StateKey {
    /// Zero sentinel [`StateKey`].
    pub const ZERO: Self = Self(0);

    /// Computes a deterministic `StateKey` from `name` at compile time (`xxh64`).
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(xxh64(name.as_bytes(), STATE_KEY_SEED))
    }

    /// Computes a deterministic `StateKey` from raw bytes (`xxh64`) without UTF-8 validation.
    #[inline]
    pub const fn of_bytes(bytes: &[u8]) -> Self {
        Self(xxh64(bytes, STATE_KEY_SEED))
    }

    /// Maps a CRDT wire triple `(namespace, entity_id, field_id)` to a canonical [`StateKey`].
    ///
    /// When `namespace == 0 && field_id == 0`, returns `StateKey(entity_id)` directly so
    /// unscoped keys (`StateKey::of("doc.title")`) round-trip cleanly across `CrdtRecord`
    /// without double hashing.
    #[inline]
    pub const fn scoped(namespace: u16, entity_id: u64, field_id: u16) -> Self {
        if namespace == 0 && field_id == 0 {
            return Self(entity_id);
        }
        let mut h = Xxh64Hasher::new(STATE_KEY_SEED);
        h.update(&namespace.to_le_bytes());
        h.update_u64(entity_id);
        h.update(&field_id.to_le_bytes());
        Self(h.digest())
    }

    /// Canonical [`StateKey`] for an `OrSet` namespace (`CrdtRecord::OrSet*` addresses sets
    /// solely by `namespace: u16`).
    #[inline]
    pub const fn orset(namespace: u16) -> Self {
        let mut h = Xxh64Hasher::new(ORSET_KEY_SEED);
        h.update(&namespace.to_le_bytes());
        Self(h.digest())
    }

    /// Wraps a raw 64-bit state key.
    #[inline]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying raw `u64` state key.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for StateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "key:{:016x}", self.0)
    }
}

/// Dense index into [`crate::SyncDoc`]'s hot (`SyncSlotMeta`) and cold (`SyncSlotPayload`) slabs.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, NvCodec)]
pub struct SyncSlotId(
    /// Raw 0-based dense slab index.
    pub u32,
);

impl SyncSlotId {
    /// Creates a [`SyncSlotId`] from a 0-based slab index.
    #[inline]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` slab index.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the slab index as `usize` for slice indexing.
    #[inline]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Display for SyncSlotId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "slot:{}", self.0)
    }
}

/// Non-zero transport peer session identifier (wraps `NvWireHelloAck::session_id`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(NonZeroU32);

impl SessionId {
    /// Constructs a [`SessionId`], returning `None` for the invalid sentinel `0`.
    #[inline]
    pub const fn new(raw: u32) -> Option<Self> {
        match NonZeroU32::new(raw) {
            Some(nz) => Some(Self(nz)),
            None => None,
        }
    }

    /// Wraps an already-validated [`NonZeroU32`] session identifier.
    #[inline]
    pub const fn from_non_zero(nz: NonZeroU32) -> Self {
        Self(nz)
    }

    /// Returns the inner [`NonZeroU32`] session identifier.
    #[inline]
    pub const fn get(self) -> NonZeroU32 {
        self.0
    }

    /// Returns the underlying non-zero `u32` value.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0.get()
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session:{}", self.0.get())
    }
}

impl NvEncode for SessionId {
    #[inline]
    fn encode<W: ByteSink + ?Sized>(&self, w: &mut W) -> Result<(), CodecError> {
        w.put_u32(self.0.get())
    }
}

impl NvDecode for SessionId {
    const MIN_ENCODED_BYTES: usize = 4;

    #[inline]
    fn decode(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        let raw = r.read_u32()?;
        Self::new(raw).ok_or(CodecError::BadEnum {
            ty: "SessionId",
            raw: 0,
        })
    }
}

/// Typed compile-time handle for a synced LWW register holding values of type `T`.
pub struct SyncKey<T> {
    key: StateKey,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Copy for SyncKey<T> {}
impl<T> Clone for SyncKey<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for SyncKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SyncKey").field(&self.key).finish()
    }
}

impl<T> PartialEq for SyncKey<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T> Eq for SyncKey<T> {}

impl<T> SyncKey<T> {
    /// Derives a typed [`SyncKey<T>`] from `name` at compile time via `XXH64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self {
            key: StateKey::of(name),
            _marker: PhantomData,
        }
    }

    /// Wraps an existing untyped [`StateKey`] as a typed [`SyncKey<T>`].
    #[inline]
    pub const fn from_state_key(key: StateKey) -> Self {
        Self {
            key,
            _marker: PhantomData,
        }
    }

    /// Returns the underlying untyped [`StateKey`].
    #[inline]
    pub const fn state_key(self) -> StateKey {
        self.key
    }
}

/// Typed compile-time handle for a synced RGA ordered list holding items of type `T`.
pub struct SyncListKey<T> {
    key: StateKey,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Copy for SyncListKey<T> {}
impl<T> Clone for SyncListKey<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for SyncListKey<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SyncListKey").field(&self.key).finish()
    }
}

impl<T> PartialEq for SyncListKey<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T> Eq for SyncListKey<T> {}

impl<T> SyncListKey<T> {
    /// Derives a typed [`SyncListKey<T>`] from `name` at compile time via `XXH64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self {
            key: StateKey::of(name),
            _marker: PhantomData,
        }
    }

    /// Returns the underlying untyped [`StateKey`].
    #[inline]
    pub const fn state_key(self) -> StateKey {
        self.key
    }
}

/// Typed compile-time key prefix for deriving per-item [`SyncKey<T>`]s keyed by [`OpId`].
pub struct SyncKeyScope<T> {
    base: StateKey,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Copy for SyncKeyScope<T> {}
impl<T> Clone for SyncKeyScope<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for SyncKeyScope<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SyncKeyScope").field(&self.base).finish()
    }
}

impl<T> SyncKeyScope<T> {
    /// Derives a typed [`SyncKeyScope<T>`] prefix from `name` at compile time via `XXH64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self {
            base: StateKey::of(name),
            _marker: PhantomData,
        }
    }

    /// Derives a collision-resistant per-item [`SyncKey<T>`] for `item_id`.
    #[inline]
    pub const fn at(self, item_id: OpId) -> SyncKey<T> {
        let mut h = Xxh64Hasher::new(SCOPED_ITEM_SEED);
        h.update_u64(self.base.raw());
        h.update_u64(item_id.peer.as_u64());
        h.update_u64(item_id.seq);
        SyncKey::from_state_key(StateKey::from_raw(h.digest()))
    }
}

/// Typed compile-time handle for a synced `PnCounter`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyncCounterKey(StateKey);

impl SyncCounterKey {
    /// Derives a [`SyncCounterKey`] from `name` at compile time via `XXH64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(StateKey::of(name))
    }

    /// Returns the underlying untyped [`StateKey`].
    #[inline]
    pub const fn state_key(self) -> StateKey {
        self.0
    }
}

/// Typed compile-time handle for a synced text ([`nativeview_crdt::TextSeq`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SyncTextKey(StateKey);

impl SyncTextKey {
    /// Derives a [`SyncTextKey`] from `name` at compile time via `XXH64`.
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(StateKey::of(name))
    }

    /// Wraps an untyped [`StateKey`], for example one per block of a document.
    #[inline]
    pub const fn from_state_key(key: StateKey) -> Self {
        Self(key)
    }

    /// Returns the underlying untyped [`StateKey`].
    #[inline]
    pub const fn state_key(self) -> StateKey {
        self.0
    }
}

#[inline]
const fn mix64(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Per-instance CSPRNG-seeded SplitMix64 mixer for `StateKey`, `RoomId`, `PeerId`, and `SessionId`
/// hash maps: prevents crafted wire-key HashDoS while staying branchless and zero-allocation.
pub struct SeededKeyHasher {
    state: u64,
    seed: u64,
}

impl Hasher for SeededKeyHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.state = mix64(self.state ^ xxh64(bytes, self.seed));
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.state = mix64(self.state ^ u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.state = mix64(self.state ^ u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.state = mix64(self.state ^ u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.state = mix64(self.state ^ i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.state = mix64(self.state ^ (i as u64));
    }
}

/// `BuildHasher` creating per-instance CSPRNG-seeded [`SeededKeyHasher`] instances.
#[derive(Debug, Clone, Copy)]
pub struct SeededKeyBuildHasher {
    seed: u64,
}

impl SeededKeyBuildHasher {
    /// Draws a fresh per-instance random seed via `std::collections::hash_map::RandomState`.
    #[inline]
    pub fn new_random() -> Self {
        let seed = std::collections::hash_map::RandomState::new().hash_one(0x517C_C1B7_2722_0A95u64);
        Self { seed }
    }
}

impl Default for SeededKeyBuildHasher {
    #[inline]
    fn default() -> Self {
        Self::new_random()
    }
}

impl BuildHasher for SeededKeyBuildHasher {
    type Hasher = SeededKeyHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        SeededKeyHasher {
            state: self.seed,
            seed: self.seed,
        }
    }
}

const _: () = {
    assert!(size_of::<RoomId>() == 8 && align_of::<RoomId>() == align_of::<u64>());
    assert!(size_of::<StateKey>() == 8 && align_of::<StateKey>() == align_of::<u64>());
    assert!(size_of::<SyncSlotId>() == 4 && align_of::<SyncSlotId>() == align_of::<u32>());
    assert!(size_of::<SessionId>() == 4 && align_of::<SessionId>() == align_of::<u32>());
    assert!(size_of::<Option<SessionId>>() == 4 && align_of::<Option<SessionId>>() == align_of::<u32>());
};
