//! Process-wide generational token table behind every opaque `*_ctx` the router hands to C.
//!
//! A token is an integer, never a pointer to heap memory, so a stale worker thread that calls back
//! after its owner is gone resolves to nothing instead of freed memory.

use std::sync::RwLock;

use nativeview_abi::sink::{decode_gen_slot_id, encode_gen_slot_id};

#[cfg(target_pointer_width = "64")]
const SLOT_BITS: u32 = 20;
#[cfg(not(target_pointer_width = "64"))]
const SLOT_BITS: u32 = 14;

/// Tokens number slots from 1, so the all-ones slot is the last usable one.
const MAX_SLOTS: usize = (1 << SLOT_BITS) - 1;
/// Generations fill the rest of a pointer-sized token.
const MAX_GENERATION: u64 = (usize::MAX >> SLOT_BITS) as u64;

struct Slot<T> {
    generation: u64,
    value: Option<T>,
}

/// Maps nonzero pointer-sized tokens to values of `T`; a removed token never resolves again until
/// its slot has been reused `MAX_GENERATION` times.
pub(super) struct TokenTable<T> {
    slots: RwLock<Vec<Slot<T>>>,
}

impl<T> TokenTable<T> {
    pub(super) fn new() -> Self {
        let slots = RwLock::new(Vec::new());
        // Prime OS rwlock storage eagerly so hot-path lookups allocate 0 bytes.
        drop(slots.read());
        Self { slots }
    }

    /// Stores the value `make` builds for its own token, reusing a free slot when there is one.
    /// `make` runs under the write lock: it must not use this table or call into C.
    pub(super) fn insert_with(&self, make: impl FnOnce(usize) -> T) -> usize {
        let mut slots = self.slots.write().unwrap_or_else(|e| e.into_inner());
        let idx = slots.iter().position(|s| s.value.is_none()).unwrap_or_else(|| {
            assert!(slots.len() < MAX_SLOTS, "RuntimeHostRouter: token table exhausted");
            slots.push(Slot { generation: 0, value: None });
            slots.len() - 1
        });
        let slot = &mut slots[idx];
        slot.generation = slot.generation % MAX_GENERATION + 1;
        let token = encode_gen_slot_id::<SLOT_BITS>(idx, slot.generation) as usize;
        slot.value = Some(make(token));
        token
    }

    /// Runs `f` on the value of a live `token` under the read lock (0 allocations). `f` must not add
    /// or remove tokens or call into C.
    #[inline]
    pub(super) fn with<R>(&self, token: usize, f: impl FnOnce(&T) -> R) -> Option<R> {
        let (idx, generation) = decode_gen_slot_id::<SLOT_BITS>(token as u64)?;
        let slots = self.slots.read().unwrap_or_else(|e| e.into_inner());
        let slot = slots.get(idx).filter(|s| s.generation == generation)?;
        slot.value.as_ref().map(f)
    }

    /// Retires `token` and returns its value, so the caller drops it outside the lock (idempotent).
    pub(super) fn remove(&self, token: usize) -> Option<T> {
        let (idx, generation) = decode_gen_slot_id::<SLOT_BITS>(token as u64)?;
        let mut slots = self.slots.write().unwrap_or_else(|e| e.into_inner());
        slots.get_mut(idx).filter(|s| s.generation == generation)?.value.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_zero_and_foreign_tokens_never_resolve() {
        let table = TokenTable::new();
        let a = table.insert_with(|token| ("a", token));
        let b = table.insert_with(|token| ("b", token));
        assert_eq!(table.with(a, |v| *v), Some(("a", a)), "the value sees its own token");
        assert_eq!(table.with(b, |v| v.0), Some("b"));
        assert_eq!(table.remove(a), Some(("a", a)));
        assert_eq!(table.remove(a), None, "removal is idempotent");

        // The slot is reused under a new generation.
        let c = table.insert_with(|token| ("c", token));
        assert_ne!(c, a);
        assert_eq!(table.with(a, |v| v.0), None);
        assert_eq!(table.remove(a), None, "a stale token cannot remove the new value");
        assert_eq!(table.with(c, |v| v.0), Some("c"));

        // Zero, zero generation, zero slot, and a slot never handed out.
        for token in [0, 1, 1 << SLOT_BITS, usize::MAX] {
            assert_eq!(table.with(token, |v| v.0), None, "{token:#x}");
        }
    }

    #[test]
    fn generations_wrap_to_a_valid_token() {
        let table = TokenTable::new();
        let first = table.insert_with(|_| ());
        table.remove(first);
        table.slots.write().unwrap()[0].generation = MAX_GENERATION;
        let wrapped = table.insert_with(|_| ());
        assert_ne!(wrapped, 0);
        assert_eq!(table.with(wrapped, |()| ()), Some(()));
    }
}
