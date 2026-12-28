//! Copyable arena keys. A lookup leases the storage for one operation. Registry locks never
//! span an arena operation or destruction (callbacks may capture other surfaces).
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use nativeview_abi::hash::HashMap;

use super::{MotionValueArena, MotionValues, Shared, lock};

struct Entry {
    storage: Arc<Shared>,
    drivers: usize,
}

fn entries() -> &'static Mutex<HashMap<u64, Entry>> {
    static REGISTRY: OnceLock<Mutex<HashMap<u64, Entry>>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

impl Shared {
    fn new() -> Self {
        Self {
            arena: Mutex::new(MotionValueArena::new()),
            wakers: Mutex::new(Vec::new()),
            time_scale: AtomicU32::new(1.0_f32.to_bits()),
            time_scale_wakers: Mutex::new(Vec::new()),
        }
    }
}

impl MotionValues {
    /// Creates a surface arena. Its last frame hook releases it. Standalone drivers call
    /// [`Self::close`] when the surface closes.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let storage = Arc::new(Shared::new());
        let mut map = lock(entries());
        let id = loop {
            let candidate = NEXT.fetch_add(1, Ordering::Relaxed);
            if candidate != 0 && !map.contains_key(&candidate) {
                break candidate;
            }
        };
        map.insert(id, Entry { storage, drivers: 0 });
        Self { id }
    }

    /// The process-wide default arena.
    pub const fn global() -> Self {
        Self { id: 0 }
    }

    pub(super) fn shared(self) -> Option<Arc<Shared>> {
        if self.id == 0 {
            static GLOBAL: OnceLock<Arc<Shared>> = OnceLock::new();
            Some(GLOBAL.get_or_init(|| Arc::new(Shared::new())).clone())
        } else {
            lock(entries()).get(&self.id).map(|entry| entry.storage.clone())
        }
    }

    pub(super) fn attach(self) {
        if self.id != 0 && let Some(entry) = lock(entries()).get_mut(&self.id) {
            entry.drivers += 1;
        }
    }

    pub(super) fn detach(self) {
        if self.id == 0 { return; }
        let removed = {
            let mut entries = lock(entries());
            let Some(entry) = entries.get_mut(&self.id) else { return };
            entry.drivers = entry.drivers.saturating_sub(1);
            (entry.drivers == 0).then(|| entries.remove(&self.id))
        };
        drop(removed);
    }

    /// Invalidates every handle in this arena and releases its bindings and callbacks.
    /// Closing a closed arena or the process-wide global is a no-op.
    pub fn close(self) {
        if self.id != 0 {
            let removed = lock(entries()).remove(&self.id);
            drop(removed);
        }
    }
}
