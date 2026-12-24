//! Reactive hook for one synced text ([`use_synced_text`]).
//!
//! An editor must not replace its whole text when someone else types: it would lose the caret, the
//! selection, and an open IME composition. The hook therefore reports *changes*, as byte ranges in
//! order; every handle remembers what it has already seen.

use core::cell::Cell;
use core::ops::Range;

use nativeview_reactive::{StoredValue, on_cleanup};
use nativeview_sync::text::{AnchorBias, AnchorPosition, MarkKind, TextAnchor, TextMarkSpan};
use nativeview_sync::{
    CrdtValue, Shared, SyncError, SyncRejectReason, SyncSlotKind, SyncTextKey, SyncedSelection,
    SyncedTextChange, TextEditor, TextRevision, TextUpdate,
};

use crate::bridge::consume_bridge;
use crate::hooks::SlotBinding;
use crate::runtime::RoomHandle;

struct SyncedTextInner {
    binding: SlotBinding,
    key: SyncTextKey,
    seen: Cell<TextRevision>,
}

/// `Copy` reactive handle returned by [`use_synced_text`]. All offsets are UTF-8 bytes on character
/// boundaries.
#[derive(Clone, Copy)]
pub struct UseSyncedText {
    state: StoredValue<SyncedTextInner>,
}

impl UseSyncedText {
    fn room(&self) -> (RoomHandle, SyncTextKey) {
        self.state
            .with(|st| (st.binding.bridge.room().clone(), st.key))
    }

    fn tracked(&self) -> SlotBinding {
        let binding = self.state.with(|st| st.binding.clone());
        binding.track();
        binding
    }

    /// Returns the whole text (cached until it changes) and tracks it.
    pub fn get(&self) -> Shared<str> {
        let binding = self.tracked();
        binding.bridge.room().read_text_slot(binding.slot)
    }

    /// Returns the effective formatting and tracks it.
    pub fn marks(&self) -> Vec<TextMarkSpan> {
        let binding = self.tracked();
        binding.bridge.room().text_marks_slot(binding.slot)
    }

    /// Appends everything that changed since this handle last looked to `out`, and tracks the text.
    ///
    /// Each change refers to the text as it was right before it. Edits made through this room are
    /// included and flagged [`SyncedTextChange::local`]. After [`TextUpdate::Reset`], read
    /// [`Self::get`] again; that happens when more changed than the room remembers.
    pub fn changes(&self, out: &mut Vec<SyncedTextChange>) -> TextUpdate {
        let binding = self.tracked();
        self.state.with(|st| {
            let mut seen = st.seen.get();
            let update = binding
                .bridge
                .room()
                .text_changes_slot(binding.slot, &mut seen, out);
            st.seen.set(seen);
            update
        })
    }

    /// Inserts `text` at byte `at`.
    pub fn insert(&self, at: usize, text: &str) -> Result<(), SyncError> {
        self.edit(false, |e| e.insert(at, text))
    }

    /// Deletes a byte range.
    pub fn delete(&self, range: Range<usize>) -> Result<(), SyncError> {
        self.edit(false, |e| e.delete(range))
    }

    /// Replaces a byte range as one step of the undo history.
    pub fn replace(&self, range: Range<usize>, text: &str) -> Result<(), SyncError> {
        self.edit(false, |e| e.replace(range, text))
    }

    /// Sets a kind of formatting on a byte range, or clears it with `None`.
    pub fn mark(
        &self,
        range: Range<usize>,
        kind: MarkKind,
        value: Option<CrdtValue>,
    ) -> Result<(), SyncError> {
        self.edit(false, |e| e.mark(range, kind, value))
    }

    /// Runs several edits as one step of the undo history. With `join`, they continue the previous
    /// step, for example while the user keeps typing.
    pub fn edit<R>(
        &self,
        join: bool,
        edit: impl FnOnce(&mut TextEditor<'_>) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        let (room, key) = self.room();
        room.edit_text(key, join, edit)
    }

    /// Creates a stable position, for a comment or a link into the text.
    pub fn anchor(&self, offset: usize, bias: AnchorBias) -> Result<TextAnchor, SyncError> {
        let (room, key) = self.room();
        room.text_anchor(key, offset, bias)
    }

    /// Returns the current place of a stable position and tracks the text.
    pub fn resolve(&self, anchor: &TextAnchor) -> Option<AnchorPosition> {
        self.tracked();
        let (room, key) = self.room();
        room.resolve_text_anchor(key, anchor)
    }

    /// Describes a selection from `anchor` to `head` (equal for a caret) for presence metadata.
    pub fn selection(&self, anchor: usize, head: usize) -> Result<SyncedSelection, SyncError> {
        let (room, key) = self.room();
        room.text_selection(key, anchor, head)
    }

    /// Returns the current offsets `(anchor, head)` of a peer's selection in this text and tracks
    /// the text. `None` when it is in another text or refers to characters that have not arrived.
    pub fn resolve_selection(&self, selection: &SyncedSelection) -> Option<(usize, usize)> {
        self.tracked();
        let (room, key) = self.room();
        (selection.text == key)
            .then(|| room.resolve_text_selection(selection))
            .flatten()
    }

    /// Rebinds this handle to another text. [`Self::changes`] starts from what that text is now, so
    /// read [`Self::get`] after rebinding.
    pub fn rebind(&self, key: SyncTextKey) {
        if self.state.with(|st| st.key) == key {
            return;
        }
        let (bridge, old_slot, rebind_trigger) = self.state.with_mut(|st| {
            let (bridge, old_slot) = st.binding.rebind(key.state_key(), SyncSlotKind::Text);
            st.key = key;
            st.seen
                .set(bridge.room().text_revision_slot(st.binding.slot));
            (bridge, old_slot, st.binding.rebind_trigger)
        });
        SlotBinding::release_slot(&bridge, old_slot);
        rebind_trigger.notify();
    }

    /// Returns `true` while a local edit of this text awaits server `SyncAck`.
    pub fn is_pending_ack(&self) -> bool {
        self.state.with(|st| st.binding.clone()).is_pending_ack()
    }

    /// Returns the most recent server [`SyncRejectReason`] for this text, until the next local edit.
    pub fn last_rejected(&self) -> Option<SyncRejectReason> {
        self.state.with(|st| st.binding.clone()).last_rejected()
    }
}

/// Binds the current scope to a synced text.
///
/// Read the initial text with [`UseSyncedText::get`], then follow [`UseSyncedText::changes`].
pub fn use_synced_text(key: SyncTextKey) -> UseSyncedText {
    let bridge = consume_bridge();
    let binding = SlotBinding::acquire(&bridge, key.state_key(), SyncSlotKind::Text);
    let seen = Cell::new(bridge.room().text_revision_slot(binding.slot));
    let state = StoredValue::new(SyncedTextInner { binding, key, seen });

    on_cleanup(move || {
        if let Ok(binding) = state.try_with(|st| st.binding.clone()) {
            binding.release();
        }
    });

    UseSyncedText { state }
}
