//! Row lifecycle strategies ([`LifecycleMode`]), recycled slot handle ([`RecycledSlot`]),
//! and [`use_recycling_state`] auto-reset hook.

use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, create_effect, untrack};

use crate::estimator::{ItemKey, ItemType};
use crate::recycle::{RecycleMode, RecyclePoolConfig, SlotId};
use crate::size_model::ItemLoadState;

/// Row mounting and reuse strategy for [`crate::view::VirtualList`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LifecycleMode {
    /// Default keyed mode: mounted rows are keyed by stable [`ItemKey`] (never raw index), so
    /// prepends and mid-list inserts preserve still-visible row subtrees without unmounting.
    #[default]
    Keyed,
    /// Opt-in slot recycling mode backed by [`crate::RenderStack`]: mounts a bounded pool of
    /// reusable slot subtrees per [`ItemType`] and rebinds reactive slot signals during scrolling
    /// with zero `NodeStore` node creation or destruction in steady state.
    Recycled(RecyclePoolConfig),
}

impl LifecycleMode {
    /// Converts to the sans-IO [`RecycleMode`] consumed by [`crate::RenderStack`].
    #[inline(always)]
    pub const fn to_recycle_mode(self) -> RecycleMode {
        match self {
            Self::Keyed => RecycleMode::Keyed,
            Self::Recycled(cfg) => RecycleMode::Recycled(cfg),
        }
    }

    /// Returns `true` when slot recycling is enabled.
    #[inline(always)]
    pub const fn is_recycled(self) -> bool {
        matches!(self, Self::Recycled(_))
    }
}

/// Reactive handle passed to `render_recycled_item` for a single pooled slot in
/// [`LifecycleMode::Recycled`].
///
/// The slot's `NodeStore` subtree is mounted once and reused across items of the same
/// [`ItemType`]; `index`, `key`, and `epoch` update reactively whenever the slot is reassigned.
#[derive(Clone, Copy, Debug)]
pub struct RecycledSlot {
    /// Stable physical slot identifier allocated by [`crate::RenderStack`].
    pub slot_id: SlotId,
    /// Current logical item index bound to this slot.
    pub index: ReadSignal<usize>,
    /// Current stable [`ItemKey`] bound to this slot.
    pub key: ReadSignal<ItemKey>,
    /// Monotonic reuse counter (`0` on initial mount, incremented on every recycle).
    pub epoch: ReadSignal<u64>,
    /// Immutable item archetype assigned to this slot.
    pub item_type: ItemType,
}

/// Allocates slot-local reactive state that automatically resets to `init()` whenever `slot.epoch`
/// increments on recycle.
///
/// On initial mount (`epoch` unchanged), `init()` runs exactly once. When the slot is reassigned
/// to a different item, `slot.epoch` advances and the signal resets to a fresh `init()` value
/// without recreating any `NodeStore` nodes.
pub fn use_recycling_state<T: 'static>(
    slot: RecycledSlot,
    init: impl Fn() -> T + 'static,
) -> LocalSignal<T> {
    let state = LocalSignal::new(init());
    let initial_epoch = untrack(|| slot.epoch.get());
    let last_epoch = StoredValue::new(initial_epoch);
    create_effect(move || {
        let cur_epoch = slot.epoch.get();
        let recycled = last_epoch.with_mut(|prev| {
            if *prev != cur_epoch {
                *prev = cur_epoch;
                true
            } else {
                false
            }
        });
        if recycled {
            state.set(untrack(&init));
        }
    });
    state
}

/// Reactive signals backing one mounted item in [`LifecycleMode::Keyed`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyedRowSignals {
    pub index: LocalSignal<usize>,
    pub main_offset: LocalSignal<f32>,
    pub cross_offset: LocalSignal<f32>,
    pub cross_size: LocalSignal<f32>,
    pub fixed_main_size: LocalSignal<Option<f32>>,
    pub load_state: LocalSignal<ItemLoadState>,
    pub item_type: ItemType,
}

/// Reactive signals backing one mounted reusable slot in [`LifecycleMode::Recycled`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct RecycledSlotSignals {
    pub slot_id: SlotId,
    pub item_type: ItemType,
    pub index: LocalSignal<usize>,
    pub key: LocalSignal<ItemKey>,
    pub epoch: LocalSignal<u64>,
    pub active: LocalSignal<bool>,
    pub main_offset: LocalSignal<f32>,
    pub cross_offset: LocalSignal<f32>,
    pub cross_size: LocalSignal<f32>,
    pub fixed_main_size: LocalSignal<Option<f32>>,
    pub load_state: LocalSignal<ItemLoadState>,
}

impl RecycledSlotSignals {
    /// Produces the public read-only [`RecycledSlot`] handle for user render callbacks.
    #[inline]
    pub fn as_public(self) -> RecycledSlot {
        RecycledSlot {
            slot_id: self.slot_id,
            index: self.index.read_only(),
            key: self.key.read_only(),
            epoch: self.epoch.read_only(),
            item_type: self.item_type,
        }
    }
}
