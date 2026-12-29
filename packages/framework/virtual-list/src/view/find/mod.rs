//! Reactive find-in-page controller ([`VirtualFindController`]), recycled-slot highlight hooks,
//! and keyboard shortcut / focus-restoration modifiers for virtualized lists.

mod controller;
mod keyboard;
mod scroll;

use nativeview_reactive::Memo;
use nativeview_view::IntoProp;

use crate::find::ItemFindHighlights;
use crate::view::recycled::RecycledSlot;

pub use controller::VirtualFindController;
pub(crate) use keyboard::is_ime_key_event;
pub use keyboard::{
    VirtualFindInputFocusModifier, VirtualFindKeyModifier, handle_find_key_event,
};

/// Reactive highlight hook returning [`ItemFindHighlights`] for `item_index` (static or reactive).
///
/// Backed by a deduplicating [`Memo`], so unrelated active-match transitions in other rows do not
/// re-run this item's downstream effects or text spans. Returns empty highlights cleanly if either
/// the index signal or find controller scope has been disposed.
pub fn use_virtual_find_highlights<M>(
    find: VirtualFindController,
    item_index: impl IntoProp<usize, M>,
) -> Memo<ItemFindHighlights> {
    let idx_prop = item_index.into_prop().into_copy();
    Memo::new(move || {
        let Ok(idx) = idx_prop.try_with(|&v| v) else {
            return ItemFindHighlights::default();
        };
        find.highlights_for_item(idx)
    })
}

/// Reactive highlight hook bound to a [`RecycledSlot`].
///
/// Immediately returns empty highlights whenever `slot.active` is `false` (pooled) or when either
/// the slot or find controller scope is disposed, and updates atomically as `slot.index` moves
/// across matched/unmatched rows without stale highlight bleed.
pub fn use_recycled_find_highlights(
    find: VirtualFindController,
    slot: RecycledSlot,
) -> Memo<ItemFindHighlights> {
    Memo::new(move || {
        if !slot.active.try_read().unwrap_or(false) {
            return ItemFindHighlights::default();
        }
        let Ok(idx) = slot.index.try_read() else {
            return ItemFindHighlights::default();
        };
        find.highlights_for_item(idx)
    })
}
