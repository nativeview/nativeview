//! Lightweight `Copy` identities: [`GestureHandle`] (cross-node relations) and
//! [`RecognizerKindId`] (custom recognizer kinds).

use core::sync::atomic::{AtomicU32, Ordering};

static NEXT_HANDLE: AtomicU32 = AtomicU32::new(1);

/// Names one gesture so gestures on other nodes can relate to it
/// ([`GestureSpec::simultaneous_with`](crate::GestureSpec::simultaneous_with),
/// [`GestureSpec::require_to_fail`](crate::GestureSpec::require_to_fail),
/// [`GestureSpec::blocks`](crate::GestureSpec::blocks)).
///
/// Handles come from a process-wide monotonic counter, so two calls to [`GestureHandle::new`]
/// never collide; `0` is reserved for "no handle".
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GestureHandle(u32);

impl GestureHandle {
    /// The absent handle (`0`).
    pub const NONE: Self = Self(0);

    /// A fresh handle, unique in this process.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        // Wrapping past `u32::MAX` handles is not a practical concern; `0` stays reserved.
        let id = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
        Self(if id == 0 {
            NEXT_HANDLE.fetch_add(1, Ordering::Relaxed)
        } else {
            id
        })
    }

    /// A handle with an explicit id (`0` is [`Self::NONE`]); for ids decoded from events or
    /// graphs.
    #[inline]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw id.
    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// `true` for [`Self::NONE`].
    #[inline]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Identity of a custom recognizer kind: the low 32 bits of the `xxh64` of a namespaced name
/// (`RecognizerKindId::of("my_crate.circle")`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecognizerKindId(pub u32);

impl RecognizerKindId {
    /// The kind id of namespaced recognizer `name` (computed at compile time in `const`s).
    #[inline]
    pub const fn of(name: &str) -> Self {
        Self(nativeview_hash::xxh64(name.as_bytes(), 0) as u32)
    }
}
