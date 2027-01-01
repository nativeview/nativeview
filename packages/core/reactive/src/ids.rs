//! Core generational handles, owner-qualified public IDs, inline subscriber sets, and stack-local
//! inline buffers.
//!
//! Internal slot identifiers (`SlotId`, `LocalId`, `StoredId`, `TriggerId`, `MemoId`,
//! `EffectSlotId`, `CallbackId`, `TaskSlotId`, `DrainHookSlotId`, `DerivedPropId`, `FieldId`) are
//! compact 8-byte `(index, generation)` pairs stored inside runtime-owned slabs and graphs.
//! Public handles additionally carry a unique non-zero [`RuntimeId`] so handles from different
//! [`crate::ReactiveRuntime`] instances never compare equal or cross-talk in debug or release.

use core::fmt;
use core::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

/// Process-unique non-zero identity of a [`crate::ReactiveRuntime`].
///
/// Uses [`NonZeroU64`] so `Option<RuntimeId>` and `Option<Handle>` keep zero-cost niche layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub(crate) struct RuntimeId(NonZeroU64);

static NEXT_RUNTIME_ID: AtomicU64 = AtomicU64::new(1);

impl RuntimeId {
    #[inline]
    pub(crate) fn next() -> Self {
        let raw = NEXT_RUNTIME_ID.fetch_add(1, Ordering::Relaxed);
        let nz = NonZeroU64::new(raw).unwrap_or_else(|| {
            let next = NEXT_RUNTIME_ID.fetch_add(1, Ordering::Relaxed);
            NonZeroU64::new(next).expect("RuntimeId counter exhausted")
        });
        Self(nz)
    }

    #[inline(always)]
    pub(crate) const fn get(self) -> u64 {
        self.0.get()
    }
}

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

macro_rules! define_owned_id {
    ($(#[$meta:meta])* $vis:vis struct $name:ident => $slot:ident;) => {
        $(#[$meta])*
        #[repr(C)]
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        $vis struct $name {
            pub(crate) index: u32,
            pub(crate) generation: u32,
            pub(crate) runtime_id: RuntimeId,
        }

        impl $name {
            #[inline(always)]
            pub(crate) const fn new(index: u32, generation: u32, runtime_id: RuntimeId) -> Self {
                Self {
                    index,
                    generation,
                    runtime_id,
                }
            }

            #[allow(dead_code)]
            #[inline(always)]
            pub(crate) const fn slot_id(self) -> $slot {
                $slot::new(self.index, self.generation)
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
                write!(
                    f,
                    "{}({}@{}#r{})",
                    stringify!($name),
                    self.index,
                    self.generation,
                    self.runtime_id.get()
                )
            }
        }
    };
}

/// Owner-qualified generational handle identifying an ownership scope in a
/// [`crate::ReactiveRuntime`].
///
/// [`ScopeId::ROOT`] represents the active runtime's root scope (`runtime_id == None`); every
/// child scope created via [`crate::create_child_scope`] carries its owning runtime's identity so
/// scopes from different runtimes never compare equal or cross-dispose.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeId {
    pub(crate) index: u32,
    pub(crate) generation: u32,
    pub(crate) runtime_id: Option<RuntimeId>,
}

impl ScopeId {
    /// The root scope of every [`crate::ReactiveRuntime`].
    pub const ROOT: Self = Self {
        index: 0,
        generation: 1,
        runtime_id: None,
    };

    #[inline(always)]
    pub(crate) const fn new_owned(index: u32, generation: u32, runtime_id: RuntimeId) -> Self {
        Self {
            index,
            generation,
            runtime_id: Some(runtime_id),
        }
    }

    #[inline(always)]
    pub(crate) const fn belongs_to(self, rt_id: RuntimeId) -> bool {
        match self.runtime_id {
            Some(owner) => owner.get() == rt_id.get(),
            None => self.index == 0 && self.generation == 1,
        }
    }

    /// Returns the dense slot index of this generational handle.
    #[inline(always)]
    pub const fn index(self) -> u32 {
        self.index
    }

    /// Returns the recycling generation counter of this handle.
    #[inline(always)]
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

impl fmt::Debug for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.runtime_id {
            Some(rt) => write!(f, "ScopeId({}@{}#r{})", self.index, self.generation, rt.get()),
            None => write!(f, "ScopeId({}@{})", self.index, self.generation),
        }
    }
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
    /// Internal compact generational slot ID for an `Effect`.
    pub(crate) struct EffectSlotId;
);

define_owned_id!(
    /// Owner-qualified generational handle to an `Effect` slot.
    pub struct EffectId => EffectSlotId;
);

define_gen_id!(
    /// Generational handle to a `Callback` slot.
    pub(crate) struct CallbackId;
);

define_gen_id!(
    /// Internal compact generational slot ID for a scoped async task.
    pub(crate) struct TaskSlotId;
);

define_owned_id!(
    /// Owner-qualified generational handle to a scoped async task.
    pub struct TaskId => TaskSlotId;
);

define_gen_id!(
    /// Internal compact generational slot ID for a pre-poll drain hook.
    pub(crate) struct DrainHookSlotId;
);

define_owned_id!(
    /// Owner-qualified generational handle to a pre-poll drain hook.
    pub struct DrainHookId => DrainHookSlotId;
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
    assert!(size_of::<SlotId>() == 8);
    assert!(size_of::<EffectSlotId>() == 8);
    assert!(size_of::<TaskSlotId>() == 8);
    assert!(size_of::<DrainHookSlotId>() == 8);
    assert!(size_of::<ScopeId>() == 16);
    assert!(size_of::<EffectId>() == 16);
    assert!(size_of::<Option<EffectId>>() == 16);
    assert!(size_of::<TaskId>() == 16);
    assert!(size_of::<Option<TaskId>>() == 16);
    assert!(size_of::<DrainHookId>() == 16);
    assert!(size_of::<Option<DrainHookId>>() == 16);
};

/// Reactive subscriber identifier (either a Push-Pull `Memo` or an `Effect`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ObserverId {
    Memo(MemoId),
    Effect(EffectSlotId),
}

/// Type-erased reactive dependency identifier tracked by `Memo`s and `Effect`s.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum DepId {
    Flat(SlotId),
    Local(LocalId),
    Trigger(TriggerId),
    Memo(MemoId),
}

use rustc_hash::FxHashSet;

/// Largest list that a recycled slot keeps, in bytes.
const MAX_RECYCLED_BYTES: usize = 512;

/// Empties `list` for the next owner of a slot. A small one keeps its memory, so that rows come and
/// go without allocating. A large one gives it back: slots are handed out in turn, and would all
/// grow to the size of the largest list there ever was.
#[inline]
pub(crate) fn recycle<T>(list: &mut Vec<T>) {
    list.clear();
    if list.capacity() * size_of::<T>() > MAX_RECYCLED_BYTES {
        list.shrink_to_fit();
    }
}

const SUBSET_SPILL_THRESHOLD: usize = 16;

/// Overflow storage for [`InlineSubSet`] once more than 4 subscribers attach.
///
/// Stays a compact `Vec` up to [`SUBSET_SPILL_THRESHOLD`] entries, then promotes to a
/// `Box<FxHashSet<ObserverId>>` so high-fanout signals (e.g. theme / ambient env) have O(1)
/// insert, lookup, and removal while keeping deterministic iteration via `FxHasher`.
#[derive(Clone, Debug, Default)]
enum SubOverflow {
    #[default]
    None,
    Small(Vec<ObserverId>),
    Large(Box<FxHashSet<ObserverId>>),
}

impl SubOverflow {
    #[inline]
    fn is_empty(&self) -> bool {
        match self {
            Self::None => true,
            Self::Small(v) => v.is_empty(),
            Self::Large(s) => s.is_empty(),
        }
    }

    #[inline]
    fn contains(&self, obs: ObserverId) -> bool {
        match self {
            Self::None => false,
            Self::Small(v) => v.contains(&obs),
            Self::Large(s) => s.contains(&obs),
        }
    }

    #[inline]
    fn insert(&mut self, obs: ObserverId) -> bool {
        match self {
            Self::None => {
                let mut v = Vec::with_capacity(4);
                v.push(obs);
                *self = Self::Small(v);
                true
            }
            Self::Small(v) => {
                if v.contains(&obs) {
                    return false;
                }
                if v.len() >= SUBSET_SPILL_THRESHOLD {
                    let mut set = FxHashSet::with_capacity_and_hasher(
                        v.len() + 1,
                        Default::default(),
                    );
                    set.extend(v.iter().copied());
                    set.insert(obs);
                    *self = Self::Large(Box::new(set));
                } else {
                    v.push(obs);
                }
                true
            }
            Self::Large(s) => s.insert(obs),
        }
    }

    #[inline]
    fn remove(&mut self, obs: ObserverId) -> bool {
        match self {
            Self::None => false,
            Self::Small(v) => {
                if let Some(pos) = v.iter().position(|&x| x == obs) {
                    v.swap_remove(pos);
                    true
                } else {
                    false
                }
            }
            Self::Large(s) => s.remove(&obs),
        }
    }

    #[inline]
    fn pop_small(&mut self) -> Option<ObserverId> {
        match self {
            Self::Small(v) => v.pop(),
            Self::None | Self::Large(_) => None,
        }
    }

    #[inline]
    fn clear(&mut self) {
        match self {
            Self::None => {}
            Self::Small(v) => v.clear(),
            Self::Large(_) => *self = Self::None,
        }
    }

    #[inline]
    fn copy_into(&self, out: &mut Vec<ObserverId>) {
        match self {
            Self::None => {}
            Self::Small(v) => out.extend_from_slice(v),
            Self::Large(s) => out.extend(s.iter().copied()),
        }
    }
}

/// Inline subscriber set holding up to 4 [`ObserverId`]s on the slot itself before spilling to
/// a `Vec` (and to a `Box<FxHashSet<ObserverId>>` past 16 overflow entries): **0 heap allocations**
/// for the common `<= 4` subscriber case and **O(1)** insert/remove/contains for large sets.
#[derive(Clone, Debug, Default)]
pub(crate) struct InlineSubSet {
    inline: [Option<ObserverId>; 4],
    inline_len: u8,
    overflow: SubOverflow,
}

impl InlineSubSet {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self {
            inline: [None; 4],
            inline_len: 0,
            overflow: SubOverflow::None,
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.inline_len == 0 && self.overflow.is_empty()
    }

    /// Inserts `obs` if not already present. Returns `true` if newly inserted.
    #[inline]
    pub(crate) fn insert(&mut self, obs: ObserverId) -> bool {
        let len = self.inline_len as usize;
        for slot in &self.inline[..len] {
            if *slot == Some(obs) {
                return false;
            }
        }
        if len < 4 {
            if self.overflow.contains(obs) {
                return false;
            }
            self.inline[len] = Some(obs);
            self.inline_len += 1;
            true
        } else {
            self.overflow.insert(obs)
        }
    }

    /// Removes `obs` if present, compacting inline slots without heap allocation.
    #[inline]
    pub(crate) fn remove(&mut self, obs: ObserverId) -> bool {
        let len = self.inline_len as usize;
        for i in 0..len {
            if self.inline[i] == Some(obs) {
                let last = len - 1;
                if let Some(pulled) = self.overflow.pop_small() {
                    self.inline[i] = Some(pulled);
                } else {
                    self.inline[i] = self.inline[last];
                    self.inline[last] = None;
                    self.inline_len -= 1;
                }
                return true;
            }
        }
        self.overflow.remove(obs)
    }

    /// Clears all subscribers, for the next owner of the slot. Keeps what a few of them need and gives
    /// the set of many back.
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
        self.overflow.copy_into(out);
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
    /// Target handle belongs to a different [`crate::ReactiveRuntime`] than the active one.
    WrongRuntime,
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
            Self::WrongRuntime => {
                f.write_str("reactive handle belongs to a different ReactiveRuntime")
            }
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
