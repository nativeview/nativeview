//! 1-byte link-time usage witnesses enabling automatic zero-feature-flag dead-code elimination
//! under LTO (`lto = "fat"`).

#[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
use core::cell::UnsafeCell;

/// 1-byte link-time usage witness.
///
/// Writers call [`Self::mark`]; optional backend subsystems guard lazy initialization with
/// [`Self::is_used`]. Under `lto = "fat"` in a linked `cdylib`/`bin`, any non-escaping
/// `static UsageWitness` whose `mark()` has zero reachable callers folds `is_used()` to constant
/// `false`, letting LLVM dead-strip the gated subsystem (including trait-object vtables, `Drop`
/// glue, and transitive crate dependencies) with zero manual Cargo feature flags.
///
/// On single-threaded `wasm32` (without `+atomics`), the backing storage is a plain non-atomic
/// `UnsafeCell<bool>` because LLVM's `GlobalOpt` pass skips `load atomic` instructions when
/// constant-folding write-never globals.
///
/// # Invariant
/// Never store `&'static UsageWitness` in a global registry reachable from readers; keep `mark()`
/// strictly on writer paths so LLVM `GlobalOpt` can prove zero stores exist.
pub struct UsageWitness(
    #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
    UnsafeCell<bool>,
    #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
    AtomicBool,
);

// SAFETY: On single-threaded `wasm32` without `+atomics`, there is only one thread of execution,
// and `mark()` / `is_used()` perform simple `bool` reads/writes with no `&mut` aliasing.
#[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
unsafe impl Sync for UsageWitness {}

impl UsageWitness {
    /// Creates an initially unmarked usage witness.
    #[inline(always)]
    pub const fn new() -> Self {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        {
            Self(UnsafeCell::new(false))
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
        {
            Self(AtomicBool::new(false))
        }
    }

    /// Creates a witness that always reports `true` (fallback for manual `NvTable` impls).
    #[inline(always)]
    pub const fn always_used() -> Self {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        {
            Self(UnsafeCell::new(true))
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
        {
            Self(AtomicBool::new(true))
        }
    }

    /// Records that at least one writer for this capability executed.
    #[inline(always)]
    pub fn mark(&self) {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        // SAFETY: Single-threaded wasm32; writing `true` to a 1-byte `bool` never creates a
        // conflicting `&mut` reference or tears.
        unsafe {
            self.0.get().write(true);
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
        self.0.store(true, Ordering::Relaxed);
    }

    /// Returns `true` if any writer for this capability has executed.
    #[inline(always)]
    pub fn is_used(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", not(target_feature = "atomics")))]
        // SAFETY: Single-threaded wasm32; reading a 1-byte `bool` never races or aliases `&mut`.
        unsafe {
            self.0.get().read()
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_feature = "atomics"))))]
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for UsageWitness {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

/// Fallback witness for manual `NvTable` impls that do not declare a dedicated static witness.
pub static ALWAYS_USED_WITNESS: UsageWitness = UsageWitness::always_used();

/// Marked by [`crate::wire::WireDecoder`] whenever wire-deserialized table frames are linked into
/// a binary, ensuring dynamically received tables are never treated as unwritten.
pub static WIRE_DECODER_WITNESS: UsageWitness = UsageWitness::new();

/// Marked by compile-time `ConstPackedStyle` patch application (`apply_trusted_const_patch` /
/// `switch_trusted_const_patch`) when linked into a binary.
pub static CONST_PATCH_WITNESS: UsageWitness = UsageWitness::new();

/// Marked by [`crate::TokenTable`] whenever any semantic color palette, node semantic binding, or
/// registered CSS `@property` is written.
pub static TOKEN_PALETTE_WITNESS: UsageWitness = UsageWitness::new();
