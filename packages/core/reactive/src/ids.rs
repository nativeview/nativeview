//! Core generational handles, inline subscriber sets, and stack-local inline buffers.
//!
//! All user-facing handles are 8-byte `Copy` generational identifiers (`{ index: u32, generation: u32 }`),
//! keeping hot reactive graphs dense, cache-friendly, and free of per-signal heap allocations.

use core::fmt;

/// Maximum index value when the top 2 bits of `u32` carry a handle tag (`1 << 30`).
pub(crate) const MAX_TAGGED_INDEX: u32 = (1u32 << 30) - 1;
pub(crate) const TAG_SHIFT: u32 = 30;
pub(crate) const INDEX_MASK: u32 = MAX_TAGGED_INDEX;

/// Pack a 2-bit tag (`0..=3`) and a 30-bit index into one `u32`.
#[inline(always)]
pub(crate) const fn pack_tagged(tag: u8, index: u32) -> u32 {
    debug_assert!((tag as u32) <= 3);
    debug_assert!(index <= MAX_TAGGED_INDEX);
    ((tag as u32) << TAG_SHIFT) | (index & INDEX_MASK)
}

/// Unpack `(tag, index)` from a tagged `u32`.
#[inline(always)]
pub(crate) const fn unpack_tagged(raw: u32) -> (u8, u32) {
    ((raw >> TAG_SHIFT) as u8, raw & INDEX_MASK)
}

macro_rules! define_gen_id {
    ($(#[$meta:meta])* $vis:vis struct $name:ident;) => {
        $(#[$meta])*
        #[repr(C)]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        $vis struct $name {
            pub(crate) index: u32,
            pub(crate) generation: u32,
        }

        impl $name {
            #[inline(always)]
            pub(crate) const fn new(index: u32, generation: u32) -> Self {
                Self { index, generation }
            }

            /// Returns the dense slot index of this generational handle.
            #[allow(dead_code)]
            #[inline(always)]
            pub const fn index(self) -> u32 {
                self.index
            }

            /// Returns the recycling generation counter of this handle.
            #[allow(dead_code)]
            #[inline(always)]
            pub const fn generation(self) -> u32 {
                self.generation
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({}@{})", stringify!($name), self.index, self.generation)
            }
        }
    };
}

define_gen_id!(
    /// Generational handle identifying an ownership scope in a [`crate::ReactiveRuntime`].
    pub struct ScopeId;
);

impl ScopeId {
    /// The root scope of every [`crate::ReactiveRuntime`].
    pub const ROOT: Self = Self { index: 0, generation: 1 };
}

define_gen_id!(
    /// Generational handle to a flat `StateSlab` slot.
    pub(crate) struct SlotId;
);

define_gen_id!(
    /// Generational handle to a `LocalSignal` entry.
    pub(crate) struct LocalId;
);

define_gen_id!(
    /// Generational handle to a non-reactive `StoredValue` entry.
    pub(crate) struct StoredId;
);

define_gen_id!(
    /// Generational handle to a `Trigger` slot.
    pub(crate) struct TriggerId;
);

define_gen_id!(
    /// Generational handle to a `Memo` slot.
    pub(crate) struct MemoId;
);

define_gen_id!(
    /// Generational handle to an `Effect` slot.
    pub struct EffectId;
);

define_gen_id!(
    /// Generational handle to a `Callback` slot.
    pub(crate) struct CallbackId;
);

define_gen_id!(
    /// Generational handle to a scoped async task.
    pub struct TaskId;
);

define_gen_id!(
    /// Generational handle to a pre-poll drain hook.
    pub struct DrainHookId;
);

define_gen_id!(
    /// Generational handle to a derived `CopyProp` closure.
    pub(crate) struct DerivedPropId;
);

define_gen_id!(
    /// Generational handle to a `FieldSignal` entry.
    pub(crate) struct FieldId;
);

const _: () = {
    assert!(size_of::<ScopeId>() == 8);
    assert!(size_of::<EffectId>() == 8);
    assert!(size_of::<TaskId>() == 8);
    assert!(size_of::<DrainHookId>() == 8);
};

/// Reactive subscriber identifier (either a Push-Pull `Memo` or an `Effect`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ObserverId {
    Memo(MemoId),
    Effect(EffectId),
}

/// Type-erased reactive dependency identifier tracked by `Memo`s and `Effect`s.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum DepId {
    Flat(SlotId),
    Local(LocalId),
    Trigger(TriggerId),
    Memo(MemoId),
}

/// Inline subscriber set holding up to 4 [`ObserverId`]s on the slot itself before spilling to
/// a `Vec`: **0 heap allocations** for the common `<= 4` subscriber case.
#[derive(Clone, Debug, Default)]
pub(crate) struct InlineSubSet {
    inline: [Option<ObserverId>; 4],
    inline_len: u8,
    overflow: Vec<ObserverId>,
}

impl InlineSubSet {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self {
            inline: [None; 4],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.inline_len == 0 && self.overflow.is_empty()
    }


    #[inline]
    pub(crate) fn contains(&self, obs: ObserverId) -> bool {
        for slot in &self.inline[..self.inline_len as usize] {
            if *slot == Some(obs) {
                return true;
            }
        }
        self.overflow.contains(&obs)
    }

    /// Inserts `obs` if not already present. Returns `true` if newly inserted.
    #[inline]
    pub(crate) fn insert(&mut self, obs: ObserverId) -> bool {
        if self.contains(obs) {
            return false;
        }
        let idx = self.inline_len as usize;
        if idx < 4 {
            self.inline[idx] = Some(obs);
            self.inline_len += 1;
        } else {
            self.overflow.push(obs);
        }
        true
    }

    /// Removes `obs` if present, compacting inline slots without heap allocation.
    #[inline]
    pub(crate) fn remove(&mut self, obs: ObserverId) -> bool {
        let len = self.inline_len as usize;
        for i in 0..len {
            if self.inline[i] == Some(obs) {
                let last = len - 1;
                if let Some(pulled) = self.overflow.pop() {
                    self.inline[i] = Some(pulled);
                } else {
                    self.inline[i] = self.inline[last];
                    self.inline[last] = None;
                    self.inline_len -= 1;
                }
                return true;
            }
        }
        if let Some(pos) = self.overflow.iter().position(|&x| x == obs) {
            self.overflow.swap_remove(pos);
            return true;
        }
        false
    }

    /// Clears all subscribers while retaining any allocated overflow capacity.
    #[inline]
    pub(crate) fn clear(&mut self) {
        self.inline = [None; 4];
        self.inline_len = 0;
        self.overflow.clear();
    }


    /// Copies all subscribers into `out` without allocating when `out` has capacity.
    #[inline]
    pub(crate) fn copy_into(&self, out: &mut Vec<ObserverId>) {
        for slot in &self.inline[..self.inline_len as usize] {
            if let Some(obs) = *slot {
                out.push(obs);
            }
        }
        out.extend_from_slice(&self.overflow);
    }
}

/// Safe stack-inline growable buffer (`N` elements inline on the stack before spilling to `Vec`),
/// used by 3-phase `dispose_scope` so teardown is 100% re-entrancy-safe with zero shared scratch
/// `RefCell` borrows and zero heap allocations for small subtrees.
pub(crate) struct InlineVec<T, const N: usize> {
    inline: [Option<T>; N],
    inline_len: usize,
    overflow: Vec<T>,
}

impl<T, const N: usize> Default for InlineVec<T, N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> InlineVec<T, N> {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            inline: [const { None }; N],
            inline_len: 0,
            overflow: Vec::new(),
        }
    }


    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.inline_len == 0 && self.overflow.is_empty()
    }

    #[inline]
    pub(crate) fn push(&mut self, value: T) {
        if self.inline_len < N && self.overflow.is_empty() {
            self.inline[self.inline_len] = Some(value);
            self.inline_len += 1;
        } else {
            self.overflow.push(value);
        }
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> Option<T> {
        if let Some(v) = self.overflow.pop() {
            return Some(v);
        }
        if self.inline_len > 0 {
            self.inline_len -= 1;
            return self.inline[self.inline_len].take();
        }
        None
    }

    /// Drains elements in FIFO order into a consumer closure.
    #[inline]
    pub(crate) fn drain_fifo(&mut self, mut f: impl FnMut(T)) {
        for slot in &mut self.inline[..self.inline_len] {
            if let Some(v) = slot.take() {
                f(v);
            }
        }
        self.inline_len = 0;
        for v in self.overflow.drain(..) {
            f(v);
        }
    }

    /// Drains elements in LIFO order into a consumer closure.
    #[inline]
    pub(crate) fn drain_lifo(&mut self, mut f: impl FnMut(T)) {
        while let Some(v) = self.pop() {
            f(v);
        }
    }
}

/// Errors returned by non-panicking `try_*` reactive APIs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReactiveError {
    /// No [`crate::ReactiveRuntime`] is currently entered on this thread.
    NoCurrentRuntime,
    /// Target handle was disposed or has a stale generation.
    Disposed,
    /// Slot is currently mutably borrowed or read borrow count reached `i32::MAX`.
    BorrowConflict,
    /// Handle's runtime type did not match the requested `T`.
    TypeMismatch,
    /// A `Memo` attempted to recursively read itself while evaluating.
    CycleDetected,
}

impl fmt::Display for ReactiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCurrentRuntime => f.write_str("no active ReactiveRuntime on current thread"),
            Self::Disposed => f.write_str("reactive handle has been disposed"),
            Self::BorrowConflict => f.write_str("reactive slot borrow conflict"),
            Self::TypeMismatch => f.write_str("reactive handle type mismatch"),
            Self::CycleDetected => f.write_str("cyclic Memo evaluation detected"),
        }
    }
}

impl std::error::Error for ReactiveError {}

/// Helper to increment a slot generation while skipping `0` (reserved as tombstone).
#[inline(always)]
pub(crate) const fn next_gen(generation: u32) -> u32 {
    let next = generation.wrapping_add(1);
    if next == 0 { 1 } else { next }
}
