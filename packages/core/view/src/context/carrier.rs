//! Optional render probe counters and zero-TLS [`PayloadCarrier`] for [`super::MountCx`].

use core::any::Any;
use core::ptr::NonNull;

use super::MountCx;

/// Optional instrumentation counters enabled under `#[cfg(any(test, feature = "probe"))]`.
#[cfg(any(test, feature = "probe"))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenderProbe {
    /// Total number of `NodeStore` nodes mounted.
    pub nodes_mounted: u64,
    /// Total number of `NodeStore` nodes removed.
    pub nodes_removed: u64,
    /// Total number of parent child-list commits flushed.
    pub parent_commits: u64,
    /// Total number of events dispatched through `EventRegistry`.
    pub events_dispatched: u64,
    /// Total number of reactive effects executed during reconciliation.
    pub effects_run: u64,
}

/// Stack-scoped `'static` pointer carrier passed through `flush_with_payload` and
/// `dispose_scope_with_payload` so reactive effects and node cleanups access [`MountCx`] with
/// zero thread-local `RefCell`s and zero heap allocations.
pub(crate) struct PayloadCarrier(NonNull<MountCx<'static>>);

impl PayloadCarrier {
    /// Creates a carrier from an already-derived raw [`NonNull<MountCx<'static>>`].
    ///
    /// # Safety
    /// The caller must ensure `ptr` remains valid for the lifetime of this carrier, is strictly
    /// stack-scoped to the synchronous call that owns the pointee, and is never concurrently
    /// dereferenced through another mutable reference while [`Self::with`] executes.
    #[inline]
    pub(crate) unsafe fn from_raw(ptr: NonNull<MountCx<'static>>) -> Self {
        Self(ptr)
    }

    /// Creates a carrier pointing to `cx`.
    ///
    /// # Safety
    /// The caller must ensure `PayloadCarrier` is strictly stack-scoped to the synchronous call
    /// that owns `cx`, is never stored beyond `cx`'s lifetime, and `cx` is not concurrently
    /// accessed through any other reference while `PayloadCarrier` is live.
    #[inline]
    pub(crate) unsafe fn from_mut(cx: &mut MountCx<'_>) -> Self {
        let ptr = NonNull::from(cx).cast::<MountCx<'static>>();
        // SAFETY: forwarded from caller's contract.
        unsafe { Self::from_raw(ptr) }
    }

    /// Invokes `f` with an exclusive short-lived `&mut MountCx<'_>` borrow.
    #[inline]
    pub(crate) fn with<R>(&mut self, f: impl FnOnce(&mut MountCx<'_>) -> R) -> R {
        // SAFETY: `PayloadCarrier` is only constructed on the stack during synchronous surface
        // transactions (`mount`, `reconcile`, `Drop`), and `&mut self` guarantees exclusive
        // access for the duration of `f`. The anonymous lifetime prevents escaping.
        let cx: &mut MountCx<'_> = unsafe { self.0.as_mut() };
        f(cx)
    }
}

/// Extracts `&mut MountCx<'_>` from the type-erased payload passed to effects created with
/// `nativeview_reactive::create_effect_with_payload_in_scope` (and node cleanups) during a
/// surface flush. Returns `None` outside a surface transaction.
#[inline]
pub fn with_mount_cx<R>(payload: &mut dyn Any, f: impl FnOnce(&mut MountCx<'_>) -> R) -> Option<R> {
    payload.downcast_mut::<PayloadCarrier>().map(|c| c.with(f))
}
