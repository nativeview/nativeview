//! Internal slot types (`HookSlot`, `SlotBitMask`, `MonotonicMs`, `OverflowState`) backing
//! [`super::FrameTickRegistry`].

use super::{FrameTickHook, TickHookId, TickPriority};

pub(super) struct HookSlot {
    pub(super) id: TickHookId,
    pub(super) priority: TickPriority,
    pub(super) hook: Box<dyn FrameTickHook>,
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SlotBitMask(u64);

impl SlotBitMask {
    pub(super) const EMPTY: Self = Self(0);

    #[inline]
    pub(super) const fn raw(self) -> u64 {
        self.0
    }

    #[inline]
    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub(super) const fn contains(self, slot: usize) -> bool {
        (self.0 & (1u64 << slot)) != 0
    }

    #[inline]
    pub(super) fn set(&mut self, slot: usize) {
        self.0 |= 1u64 << slot;
    }

    #[inline]
    pub(super) fn clear(&mut self, slot: usize) {
        self.0 &= !(1u64 << slot);
    }

    #[inline]
    pub(super) fn union_raw(&mut self, bits: u64) {
        self.0 |= bits;
    }

    #[inline]
    pub(super) fn clear_raw(&mut self, bits: u64) {
        self.0 &= !bits;
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct MonotonicMs(pub(super) u64);

impl MonotonicMs {
    pub(super) const NEVER: Self = Self(u64::MAX);

    #[inline]
    pub(super) const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct OverflowState {
    pub(super) active: bool,
    pub(super) timed: bool,
    pub(super) deadline_ms: MonotonicMs,
}
