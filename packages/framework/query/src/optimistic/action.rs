//! [`ActionKey`] concurrency/scoping identifier and [`OptimisticAction`] declaration trait.

use core::hash::{Hash, Hasher};

use nativeview_hash::{xxh64, Xxh64Hasher};
use nativeview_rpc::{Action, CborCodec, Procedure};

use crate::entity::{EntityId, RecordKey};

use super::tx::OptimisticTx;

const ACTION_KEY_SEED: u64 = 0x4E56_4143_544B_4559; // "NVACTKEY"
const ACTION_KEY_RECORD_SEED: u64 = 0x4E56_4143_5452_4543; // "NVACTREC"

/// Compact 64-bit scope key identifying which item, record, or bucket an optimistic action
/// targets (used for per-key pending states and concurrency grouping).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ActionKey(pub u64);

impl ActionKey {
    /// Sentinel key representing the global/unscoped bucket (`0`).
    pub const ALL: Self = Self(0);

    /// Wraps a raw 64-bit key value directly.
    #[inline]
    pub const fn from_u64(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying `u64` value.
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Computes a deterministic `xxh64` [`ActionKey`] from a string slice at compile or run time.
    #[inline]
    pub const fn from_str(s: &str) -> Self {
        let h = xxh64(s.as_bytes(), ACTION_KEY_SEED);
        Self(if h == 0 { 1 } else { h })
    }

    /// Computes a collision-resistant length-delimited `xxh64` [`ActionKey`] for a `(table, id)`
    /// relational record pair with zero heap allocations.
    #[inline]
    pub fn record(table: &str, id: &str) -> Self {
        let mut h = Xxh64Hasher::new(ACTION_KEY_RECORD_SEED);
        h.update(&(table.len() as u64).to_le_bytes());
        h.update(table.as_bytes());
        h.update(&[0x1F]);
        h.update(&(id.len() as u64).to_le_bytes());
        h.update(id.as_bytes());
        let v = h.digest();
        Self(if v == 0 { 1 } else { v })
    }

    /// Computes a deterministic `xxh64` [`ActionKey`] for any [`Hash`] value with zero heap
    /// allocations.
    #[inline]
    pub fn of<K: Hash + ?Sized>(key: &K) -> Self {
        let mut h = Xxh64Hasher::new(ACTION_KEY_SEED);
        key.hash(&mut h);
        let v = h.finish();
        Self(if v == 0 { 1 } else { v })
    }
}

impl From<u64> for ActionKey {
    #[inline]
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<i64> for ActionKey {
    #[inline]
    fn from(value: i64) -> Self {
        Self(value as u64)
    }
}

impl From<u32> for ActionKey {
    #[inline]
    fn from(value: u32) -> Self {
        Self(u64::from(value))
    }
}

impl From<&str> for ActionKey {
    #[inline]
    fn from(value: &str) -> Self {
        Self::from_str(value)
    }
}

impl From<&EntityId> for ActionKey {
    #[inline]
    fn from(value: &EntityId) -> Self {
        Self::from_str(value.as_str())
    }
}

impl From<&RecordKey> for ActionKey {
    #[inline]
    fn from(value: &RecordKey) -> Self {
        Self::record(&value.table, value.id.as_str())
    }
}

/// Optional trait implemented on RPC [`Action`] procedures to declare their default [`ActionKey`]
/// scope and synchronous optimistic updates for both [`OptimisticTx`] (query cache) and
/// [`crate::entity::EntityOptimisticTx`] (normalized entity store).
pub trait OptimisticAction<C = CborCodec>: Procedure<Effect = Action> {
    /// Returns the concurrency/scoping [`ActionKey`] for `args` (defaults to [`ActionKey::ALL`]).
    #[inline]
    fn action_key(_args: &Self::Args) -> ActionKey {
        ActionKey::ALL
    }

    /// Records optimistic patches against cached queries before dispatching the action RPC.
    #[inline]
    fn apply_optimistic(_args: &Self::Args, _tx: &mut OptimisticTx<'_, C>) {}

    /// Records optimistic patches against [`crate::entity::EntityStore`] before dispatching the
    /// action RPC.
    #[inline]
    fn apply_entity_optimistic(
        _args: &Self::Args,
        _tx: &mut crate::entity::EntityOptimisticTx<'_>,
    ) {
    }

    /// Optional post-success hook invoked with the authoritative server `output` BEFORE retiring
    /// this action's [`crate::entity::EntityStore`] optimistic overlays, enabling zero-flicker
    /// server-truth commits and atomic `tmp:` ID promotion.
    #[inline]
    fn on_settled(
        _args: &Self::Args,
        _output: &Self::Output,
        _entities: &crate::entity::EntityStore,
    ) {
    }
}
