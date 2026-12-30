//! Reused slots: the app's handles ([`RecycledSlot`], [`RecycledCell`]), the [`use_recycling_state`]
//! reset hook, and the signals behind a row.

use nativeview_reactive::{LocalSignal, ReadSignal, StoredValue, create_effect, untrack};

use crate::estimator::{ItemKey, ItemType};
use crate::layout::{CellCoord, CellPin};
use crate::recycle::SlotId;
use crate::size_model::ItemLoadState;
use crate::view::engine::types::MountedItemInit;
use crate::view::slot::{Slot, SlotBinding};

/// Reactive handle passed to `render_recycled_item` for one reused slot.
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
    /// Whether the slot holds an item now. Without one it is not shown, and waits with the `index` it had last.
    pub active: ReadSignal<bool>,
    /// How much room the item has along the main axis. In a grid that is the height of the row, which its tallest item
    /// decides: a smaller one can draw its background as large as that, but must not take the room itself.
    pub main_size: ReadSignal<f32>,
    /// Immutable item archetype assigned to this slot.
    pub item_type: ItemType,
}

/// Reactive handle passed to `render_recycled_cell` for one reused slot of a [`crate::VirtualGrid2D`].
///
/// What is in the slot is mounted once and goes from cell to cell.
#[derive(Clone, Copy, Debug)]
pub struct RecycledCell {
    /// The cell whose content the slot has, or had last: while the slot is not in use, its content stays as it was.
    pub cell: ReadSignal<Option<CellCoord>>,
    /// Which part of the grid the slot is in. It never changes.
    pub pin: CellPin,
    pub(crate) assigned: ReadSignal<Option<CellCoord>>,
}

impl RecycledCell {
    /// The cell, as long as the slot is in use. Ids come from here: another slot can show the last cell of a hidden
    /// one by now.
    #[must_use]
    pub fn in_use(self) -> Option<CellCoord> {
        self.assigned.get().and_then(|_| self.cell.get())
    }
}

/// Allocates slot-local reactive state that automatically resets to `init()` whenever `slot.epoch`
/// increments on recycle.
///
/// On initial mount (`epoch` unchanged), `init()` runs exactly once. When the slot is reassigned
/// to a different item, `slot.epoch` advances and the signal resets to a fresh `init()` value
/// without recreating any `NodeStore` nodes.
pub fn use_recycling_state<T: 'static>(slot: RecycledSlot, init: impl Fn() -> T + 'static) -> LocalSignal<T> {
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
    pub main_size: LocalSignal<f32>,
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
            main_size: LocalSignal::new(init.main_size),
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
            active: self.active.read_only(),
            main_size: self.main_size.read_only(),
            item_type: self.item_type,
        }
    }
}
