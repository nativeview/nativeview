//! Row lifecycle strategies ([`LifecycleMode`]), recycled slot handle ([`RecycledSlot`]),
//! and [`use_recycling_state`] auto-reset hook.

use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, create_effect, untrack};

use crate::estimator::{ItemKey, ItemType};
use crate::recycle::{ContentRebind, RecycleMode, RecyclePoolConfig, SlotId};
use crate::size_model::ItemLoadState;
use crate::view::engine::types::MountedItemInit;
use crate::view::slot::{Slot, SlotBinding};

/// Row mounting and reuse strategy of the virtualized views.
///
/// In every mode an item's content is mounted under its stable [`ItemKey`] (never the raw index):
/// it stays mounted while the item is in the window, also across prepends and inserts, and is
/// unmounted when the item leaves. The default is [`Self::STALE`] on the web, where mounting
/// content is what a fast scroll waits for, and [`Self::Keyed`] elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleMode {
    /// Every item gets its own wrapper node, mounted and unmounted with it.
    Keyed,
    /// Wrapper nodes are reused: a slot whose item left the window moves to an entering item.
    /// `render_item` content is swapped when it does; `render_recycled_item` content is mounted
    /// once per slot and updated through [`RecycledSlot`], with no node created or destroyed in
    /// steady state. [`RecyclePoolConfig::rebind`] decides when.
    Recycled(RecyclePoolConfig),
}

impl Default for LifecycleMode {
    fn default() -> Self {
        if nativeview_style::PlatformKind::runtime().is_web() {
            Self::STALE
        } else {
            Self::Keyed
        }
    }
}

impl LifecycleMode {
    /// Recycled slots that keep showing the previous item's content until the new one's fits into
    /// a frame ([`ContentRebind::Stale`]), so fast scrolling never shows an empty row.
    pub const STALE: Self = Self::Recycled(RecyclePoolConfig {
        max_pool_size: 64,
        max_per_type: 32,
        rebind: ContentRebind::Stale,
    });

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

/// Reactive signals backing one mounted slot. Place and size belong to the assigned item; `index`,
/// `key`, `epoch`, and `load_state` to the shown one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SlotSignals {
    pub slot_id: SlotId,
    pub item_type: ItemType,
    pub binding: SlotBinding<ItemKey>,
    pub active: LocalSignal<bool>,
    pub index: LocalSignal<usize>,
    pub key: LocalSignal<ItemKey>,
    pub epoch: LocalSignal<u64>,
    pub load_state: LocalSignal<ItemLoadState>,
    pub main_offset: LocalSignal<f32>,
    pub cross_offset: LocalSignal<f32>,
    pub cross_size: LocalSignal<f32>,
    pub fixed_main_size: LocalSignal<Option<f32>>,
    /// Main size the slot is held at while it shows another item's content, so rows below it do
    /// not move with that content's size.
    pub held_main_size: LocalSignal<Option<f32>>,
}

impl Slot<ItemKey> for SlotSignals {
    fn binding(&self) -> SlotBinding<ItemKey> {
        self.binding
    }
}

impl SlotSignals {
    pub(crate) fn new(slot_id: SlotId, init: &MountedItemInit) -> Self {
        Self {
            slot_id,
            item_type: init.item_type,
            binding: SlotBinding::new(init.active.then_some(init.key)),
            active: LocalSignal::new(init.active),
            index: LocalSignal::new(init.index),
            key: LocalSignal::new(init.key),
            epoch: LocalSignal::new(init.epoch),
            load_state: LocalSignal::new(init.load_state),
            main_offset: LocalSignal::new(init.main_offset),
            cross_offset: LocalSignal::new(init.cross_offset),
            cross_size: LocalSignal::new(init.cross_size),
            fixed_main_size: LocalSignal::new(init.fixed_main_size),
            held_main_size: LocalSignal::new(None),
        }
    }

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
