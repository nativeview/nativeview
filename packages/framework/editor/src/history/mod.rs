//! Read-only inspection of the retained operations of one editor document.

mod diff;
mod restore;
mod timeline;

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{HlcTimestamp, NvCrdtDelta, PeerId, VersionVector};
use nativeview_sync::{RoomId, StateKey, SyncClient, SyncDoc, SyncError, SyncRandom};

use crate::{Editor, EditorError, Schema, Structure};

pub use diff::{BlockDiff, HistoryDiff, SpanDiff};

/// A complete unit, or a standalone operation/run. Its starting operation names it across
/// replicas. The author is `ids.id.peer`, resolvable through the room's people table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    /// Consecutive operation ids, including every character id of an insert.
    pub ids: IdSpan,
    /// Depth in the graph of retained dependencies. Ties are ordered by operation id.
    pub lamport: usize,
    /// Latest recorded hybrid timestamp in the unit. Only formatting records carry one.
    pub timestamp: Option<HlcTimestamp>,
    /// True for a recorded unit, including a one-record proposal.
    pub is_unit: bool,
    /// True when this revision includes decisions, undo, or redo statements.
    pub has_statements: bool,
    /// A suggestion awaiting a separate decision when first written.
    pub proposed: bool,
}

impl Revision {
    /// The peer who made this edit or decision.
    pub fn author(&self) -> PeerId {
        self.ids.id.peer
    }
}

/// An immutable view of one editor's retained history, independent of the live document and
/// undo stack. Index zero is empty. Revision `i` takes the document from index `i` to `i+1`.
///
/// The CRDT stores runs of adjacent typing and only the latest take-back of each statement.
/// Compaction can also discard operations. This is a causal linearization of what remains,
/// not a recording of wall-clock events or the order in which one client received them.
pub struct VersionHistory {
    key: StateKey,
    schema: Schema,
    source: (u64, u64, u64),
    peer: PeerId,
    frontier: VersionVector,
    compacted: VersionVector,
    revisions: Vec<Revision>,
    batches: Vec<NvCrdtDelta>,
}

/// The historical structure and the matching document for reading its text and marks.
/// Keep them together. Byte ranges in this structure belong to this document only.
pub struct HistorySnapshot {
    doc: SyncDoc,
    structure: Structure,
}

impl HistorySnapshot {
    /// The historical CRDT document.
    pub fn doc(&self) -> &SyncDoc {
        &self.doc
    }
    /// The historical blocks, open passages, and suggestions.
    pub fn structure(&self) -> &Structure {
        &self.structure
    }
}

impl Editor {
    /// Indexes the retained editor operations once. This never borrows or replaces the live cache.
    pub fn version_history(&self, doc: &SyncDoc) -> Result<VersionHistory, EditorError> {
        timeline::timeline(self, doc)
    }
}

impl VersionHistory {
    /// Number of transitions.
    pub fn len(&self) -> usize {
        self.revisions.len()
    }

    /// Whether only checkpoint zero exists.
    pub fn is_empty(&self) -> bool {
        self.revisions.is_empty()
    }

    /// Revisions in deterministic causal order.
    pub fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    /// Frontier through which the room may have discarded old operations.
    pub fn compacted_through(&self) -> &VersionVector {
        &self.compacted
    }

    fn check(&self, index: usize) -> Result<(), EditorError> {
        if index > self.len() {
            return Err(EditorError::OutOfRange {
                offset: index,
                len: self.len(),
            });
        }
        Ok(())
    }

    fn replay(&self, doc: &mut SyncDoc, from: usize, to: usize) -> Result<(), EditorError> {
        self.check(to)?;
        for batch in &self.batches[from..to] {
            doc.apply_delta(batch, 0)?;
        }
        // A late joiner can know that text existed without knowing its words. Never return
        // a shortened historical document as exact, or use one as the basis of a restore.
        if doc.meta_slice().iter().any(|meta| {
            doc.read_text(meta.state_key)
                .is_some_and(|seq| seq.missing_text().next().is_some())
        }) {
            return Err(SyncError::InvalidValue("checkpoint needs withheld text").into());
        }
        Ok(())
    }

    /// Reads any checkpoint in `0..=len()`. Fails if visible words were withheld from this peer.
    pub fn snapshot(&self, index: usize) -> Result<HistorySnapshot, EditorError> {
        let mut doc = SyncDoc::new(self.peer);
        self.replay(&mut doc, 0, index)?;
        let structure = Structure::read(&doc, self.key);
        Ok(HistorySnapshot { doc, structure })
    }

    /// Creates a cursor with an isolated structure cache for successive seeks.
    pub fn scrubber(&self) -> Scrubber<'_> {
        Scrubber {
            history: self,
            current: None,
        }
    }

    /// Starts an independent offline branch in a fresh room supplied by the caller.
    /// The common prefix keeps its original ids, authors, marks, and proposals. Only subsequent
    /// edits belong to the new peer. To share the branch, seed the new room with its document.
    pub fn fork(
        &self,
        index: usize,
        room: RoomId,
        random: &dyn SyncRandom,
    ) -> Result<(Editor, SyncClient), EditorError> {
        self.check(index)?;
        let mut client = SyncClient::new(room, random)?;
        let peer = client.peer_id();
        if peer == self.peer
            || self.frontier.get(peer) != 0
            || self.revisions.iter().any(|r| r.ids.id.peer == peer)
        {
            return Err(SyncError::NoRandom.into());
        }
        self.replay(client.doc_mut(), 0, index)?;
        Ok((Editor::new(self.key, self.schema.clone()), client))
    }
}

/// A reusable cursor over a captured history. Forward seeks apply just the intervening
/// units and refresh the isolated structure incrementally. Backward seeks rebuild a prefix.
pub struct Scrubber<'a> {
    history: &'a VersionHistory,
    current: Option<(usize, HistorySnapshot)>,
}

impl Scrubber<'_> {
    /// Borrows the requested checkpoint until the next seek.
    pub fn seek(&mut self, index: usize) -> Result<&HistorySnapshot, EditorError> {
        self.history.check(index)?;
        let snapshot = match self.current.take() {
            Some((from, mut current)) if from <= index => {
                if from != index {
                    self.history.replay(&mut current.doc, from, index)?;
                    current.structure.update(&current.doc, self.history.key);
                }
                current
            }
            _ => self.history.snapshot(index)?,
        };
        Ok(&self.current.insert((index, snapshot)).1)
    }
}
