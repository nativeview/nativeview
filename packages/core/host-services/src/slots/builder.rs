//! Mutable builder for constructing an immutable [`ServiceSlots`] snapshot.

use std::sync::Arc;

use super::table::{OwnedSlot, StagedTable};
use super::{ServiceSlot, ServiceSlotId, ServiceSlots};

/// Mutable builder producing an immutable [`ServiceSlots`] snapshot.
#[derive(Default)]
pub struct ServiceSlotsBuilder {
    pub(super) slots: Vec<Option<OwnedSlot>>,
}

impl ServiceSlotsBuilder {
    /// Creates an empty [`ServiceSlotsBuilder`].
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        Self { slots: Vec::new() }
    }

    /// Registers `service` at `T::SLOT` (replacing any prior entry at that slot).
    #[inline]
    pub fn insert<T: ServiceSlot + ?Sized>(&mut self, service: Arc<T>) -> &mut Self {
        self.insert_at::<T>(T::SLOT, service)
    }

    /// Registers `service` at an explicit dense [`ServiceSlotId`].
    pub fn insert_at<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        slot: ServiceSlotId,
        service: Arc<T>,
    ) -> &mut Self {
        let idx = slot.as_usize();
        if idx >= self.slots.len() {
            self.slots.resize_with(idx + 1, || None);
        }
        self.slots[idx] = Some(OwnedSlot::new::<T>(service));
        self
    }

    /// Wraps concrete `service` in a single `Arc<T>` and registers it at `T::SLOT`.
    #[inline]
    pub fn insert_value<T: ServiceSlot + Sized>(&mut self, service: T) -> &mut Self {
        self.insert::<T>(Arc::new(service))
    }

    /// Wraps concrete `service` in a single `Arc<T>` and registers it at `slot`.
    #[inline]
    pub fn insert_value_at<T: Send + Sync + 'static>(
        &mut self,
        slot: ServiceSlotId,
        service: T,
    ) -> &mut Self {
        self.insert_at::<T>(slot, Arc::new(service))
    }

    /// Builder-style variant of [`Self::insert`].
    #[must_use]
    #[inline]
    pub fn set<T: ServiceSlot + ?Sized>(mut self, service: Arc<T>) -> Self {
        self.insert::<T>(service);
        self
    }

    /// Builder-style variant of [`Self::insert_at`].
    #[must_use]
    #[inline]
    pub fn set_at<T: ?Sized + Send + Sync + 'static>(
        mut self,
        slot: ServiceSlotId,
        service: Arc<T>,
    ) -> Self {
        self.insert_at::<T>(slot, service);
        self
    }

    /// Builder-style variant of [`Self::insert_value`].
    #[must_use]
    #[inline]
    pub fn set_value<T: ServiceSlot + Sized>(mut self, service: T) -> Self {
        self.insert_value::<T>(service);
        self
    }

    /// Builder-style variant of [`Self::insert_value_at`].
    #[must_use]
    #[inline]
    pub fn set_value_at<T: Send + Sync + 'static>(
        mut self,
        slot: ServiceSlotId,
        service: T,
    ) -> Self {
        self.insert_value_at::<T>(slot, service);
        self
    }

    /// Clears `slot` if populated.
    #[inline]
    pub fn remove(&mut self, slot: ServiceSlotId) -> &mut Self {
        if let Some(entry) = self.slots.get_mut(slot.as_usize()) {
            *entry = None;
        }
        self
    }

    /// Builder-style variant of [`Self::remove`].
    #[must_use]
    #[inline]
    pub fn without(mut self, slot: ServiceSlotId) -> Self {
        self.remove(slot);
        self
    }

    /// Freezes the registered slots into an immutable, lock-free [`ServiceSlots`] snapshot.
    #[must_use]
    pub fn build(mut self) -> ServiceSlots {
        while self.slots.last().is_some_and(Option::is_none) {
            let _ = self.slots.pop();
        }
        if self.slots.is_empty() {
            return ServiceSlots::EMPTY;
        }
        let mut staged = StagedTable::with_capacity(self.slots.len());
        for entry in self.slots {
            match entry {
                Some(owned) => {
                    let (hot, vt) = owned.into_parts();
                    staged.push_slot(hot, vt);
                }
                None => staged.push_empty(),
            }
        }
        ServiceSlots::from_staged(staged)
    }
}
