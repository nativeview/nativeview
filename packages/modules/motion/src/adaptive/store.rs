//! Synchronous persistence boundary. Storage is accessed only on an opening edge.

use std::{cell::RefCell, rc::Rc};

use nativeview_abi::hash::HashMap;

/// Namespaces a stable app-defined surface identifier for persistent storage.
/// With `nativeview-storage`, pass `db.into_counter_store(visit_key)` to
/// `VisitDecayContext::new` to persist visits across launches without a module
/// dependency. The adapter owns the WAL and performs I/O only on open edges.
pub fn visit_key(surface: &str) -> String {
    format!("nv.motion.visits.{surface}")
}

/// A synchronous per-surface counter, called serially by the surface owner.
/// A pair of closures `(load, save)` implements this trait. Stores with an
/// atomic increment may override [`Self::record_visit`].
///
/// Store keys passed to these methods are the app's original surface names.
/// Persistent adapters can use [`visit_key`] to isolate their namespace.
pub trait VisitCounterStore {
    /// Returns zero for a missing key and `None` if reading failed.
    fn load(&self, surface: &str) -> Option<u32>;

    /// Attempts to persist the new count, returning whether it succeeded.
    fn save(&self, surface: &str, count: u32) -> bool;

    /// Records a visit, saturating at `u32::MAX`. A failed read falls back to
    /// the first visit without overwriting an unknown count. A failed write
    /// still yields the current visit for this open.
    fn record_visit(&self, surface: &str) -> u32 {
        let Some(previous) = self.load(surface) else { return 1 };
        let next = previous.saturating_add(1);
        if next != previous {
            let _ = self.save(surface, next);
        }
        next
    }
}

impl<R, W> VisitCounterStore for (R, W)
where
    R: Fn(&str) -> Option<u32>,
    W: Fn(&str, u32) -> bool,
{
    fn load(&self, surface: &str) -> Option<u32> {
        self.0(surface)
    }

    fn save(&self, surface: &str, count: u32) -> bool {
        self.1(surface, count)
    }
}

/// Session-local counters. Clones share storage. Only new surfaces allocate.
#[derive(Clone, Debug, Default)]
pub struct MemoryVisitStore(Rc<RefCell<HashMap<String, u32>>>);

impl VisitCounterStore for MemoryVisitStore {
    fn load(&self, surface: &str) -> Option<u32> {
        Some(self.0.borrow().get(surface).copied().unwrap_or_default())
    }

    fn save(&self, surface: &str, count: u32) -> bool {
        let mut counters = self.0.borrow_mut();
        if let Some(value) = counters.get_mut(surface) {
            *value = count;
        } else {
            counters.insert(surface.to_owned(), count);
        }
        true
    }
}
