//! Dense refcounted table mapping integer slot indices to detached [`Trigger`]s with version
//! deduplication and immediate recycling back into `ReactiveRuntime` on refcount zero.

use crate::Trigger;

struct SlotTriggerEntry {
    trigger: Trigger,
    last_ver: u32,
    refcount: u32,
}

/// Refcounted per-slot [`Trigger`] table shared by reactive bridges (`nativeview-query-view`,
/// `nativeview-sync-view`) for zero-allocation steady-state slot notifications.
#[derive(Default)]
pub struct SlotTriggerTable {
    entries: Vec<Option<SlotTriggerEntry>>,
}

impl SlotTriggerTable {
    /// Creates an empty table with pre-reserved slot capacity.
    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
        }
    }

    /// Acquires (or increments the refcount on) the detached [`Trigger`] for `index`.
    pub fn acquire(&mut self, index: usize, initial_ver: u32) -> Trigger {
        if index >= self.entries.len() {
            self.entries.resize_with(index + 1, || None);
        }
        if let Some(entry) = self.entries[index].as_mut() {
            entry.refcount = entry.refcount.saturating_add(1);
            return entry.trigger;
        }
        let trigger = Trigger::new_detached();
        self.entries[index] = Some(SlotTriggerEntry {
            trigger,
            last_ver: initial_ver,
            refcount: 1,
        });
        trigger
    }

    /// Decrements the refcount for `index`, returning the detached [`Trigger`] to dispose outside
    /// any outer borrow once its refcount reaches zero.
    pub fn release(&mut self, index: usize) -> Option<Trigger> {
        let entry = self.entries.get_mut(index)?.as_mut()?;
        entry.refcount = entry.refcount.saturating_sub(1);
        if entry.refcount == 0 {
            self.entries[index].take().map(|e| e.trigger)
        } else {
            None
        }
    }

    /// Pushes the live trigger at `index` into `out` iff its stored version differs from `ver`.
    #[inline]
    pub fn push_if_changed(&mut self, index: usize, ver: u32, out: &mut Vec<Trigger>) {
        if let Some(entry) = self.entries.get_mut(index).and_then(Option::as_mut)
            && entry.last_ver != ver
        {
            entry.last_ver = ver;
            out.push(entry.trigger);
        }
    }

    /// Drains every live trigger so the caller can dispose them outside borrows on unmount.
    pub fn drain_all(&mut self) -> Vec<Trigger> {
        self.entries
            .drain(..)
            .flatten()
            .map(|entry| entry.trigger)
            .collect()
    }

    /// Returns the live [`Trigger`] currently stored at `index`, if any.
    #[inline]
    pub fn trigger_at(&self, index: usize) -> Option<Trigger> {
        self.entries
            .get(index)
            .and_then(Option::as_ref)
            .map(|e| e.trigger)
    }

    /// Returns the count of currently live slot triggers.
    #[inline]
    pub fn live_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }
}

/// Notifies `triggers`, coalescing via [`crate::batch`] when more than one trigger fired.
#[inline]
pub fn notify_triggers(triggers: &[Trigger]) {
    if triggers.len() == 1 {
        triggers[0].notify();
    } else if triggers.len() > 1 {
        crate::batch(|| {
            for &trig in triggers {
                trig.notify();
            }
        });
    }
}
