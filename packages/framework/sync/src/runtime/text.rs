//! Synced texts on a [`RoomHandle`]: edits, undo, cached reads, and changes as ranges.

use core::any::TypeId;
use core::ops::Range;

use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::{
    AnchorBias, AnchorPosition, MarkKind, TextAnchor, TextHistory, TextMarkSpan, TextStep, TextUndo,
};

use super::{RoomHandle, RuntimeState, SyncRoomBackend};
use crate::doc::{SyncedTextChange, TextCommand, TextRevision, TextUpdate, text_record};
use crate::handles::SharedAny;
use crate::presence::SyncedSelection;
use crate::{Shared, StateKey, SyncError, SyncSlotId, SyncTextKey};

impl SyncRoomBackend {
    fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<Vec<TextStep>, SyncError> {
        match self {
            Self::Client(c) => c.edit_text(key, command, now_ms),
            Self::InProcess(ip) => {
                let steps = ip.doc.edit_text(key, command, now_ms)?;
                let records = steps.iter().map(|s| text_record(key, s.op.clone()));
                ip.host_records.extend(records);
                Ok(steps)
            }
        }
    }
}

/// Edits one synced text inside [`RoomHandle::edit_text`]. All edits of one call are undone
/// together.
pub struct TextEditor<'a> {
    backend: &'a mut SyncRoomBackend,
    history: &'a mut TextHistory<StateKey>,
    key: StateKey,
    now_ms: u64,
    join: bool,
}

impl TextEditor<'_> {
    /// The text with all edits so far.
    pub fn as_str(&self) -> &str {
        self.backend
            .doc()
            .read_text(self.key)
            .map_or("", |t| t.as_str())
    }

    /// Inserts `text` at byte `at`.
    pub fn insert(&mut self, at: usize, text: &str) -> Result<(), SyncError> {
        self.apply(&TextCommand::Insert { at, text })
    }

    /// Deletes a byte range.
    pub fn delete(&mut self, range: Range<usize>) -> Result<(), SyncError> {
        self.apply(&TextCommand::Delete(range))
    }

    /// Replaces a byte range. The new text takes the formatting around the old one.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), SyncError> {
        if !text.is_empty() {
            self.insert(range.end, text)?;
        }
        if !range.is_empty() {
            self.delete(range)?;
        }
        Ok(())
    }

    /// Sets a kind of formatting on a byte range, or clears it with `None`.
    pub fn mark(
        &mut self,
        range: Range<usize>,
        kind: MarkKind,
        value: Option<CrdtValue>,
    ) -> Result<(), SyncError> {
        self.apply(&TextCommand::Mark { range, kind, value })
    }

    fn apply(&mut self, command: &TextCommand<'_>) -> Result<(), SyncError> {
        for step in self.backend.edit_text(self.key, command, self.now_ms)? {
            if let Some(undo) = step.undo {
                self.history.record(self.key, undo, self.join);
                self.join = true;
            }
        }
        Ok(())
    }
}

impl RoomHandle {
    /// Runs `edit` as one step of the undo history. With `join`, the step continues the previous
    /// one, for example while the user keeps typing.
    ///
    /// `edit` runs while the room is locked and must not call the room itself.
    pub fn edit_text<R>(
        &self,
        key: SyncTextKey,
        join: bool,
        edit: impl FnOnce(&mut TextEditor<'_>) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        self.commit(|st| {
            edit(&mut TextEditor {
                now_ms: st.clock.now_ms(),
                backend: &mut st.backend,
                history: &mut st.text_history,
                key: key.state_key(),
                join,
            })
        })
    }

    /// Reverts the last local text edit in this room, in whichever text it was made. Text and
    /// formatting of others stay. Returns `false` when there is nothing to undo.
    pub fn undo_text(&self) -> Result<bool, SyncError> {
        self.shift_history(|history, revert| history.undo(revert))
    }

    /// Reverts the last [`Self::undo_text`].
    pub fn redo_text(&self) -> Result<bool, SyncError> {
        self.shift_history(|history, revert| history.redo(revert))
    }

    fn shift_history(
        &self,
        shift: impl FnOnce(
            &mut TextHistory<StateKey>,
            &mut dyn FnMut(&StateKey, &TextUndo) -> Result<Vec<TextStep>, SyncError>,
        ) -> Result<bool, SyncError>,
    ) -> Result<bool, SyncError> {
        self.commit(|st| {
            let RuntimeState {
                backend,
                clock,
                text_history,
                ..
            } = st;
            shift(text_history, &mut |key, undo| {
                backend.edit_text(*key, &TextCommand::Revert(undo), clock.now_ms())
            })
        })
    }

    /// Whether [`Self::undo_text`] and [`Self::redo_text`] have something to do.
    pub fn text_history_state(&self) -> (bool, bool) {
        self.0
            .state
            .with(|st| (st.text_history.can_undo(), st.text_history.can_redo()))
    }

    /// The whole text in `slot`, cached until it changes (**0 allocs** on a warm hit).
    pub fn read_text_slot(&self, slot: SyncSlotId) -> Shared<str> {
        self.0.state.with(|st| {
            let version = st.backend.doc().meta(slot).map_or(0, |m| m.data_version);
            let ty = TypeId::of::<Shared<str>>();
            if let Some(Some((cached, cached_ty, any))) = st.list_caches.get(slot.index())
                && *cached == version
                && *cached_ty == ty
                && let Some(hit) = any.downcast::<Shared<str>>()
            {
                return Shared::clone(&*hit);
            }
            let text = st.backend.doc().read_text_slot(slot);
            let built: Shared<str> = Shared::from(text.map_or("", |t| t.as_str()));
            if slot.index() >= st.list_caches.len() {
                st.list_caches.resize_with(slot.index() + 1, || None);
            }
            let any = SharedAny::from_shared(Shared::new(Shared::clone(&built)));
            st.list_caches[slot.index()] = Some((version, ty, any));
            built
        })
    }

    /// Effective formatting of the text in `slot`.
    pub fn text_marks_slot(&self, slot: SyncSlotId) -> Vec<TextMarkSpan> {
        self.0.state.with(|st| {
            let text = st.backend.doc().read_text_slot(slot);
            text.map_or_else(Vec::new, |t| t.mark_spans())
        })
    }

    /// Current revision of the text in `slot`.
    pub fn text_revision_slot(&self, slot: SyncSlotId) -> TextRevision {
        self.0.state.with(|st| st.backend.doc().text_revision(slot))
    }

    /// Appends what changed in `slot` since `seen` to `out` and moves `seen` forward.
    pub fn text_changes_slot(
        &self,
        slot: SyncSlotId,
        seen: &mut TextRevision,
        out: &mut Vec<SyncedTextChange>,
    ) -> TextUpdate {
        self.0
            .state
            .with(|st| st.backend.doc().text_changes_since(slot, seen, out))
    }

    /// Creates a stable position in the text under `key`.
    pub fn text_anchor(
        &self,
        key: SyncTextKey,
        offset: usize,
        bias: AnchorBias,
    ) -> Result<TextAnchor, SyncError> {
        self.0
            .state
            .with(|st| st.backend.doc().text_anchor(key.state_key(), offset, bias))
    }

    /// Current place of a stable position in the text under `key`.
    pub fn resolve_text_anchor(
        &self,
        key: SyncTextKey,
        anchor: &TextAnchor,
    ) -> Option<AnchorPosition> {
        self.0.state.with(|st| {
            st.backend
                .doc()
                .resolve_text_anchor(key.state_key(), anchor)
        })
    }

    /// Describes a selection from `anchor` to `head` (equal for a caret) for presence metadata.
    pub fn text_selection(
        &self,
        key: SyncTextKey,
        anchor: usize,
        head: usize,
    ) -> Result<SyncedSelection, SyncError> {
        // The ends stick to the selected text, so it does not grow when others type next to it. A
        // caret stays behind the character it follows.
        let (anchor_bias, head_bias) = match anchor.cmp(&head) {
            core::cmp::Ordering::Less => (AnchorBias::Right, AnchorBias::Left),
            core::cmp::Ordering::Equal => (AnchorBias::Left, AnchorBias::Left),
            core::cmp::Ordering::Greater => (AnchorBias::Left, AnchorBias::Right),
        };
        Ok(SyncedSelection {
            text: key,
            anchor: self.text_anchor(key, anchor, anchor_bias)?,
            head: self.text_anchor(key, head, head_bias)?,
        })
    }

    /// Current byte offsets `(anchor, head)` of a selection, or `None` while its text has not
    /// arrived.
    pub fn resolve_text_selection(&self, selection: &SyncedSelection) -> Option<(usize, usize)> {
        let at = |anchor| {
            let place = self.resolve_text_anchor(selection.text, anchor)?;
            Some(place.offset)
        };
        Some((at(&selection.anchor)?, at(&selection.head)?))
    }
}
