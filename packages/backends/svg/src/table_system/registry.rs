//! Slot-indexed [`SvgTableRegistry`] backed by [`nativeview_compositor::RetainedTableRegistry`].

use std::ops::Deref;
use std::sync::Arc;

use nativeview_compositor::RetainedTableRegistry;
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistryIter};

use super::SvgTableSystem;

/// Zero-allocation iterator over registered [`SvgTableSystem`]s in registration (paint) order.
pub type SvgTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SvgTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SvgMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SvgTableSystem>>;

/// Slot-indexed registry of [`SvgTableSystem`] plugins.
///
/// Derefs to [`RetainedTableRegistry`] for all shared slot lookup, phase bitmask, watcher,
/// removal, reset, and commit-preparation operations.
#[derive(Default)]
pub struct SvgTableRegistry {
    inner: RetainedTableRegistry<Arc<dyn SvgTableSystem>>,
}

impl Deref for SvgTableRegistry {
    type Target = RetainedTableRegistry<Arc<dyn SvgTableSystem>>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl SvgTableRegistry {
    /// Creates an empty [`SvgTableRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an [`SvgTableSystem`] plugin at its [`nativeview_compositor::CompositorTableSystem::slot`].
    pub fn register<S: SvgTableSystem>(&mut self, system: S) -> &mut Self {
        let sys: Arc<dyn SvgTableSystem> = Arc::new(system);
        self.inner.register(sys);
        self
    }
}
