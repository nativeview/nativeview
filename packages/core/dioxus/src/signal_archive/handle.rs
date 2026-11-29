//! Root-scoped [`SignalRegistryHandle`], generation-checked RAII [`SignalRegistration`], and
//! ergonomic Dioxus hooks (`use_signal_registry`, `use_register_signal`, `use_register_slot`).

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_core::{provide_context, try_consume_context, use_drop, use_hook};
use dioxus_signals::{ReadableExt, Signal, WritableExt};

use super::registry::SignalRegistry;
use super::signal_codec::SignalCodec;
use super::signal_slot_id;

/// Deterministic 64-bit XXH64 signal slot identifier (`#[repr(transparent)]` typed handle).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignalSlotId(pub u64);

impl SignalSlotId {
    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Monotonic non-zero generation identifier distinguishing distinct registrations of the same
/// [`SignalSlotId`] across keyed remounts and branch swaps.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SignalRegistrationId(u64);

impl SignalRegistrationId {
    pub(super) const INITIAL: Self = Self(1);

    #[inline]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[inline]
    pub(super) const fn next(self) -> Self {
        let next = self.0.wrapping_add(1);
        Self(if next == 0 { 1 } else { next })
    }
}

/// RAII registration guard returned by [`SignalRegistryHandle::register_slot`] and
/// [`SignalRegistryHandle::register_signal`].
///
/// Intentionally `!Clone` so a Dioxus `use_hook` call cannot accidentally clone and drop it on
/// re-render; use [`use_register_signal`] or [`use_register_slot`] inside components.
///
/// Dropping this guard unregisters `slot_id` *only* when its `registration_id` still owns the
/// slot, preventing an old component's `use_drop` from deleting a newly mounted keyed/branch
/// replacement component's slot.
#[must_use = "dropping a SignalRegistration immediately unregisters the signal slot"]
pub struct SignalRegistration {
    registry: SignalRegistryHandle,
    slot_id: SignalSlotId,
    registration_id: SignalRegistrationId,
}

impl SignalRegistration {
    #[inline]
    pub fn slot_id(&self) -> SignalSlotId {
        self.slot_id
    }

    #[inline]
    pub fn registration_id(&self) -> SignalRegistrationId {
        self.registration_id
    }
}

impl Drop for SignalRegistration {
    fn drop(&mut self) {
        self.registry
            .unregister_registration(self.slot_id, self.registration_id);
    }
}

/// Root-scoped shared handle to [`crate::DioxusSurface`]'s [`SignalRegistry`], provisioned once
/// in `ScopeId::ROOT` so mounting components can register persisted slots, hydrate from pre-mount
/// `restore_state` snapshots, and unregister safely via generation-checked [`SignalRegistration`]
/// guards.
#[derive(Clone)]
pub struct SignalRegistryHandle {
    inner: Rc<RefCell<SignalRegistry>>,
}

impl PartialEq for SignalRegistryHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl SignalRegistryHandle {
    pub(crate) fn from_shared(inner: Rc<RefCell<SignalRegistry>>) -> Self {
        Self { inner }
    }

    /// Registers a typed signal slot, hydrating immediately (strictly outside the `RefCell`
    /// borrow) if a matching pre-mount snapshot entry is pending, and returning a
    /// generation-checked RAII [`SignalRegistration`] guard.
    pub fn register_slot<T: SignalCodec + 'static>(
        &self,
        component_path: impl Into<String>,
        signal_name: impl Into<String>,
        read: impl Fn() -> T + 'static,
        write: impl Fn(T) + 'static,
    ) -> SignalRegistration {
        let component_path = component_path.into();
        let signal_name = signal_name.into();
        let slot_id = signal_slot_id(&component_path, &signal_name);
        let pending_val = self.inner.borrow_mut().take_pending_value(slot_id);
        let hydrated = if let Some(ref val) = pending_val {
            if let Some(decoded) = T::from_signal_value(val) {
                write(decoded);
                true
            } else {
                false
            }
        } else {
            false
        };
        let baseline_val = hydrated.then(|| read().to_signal_value());
        let (registration_id, replaced) = self.inner.borrow_mut().insert_slot_inner(
            slot_id,
            component_path,
            signal_name,
            read,
            write,
            baseline_val,
        );
        // Drop any overwritten slot strictly outside the `RefCell` borrow.
        drop(replaced);
        SignalRegistration {
            registry: self.clone(),
            slot_id: SignalSlotId(slot_id),
            registration_id,
        }
    }

    /// Registers a live `dioxus_signals::Signal<T>`, immediately hydrating it from any matching
    /// pending pre-mount snapshot entry without creating a reactive render subscription on the
    /// registering component.
    pub fn register_signal<T: SignalCodec + Clone + 'static>(
        &self,
        component_path: impl Into<String>,
        signal_name: impl Into<String>,
        signal: Signal<T>,
    ) -> SignalRegistration {
        self.register_slot(
            component_path,
            signal_name,
            move || signal.peek().clone(),
            move |val| {
                let mut sig = signal;
                sig.set(val);
            },
        )
    }

    pub(crate) fn unregister_registration(
        &self,
        slot_id: SignalSlotId,
        registration_id: SignalRegistrationId,
    ) -> bool {
        let removed = {
            let Ok(mut guard) = self.inner.try_borrow_mut() else {
                return false;
            };
            guard.take_registration(slot_id, registration_id)
        };
        let existed = removed.is_some();
        drop(removed);
        existed
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inner.borrow().len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.borrow().is_empty()
    }

    #[inline]
    pub fn has_pending_hydration(&self) -> bool {
        self.inner.borrow().has_pending_hydration()
    }

    #[inline]
    pub fn clear_pending_hydration(&self) {
        self.inner.borrow_mut().clear_pending_hydration();
    }

    pub fn with_registry<R>(&self, f: impl FnOnce(&SignalRegistry) -> R) -> R {
        let guard = self.inner.borrow();
        f(&guard)
    }

    pub fn with_registry_mut<R>(&self, f: impl FnOnce(&mut SignalRegistry) -> R) -> R {
        let mut guard = self.inner.borrow_mut();
        f(&mut guard)
    }
}

/// Provides [`SignalRegistryHandle`] into the active scope (`ScopeId::ROOT`).
pub(crate) fn provide_root_signal_registry(handle: SignalRegistryHandle) {
    provide_context(handle);
}

/// Consumes the surface's root [`SignalRegistryHandle`] from Dioxus context, if mounted inside a
/// [`crate::DioxusSurface`].
#[inline]
pub fn use_signal_registry() -> Option<SignalRegistryHandle> {
    try_consume_context::<SignalRegistryHandle>()
}

/// Registers a live `dioxus_signals::Signal<T>` with the surface's root [`SignalRegistryHandle`]
/// for the lifetime of the calling component.
///
/// Hydrates immediately on mount from any pending pre-mount `restore_state` snapshot without
/// subscribing the caller to `signal`, and unregisters safely via a generation-checked
/// [`SignalRegistration`] on unmount so keyed remounts or branch swaps never clobber the
/// replacement component's slot.
pub fn use_register_signal<T: SignalCodec + Clone + 'static>(
    component_path: impl Into<String>,
    signal_name: impl Into<String>,
    signal: Signal<T>,
) {
    let holder = use_hook(move || {
        let reg = use_signal_registry()
            .map(|handle| handle.register_signal(component_path, signal_name, signal));
        Rc::new(RefCell::new(reg))
    });
    use_drop(move || {
        let old = holder.borrow_mut().take();
        drop(old);
    });
}

/// Registers a custom getter/setter slot with the surface's root [`SignalRegistryHandle`] for the
/// lifetime of the calling component, unsubscribing safely via a generation-checked
/// [`SignalRegistration`] on unmount.
pub fn use_register_slot<T: SignalCodec + 'static>(
    component_path: impl Into<String>,
    signal_name: impl Into<String>,
    read: impl Fn() -> T + 'static,
    write: impl Fn(T) + 'static,
) {
    let holder = use_hook(move || {
        let reg = use_signal_registry()
            .map(|handle| handle.register_slot(component_path, signal_name, read, write));
        Rc::new(RefCell::new(reg))
    });
    use_drop(move || {
        let old = holder.borrow_mut().take();
        drop(old);
    });
}
