//! Synced texts on a [`RoomHandle`]: edits, undo, cached reads, and changes as ranges.

use core::any::TypeId;
use core::ops::Range;

use nativeview_crdt::text::{
    AnchorBias, AnchorPosition, IdSpan, MarkKind, PassageState, TextAnchor, TextDeletion,
    TextMarkSpan, TextPassage,
};
use nativeview_crdt::{CrdtRecord, CrdtValue, History, OpId, Step, TextSeq};

use super::{RoomHandle, RuntimeState, SyncRoomBackend};
use crate::doc::{SyncedTextChange, TextCommand, TextRevision, TextUpdate};
use crate::handles::SharedAny;
use crate::presence::SyncedSelection;
use crate::{Shared, StateKey, SyncError, SyncSlotId, SyncTextKey};

impl SyncRoomBackend {
    fn edit_text(
        &mut self,
        key: StateKey,
        command: &TextCommand<'_>,
        now_ms: u64,
    ) -> Result<CrdtRecord, SyncError> {
        match self {
            Self::Client(c) => c.edit_text(key, command, now_ms),
            Self::InProcess(ip) => {
                let record = ip.doc.edit_text(key, command, now_ms)?;
                ip.host_records.push(record.clone());
                Ok(record)
            }
        }
    }

    fn restore_text(
        &mut self,
        key: StateKey,
        chars: &[IdSpan],
        now_ms: u64,
    ) -> Result<Option<CrdtRecord>, SyncError> {
        match self {
            Self::Client(c) => c.restore_text(key, chars, now_ms),
            Self::InProcess(ip) => {
                let Some(about) = ip.doc.restoring(key, chars) else {
                    return Ok(None);
                };
                let about = vec![about];
                let known = ip.doc.says().counting(&about, None);
                let first = ip.host_records.len();
                ip.doc.say(false, about, known, &mut ip.host_records)?;
                Ok(ip.host_records.get(first).cloned())
            }
        }
    }

    fn shift(
        &mut self,
        history: &mut History,
        redo: bool,
        now_ms: u64,
    ) -> Result<bool, SyncError> {
        match self {
            Self::Client(c) if redo => c.redo(history, now_ms),
            Self::Client(c) => c.undo(history, now_ms),
            Self::InProcess(ip) => {
                let first = ip.host_records.len();
                let acted = ip.doc.shift(history, redo, &mut ip.host_records);
                for record in &ip.host_records[first..] {
                    ip.doc.settle(record, u64::MAX);
                }
                acted
            }
        }
    }
}

/// Edits one synced text inside [`RoomHandle::edit_text`]. All edits of one call are undone
/// together.
pub struct TextEditor<'a> {
    backend: &'a mut SyncRoomBackend,
    history: &'a mut History,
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

    /// Brings back deleted characters, whoever deleted them ([`RoomHandle::text_deletions`]). They
    /// return with their formatting, comments, and author. The room may refuse it.
    pub fn restore(&mut self, chars: &[IdSpan]) -> Result<(), SyncError> {
        let said = self
            .backend
            .restore_text(self.key, chars, self.now_ms)?;
        if let Some(record) = said {
            self.record(&record);
        }
        Ok(())
    }

    fn record(&mut self, record: &CrdtRecord) {
        let mut step = Step::default();
        step.add(record);
        self.history.record(step, self.join);
        self.join = true;
    }

    fn apply(&mut self, command: &TextCommand<'_>) -> Result<(), SyncError> {
        let record = self.backend.edit_text(self.key, command, self.now_ms)?;
        self.record(&record);
        Ok(())
    }
}

impl RuntimeState {
    /// Begins the unit of one step. Returns its first operation, or `None` inside another unit.
    fn begin_text_unit(&mut self) -> Option<OpId> {
        let doc = self.backend.doc();
        let first = OpId::new(doc.local_peer(), doc.last_local_seq() + 1);
        self.backend.begin_unit().then_some(first)
    }

    /// Ends the unit of one step. If it failed, the history forgets what it did.
    fn finish_text_unit<R>(
        &mut self,
        unit: Option<OpId>,
        now_ms: u64,
        out: Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        let Some(first) = unit else {
            return out;
        };
        let last = self.backend.doc().last_local_seq();
        let ended = self.backend.end_unit(out.is_ok(), now_ms);
        let out = out.and_then(|out| ended.map(|()| out));
        if out.is_err() && last >= first.seq {
            let ids = IdSpan::new(first, (last - first.seq + 1) as u32);
            self.text_history.forget(ids);
        }
        out
    }
}

impl RoomHandle {
    /// Runs `edit` as one step of the undo history. With `join`, the step continues the previous
    /// one, for example while the user keeps typing.
    ///
    /// The room accepts all edits of one call or none ([`Self::unit`]). If `edit` fails, nothing of it
    /// stays.
    ///
    /// `edit` runs while the room is locked and must not call the room itself.
    pub fn edit_text<R>(
        &self,
        key: SyncTextKey,
        join: bool,
        edit: impl FnOnce(&mut TextEditor<'_>) -> Result<R, SyncError>,
    ) -> Result<R, SyncError> {
        self.commit(|st| {
            let now_ms = st.clock.now_ms();
            let unit = st.begin_text_unit();
            let out = edit(&mut TextEditor {
                now_ms,
                backend: &mut st.backend,
                history: &mut st.text_history,
                key: key.state_key(),
                join,
            });
            st.finish_text_unit(unit, now_ms, out)
        })
    }

    /// Reverts the last local text edit in this room, in whichever text it was made. Text and
    /// formatting of others stay. Returns `false` when there is nothing to undo.
    ///
    /// One call is one step, also when others have already changed the same text so that nothing
    /// visible comes of it.
    pub fn undo_text(&self) -> Result<bool, SyncError> {
        self.shift_history(false)
    }

    /// Reverts the last [`Self::undo_text`].
    pub fn redo_text(&self) -> Result<bool, SyncError> {
        self.shift_history(true)
    }

    fn shift_history(&self, redo: bool) -> Result<bool, SyncError> {
        self.commit(|st| {
            let now_ms = st.clock.now_ms();
            let unit = st.begin_text_unit();
            let RuntimeState {
                backend,
                text_history,
                ..
            } = st;
            let out = backend.shift(text_history, redo, now_ms);
            st.finish_text_unit(unit, now_ms, out)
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

    /// Describes the passage at a byte range as it is now, to find out later with
    /// [`Self::text_passage_state`] whether it still says the same.
    pub fn text_passage(
        &self,
        key: SyncTextKey,
        range: Range<usize>,
    ) -> Result<TextPassage, SyncError> {
        self.with_text(key, |text| Ok(text.passage(range)?))
    }

    /// Whether `passage` still says what it said.
    pub fn text_passage_state(&self, key: SyncTextKey, passage: &TextPassage) -> PassageState {
        self.with_text(key, |text| text.passage_state(passage))
    }

    /// Everything that is deleted in a text right now: who deleted it, and which characters.
    /// [`TextEditor::restore`] brings it back.
    pub fn text_deletions(&self, key: SyncTextKey) -> Vec<TextDeletion> {
        self.with_text(key, TextSeq::deletions)
    }

    /// Reads the text under `key`. One nobody has written to yet is empty.
    fn with_text<R>(&self, key: SyncTextKey, read: impl FnOnce(&TextSeq) -> R) -> R {
        self.0
            .state
            .with(|st| match st.backend.doc().read_text(key.state_key()) {
                Some(text) => read(text),
                None => read(&TextSeq::new()),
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

    /// Registers an optimistic block-creation op with its associated text slot key so that if the
    /// room refuses the block, words typed into `text_key` surface via [`Self::orphaned_texts`].
    pub fn watch_block_text(&self, block_op: OpId, text_key: StateKey) {
        self.0.state.with(|st| {
            if let SyncRoomBackend::Client(c) = &mut st.backend {
                c.watch_block_text(block_op, text_key);
            }
        });
    }

    /// Returns pending orphaned-block text diagnostics captured when optimistic block creation
    /// was refused by room policy.
    pub fn orphaned_texts(&self) -> Vec<crate::client::OrphanedText> {
        self.0.state.with(|st| match &st.backend {
            SyncRoomBackend::Client(c) => c.orphaned_texts().to_vec(),
            SyncRoomBackend::InProcess(_) => Vec::new(),
        })
    }

    /// Drains and returns all pending orphaned-block text diagnostics, waking UI observers if any
    /// were drained.
    pub fn take_orphaned_texts(&self) -> Vec<crate::client::OrphanedText> {
        let (out, wake) = self.0.state.with(|st| {
            let out = match &mut st.backend {
                SyncRoomBackend::Client(c) => c.take_orphaned_texts(),
                SyncRoomBackend::InProcess(_) => Vec::new(),
            };
            let wake = (!out.is_empty())
                .then(|| st.sync_versions_and_pick_wake(false))
                .flatten();
            (out, wake)
        });
        if let Some(cb) = wake {
            cb();
        }
        out
    }
}
