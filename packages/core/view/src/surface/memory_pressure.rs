//! Lock-free UI-thread bridge for OS [`MemoryPressureLevel`] notifications on
//! [`crate::ReactiveSurface`] and scope-owned [`on_memory_pressure`] listeners.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};

use nativeview_abi::MemoryPressureLevel;
use nativeview_reactive::{
    current_scope_id, is_scope_alive, on_cleanup_in_scope, try_use_context, ScopeId, SurfaceWaker,
};

/// Lock-free `Send + Sync` bridge storing the highest pending [`MemoryPressureLevel`] and waking
/// the surface's [`SurfaceWaker`].
pub struct MemoryPressureBridge {
    pending: AtomicU8,
    waker: SurfaceWaker,
}

impl MemoryPressureBridge {
    #[inline]
    pub(crate) fn new(waker: SurfaceWaker) -> Self {
        Self {
            pending: AtomicU8::new(0),
            waker,
        }
    }

    /// Records `level` (preserving the highest pending severity until drained) and wakes the surface.
    #[inline]
    pub fn notify(&self, level: MemoryPressureLevel) {
        let encoded = (level as u8).saturating_add(1);
        self.pending.fetch_max(encoded, Ordering::AcqRel);
        self.waker.wake();
    }

    /// Returns `true` if a memory-pressure level is queued for delivery on the UI thread.
    #[inline]
    pub fn has_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0
    }

    /// Atomically takes the highest pending [`MemoryPressureLevel`], if any.
    #[inline]
    pub(crate) fn take_pending(&self) -> Option<MemoryPressureLevel> {
        let raw = self.pending.swap(0, Ordering::AcqRel);
        if raw == 0 {
            None
        } else {
            MemoryPressureLevel::try_from_u8(raw - 1)
        }
    }
}

type PressureListener = Rc<RefCell<dyn FnMut(MemoryPressureLevel)>>;

#[derive(Clone, Default)]
pub(crate) struct MemoryPressureBus {
    next_id: Rc<Cell<u64>>,
    listeners: Rc<RefCell<Vec<(u64, ScopeId, PressureListener)>>>,
}

impl MemoryPressureBus {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn register(&self, scope: ScopeId, f: impl FnMut(MemoryPressureLevel) + 'static) {
        let id = self.next_id.get().wrapping_add(1);
        self.next_id.set(id);
        self.listeners
            .borrow_mut()
            .push((id, scope, Rc::new(RefCell::new(f))));

        let listeners = Rc::clone(&self.listeners);
        on_cleanup_in_scope(scope, move || {
            listeners.borrow_mut().retain(|(entry_id, _, _)| *entry_id != id);
        });
    }

    pub(crate) fn dispatch(&self, level: MemoryPressureLevel) {
        let snapshot: Vec<(ScopeId, PressureListener)> = {
            let mut list = self.listeners.borrow_mut();
            list.retain(|(_, scope, _)| is_scope_alive(*scope));
            list.iter()
                .map(|(_, scope, cb)| (*scope, Rc::clone(cb)))
                .collect()
        };
        for (scope, cb) in snapshot {
            if !is_scope_alive(scope) {
                continue;
            }
            if let Ok(mut f) = cb.try_borrow_mut() {
                f(level);
            }
        }
    }
}

/// Registers a callback invoked on the UI thread whenever the enclosing [`crate::ReactiveSurface`]
/// receives an OS [`MemoryPressureLevel`] notification.
///
/// Automatically unregisters when the current scope is disposed.
#[inline]
pub fn on_memory_pressure(f: impl FnMut(MemoryPressureLevel) + 'static) {
    on_memory_pressure_in_scope(current_scope_id(), f);
}

/// Registers a memory-pressure listener bound to an explicit `scope`.
#[inline]
pub fn on_memory_pressure_in_scope(scope: ScopeId, f: impl FnMut(MemoryPressureLevel) + 'static) {
    if let Some(bus) = try_use_context::<MemoryPressureBus>() {
        bus.register(scope, f);
    }
}
