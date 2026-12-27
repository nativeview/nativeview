//! Commands: the only way to change a document.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use nativeview_crdt::text::MarkKind;
use nativeview_crdt::{CrdtValue, History, OpId, PeerId, VersionVector};
use nativeview_sync::{DocCompactionStats, StateKey, SyncClient, SyncDoc, TextCommand};

use crate::error::EditorError;
use crate::log::{self, Change, SegmentId};
use crate::schema::Schema;
use crate::steps::{
    check_text, checked, clean, delete_cuts, delete_text, editable, end_of_block, find, hiding,
    join, new_block, place_behind, remove, settled, slot_of, split, write_text,
};
use crate::structure::Structure;
use crate::transaction::Transaction;

/// Space reclaimed by [`Editor::compact`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditorCompactionStats {
    /// Underlying text and RGA tombstone compaction stats from [`SyncDoc::compact`].
    pub doc: DocCompactionStats,
    /// Superseded or permanently disabled structure log entries pruned from the log.
    pub pruned_log_entries: usize,
}

#[derive(Debug, Clone)]
struct CachedStructure {
    doc_id: u64,
    doc_peer: PeerId,
    doc_epoch: u32,
    doc_rev: u64,
    log_ver: u32,
    says_rev: u64,
    structure: Arc<Structure>,
}

fn log_slot_version(doc: &SyncDoc, key: StateKey) -> u32 {
    doc.slot_data_version(key)
}

/// A place in a block: a byte offset in its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    /// The block.
    pub block: SegmentId,
    /// Byte offset in its text. Inside a character or a cluster of combined ones, commands use the
    /// place in front of it.
    pub offset: usize,
}

impl Position {
    /// Creates a position.
    pub const fn new(block: SegmentId, offset: usize) -> Self {
        Self { block, offset }
    }
}

/// Edits one document of a room for one person.
///
/// It holds the undo history and an incremental structure cache that avoids full log replays on
/// text-only edits: [`Self::structure`] and [`Self::with_structure`] reflect the blocks as they
/// are now. All commands take the client of the room and the time in milliseconds.
#[derive(Debug)]
pub struct Editor {
    key: StateKey,
    schema: Schema,
    history: History,
    cache: Arc<Mutex<Option<CachedStructure>>>,
}

impl Clone for Editor {
    fn clone(&self) -> Self {
        Self {
            key: self.key,
            schema: self.schema.clone(),
            history: self.history.clone(),
            cache: Arc::new(Mutex::new(None)),
        }
    }
}

impl Editor {
    /// Creates an editor for the document stored under `key`.
    pub fn new(key: StateKey, schema: Schema) -> Self {
        Self {
            key,
            schema,
            history: History::new(),
            cache: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn schema(&self) -> &Schema {
        &self.schema
    }

    fn refresh_cache_locked<'a>(
        &self,
        slot: &'a mut Option<CachedStructure>,
        doc: &SyncDoc,
    ) -> &'a CachedStructure {
        let doc_id = doc.instance_id();
        let doc_peer = doc.local_peer();
        let doc_epoch = doc.room_epoch();
        let doc_rev = doc.edit_rev();
        let log_ver = log_slot_version(doc, self.key);
        let says_rev = doc.says_revision();

        let hit = if let Some(cached) = slot.as_mut() {
            if cached.doc_id == doc_id
                && cached.doc_peer == doc_peer
                && cached.doc_epoch == doc_epoch
            {
                if cached.doc_rev == doc_rev
                    && cached.log_ver == log_ver
                    && cached.says_rev == says_rev
                {
                    true
                } else if cached.log_ver == log_ver && cached.says_rev == says_rev {
                    if let Some(changed) = doc.modified_keys_since(cached.doc_rev) {
                        if !changed.contains(&self.key)
                            && Arc::make_mut(&mut cached.structure).try_update_texts(doc, &changed)
                        {
                            cached.doc_rev = doc_rev;
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        if !hit {
            *slot = Some(CachedStructure {
                doc_id,
                doc_peer,
                doc_epoch,
                doc_rev,
                log_ver,
                says_rev,
                structure: Arc::new(Structure::read(doc, self.key)),
            });
        }
        match slot.as_ref() {
            Some(cached) => cached,
            None => unreachable!(),
        }
    }

    fn take_structure(&self, doc: &SyncDoc) -> (Structure, u64, u32, u64) {
        let doc_rev = doc.edit_rev();
        let log_ver = log_slot_version(doc, self.key);
        let says_rev = doc.says_revision();
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.refresh_cache_locked(&mut guard, doc);
        let structure = match guard.take() {
            Some(cached) => {
                Arc::try_unwrap(cached.structure).unwrap_or_else(|arc| (*arc).clone())
            }
            None => Structure::read(doc, self.key),
        };
        (structure, doc_rev, log_ver, says_rev)
    }

    /// Borrows the current materialized [`Structure`] without cloning it and without holding any
    /// internal lock while `f` runs (safe for re-entrant reads).
    pub fn with_structure<R>(&self, doc: &SyncDoc, f: impl FnOnce(&Structure) -> R) -> R {
        let structure = {
            let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            Arc::clone(&self.refresh_cache_locked(&mut guard, doc).structure)
        };
        f(&structure)
    }

    /// The blocks as they are now.
    pub fn structure(&self, doc: &SyncDoc) -> Structure {
        self.with_structure(doc, Structure::clone)
    }

    /// Clears this editor's local undo/redo history so subsequent [`Self::compact`] calls can
    /// reclaim tombstones and superseded log entries from past edits.
    pub fn clear_history(&mut self) {
        self.history = History::new();
    }

    /// Compacts causally stable superseded structure log entries together with all underlying
    /// text and RGA tombstones once every known peer has observed `stable` and the local undo
    /// barrier has cleared (when `self.history` still holds local undo/redo steps, compaction is
    /// skipped for safety until [`Self::clear_history`] is called).
    pub fn compact(
        &mut self,
        doc: &mut SyncDoc,
        stable: &VersionVector,
    ) -> EditorCompactionStats {
        if self.history.can_undo() || self.history.can_redo() {
            return EditorCompactionStats::default();
        }
        let (logged, _) = log::read(doc, self.key);
        let voices = log::voices(&logged);
        let mut latest_kind: HashMap<SegmentId, OpId> = HashMap::new();
        let mut latest_attr: HashMap<(SegmentId, u16), OpId> = HashMap::new();
        let mut latest_join_part: HashMap<SegmentId, OpId> = HashMap::new();
        let mut latest_hide: HashMap<SegmentId, OpId> = HashMap::new();
        let mut referenced: HashSet<OpId> = HashSet::new();

        for item in &logged {
            if let Change::Accept { entry, .. } = item.entry.change {
                referenced.insert(entry.into());
            }
            if let Some(s) = item.entry.suggested
                && let Some(first) = s.first
            {
                referenced.insert(first.into());
            }
        }

        let mut prune: Vec<OpId> = Vec::new();
        for item in &logged {
            let op_id: OpId = item.order.1.into();
            if item.entry.suggested.is_some()
                || referenced.contains(&op_id)
                || voices.contains_key(&item.order.1)
            {
                continue;
            }
            if !item.is_on {
                // Non-slot entries that were undone/turned off inside `stable` have zero effect
                // ONLY when both the entry and every standing disabling statement are inside `stable`.
                let standing = doc.standing_says(self.key, op_id);
                if !matches!(
                    item.entry.change,
                    Change::New { .. } | Change::Put { .. } | Change::Replace { .. }
                ) && stable.contains(op_id)
                    && !standing.is_empty()
                    && standing.iter().all(|&s| stable.contains(s))
                {
                    prune.push(op_id);
                }
                continue;
            }
            if !stable.contains(op_id) {
                continue;
            }
            match &item.entry.change {
                Change::Kind { segment, .. } => {
                    if let Some(prev) = latest_kind.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                Change::Attribute { segment, name, .. } => {
                    if let Some(prev) = latest_attr.insert((*segment, *name), op_id) {
                        prune.push(prev);
                    }
                }
                Change::Join { segment, .. } | Change::Part { segment } => {
                    if let Some(prev) = latest_join_part.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                Change::Hide { segment, .. } => {
                    if let Some(prev) = latest_hide.insert(*segment, op_id) {
                        prune.push(prev);
                    }
                }
                _ => {}
            }
        }

        let pruned_log_entries = if prune.is_empty() {
            0
        } else {
            doc.compact_rga_entries(self.key, &prune, stable)
        };
        let doc_stats = doc.compact(stable);
        if pruned_log_entries > 0 {
            let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        EditorCompactionStats {
            doc: doc_stats,
            pruned_log_entries,
        }
    }

    /// Runs a command. All it does is one unit: the room accepts all of it or nothing, and a command
    /// that fails leaves nothing behind.
    pub(crate) fn run<R>(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        join: bool,
        command: impl FnOnce(&Schema, &mut Transaction<'_>) -> Result<R, EditorError>,
    ) -> Result<R, EditorError> {
        self.forget_refused(client);
        let (structure, pre_rev, pre_log_ver, pre_says_rev) = self.take_structure(client.doc());
        let (key, schema) = (self.key, &self.schema);
        let (out, step, mut structure) = client.unit(now_ms, |client| {
            let mut tx = Transaction::new(client, key, now_ms, structure);
            let out = command(schema, &mut tx)?;
            Ok::<_, EditorError>((out, tx.step, tx.structure))
        })?;
        self.history.record(step, join);

        // Return the owned `Structure` to the cache if only non-structural texts changed.
        let doc = client.doc();
        let post_log_ver = log_slot_version(doc, self.key);
        let post_says_rev = doc.says_revision();
        if post_log_ver == pre_log_ver
            && post_says_rev == pre_says_rev
            && let Some(changed) = doc.modified_keys_since(pre_rev)
            && !changed.contains(&self.key)
            && structure.try_update_texts(doc, &changed)
        {
            let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(CachedStructure {
                doc_id: doc.instance_id(),
                doc_peer: doc.local_peer(),
                doc_epoch: doc.room_epoch(),
                doc_rev: doc.edit_rev(),
                log_ver: post_log_ver,
                says_rev: post_says_rev,
                structure: Arc::new(structure),
            });
        }
        Ok(out)
    }

    /// Inserts a block behind `after`, or at the start of the document.
    pub fn insert_block(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        after: Option<SegmentId>,
        kind: &str,
        text: &str,
    ) -> Result<SegmentId, EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let place = after.map(|id| place_behind(tx, id)).transpose()?;
            new_block(tx, place, kind, &clean(text))
        })
    }

    /// Inserts `text` and returns the place behind it. With `typing`, it is undone together with the
    /// step before.
    ///
    /// Between two joined parts of a block the text goes to the front one, and stays there if the
    /// block is split at that place again.
    pub fn insert_text(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        at: Position,
        text: &str,
        typing: bool,
    ) -> Result<Position, EditorError> {
        self.run(client, now_ms, typing, |schema, tx| {
            let block = editable(schema, tx, at.block)?;
            let offset = checked(tx.client.doc(), &block, at.offset)?;
            let text = clean(text);
            write_text(tx, &block, offset, &text)?;
            Ok(Position::new(block.id, offset + text.len()))
        })
    }

    /// Deletes a range that may reach over several blocks. What is left of the last one continues the
    /// first one. Returns the place where the text was.
    pub fn delete(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        from: Position,
        to: Position,
        typing: bool,
    ) -> Result<Position, EditorError> {
        self.run(client, now_ms, typing, |schema, tx| {
            let first = find(tx, from.block)?;
            let last = find(tx, to.block)?;
            let blocks = tx.structure.blocks.get(first..=last);
            // From behind to: there is nothing in between.
            let blocks = blocks.filter(|b| !b.is_empty());
            let blocks = blocks.ok_or(EditorError::UnknownBlock)?.to_vec();
            for block in [&blocks[0], &blocks[blocks.len() - 1]] {
                check_text(schema, block)?;
            }
            let start = checked(tx.client.doc(), &blocks[0], from.offset)?;
            let end = checked(tx.client.doc(), &blocks[blocks.len() - 1], to.offset)?;
            let place = Position::new(blocks[0].id, start);
            if let [block] = blocks.as_slice() {
                delete_text(tx, block, start..end.max(start))?;
                return Ok(place);
            }
            if let Some(locked) = blocks.iter().find(|b| schema.content(&b.kind).is_none()) {
                return Err(EditorError::Locked(locked.kind.clone()));
            }
            let (middle, last) = (&blocks[1..blocks.len() - 1], &blocks[blocks.len() - 1]);
            settled(&blocks[0], &(start..blocks[0].len() + 1))?;
            settled(last, &(0..end.max(1)))?;
            for block in middle {
                settled(block, &(0..block.len() + 1))?;
            }
            let mut cuts = blocks[0].cut(start..blocks[0].len());
            cuts.extend(last.cut(0..end));
            cuts.extend(middle.iter().flat_map(|b| b.cut(0..b.len())));
            let gone = hiding(tx.client.doc(), middle);
            delete_cuts(tx, cuts)?;
            for change in gone {
                tx.push(change)?;
            }
            tx.refresh();
            join(tx, blocks[0].id, last.id)?;
            Ok(place)
        })
    }

    /// Splits a block and returns the place where typing goes on: the start of the rear part.
    ///
    /// The front part keeps the identity of the block, the rear one is a new block of the kind
    /// `kind` (`None` = the same one). At the very start, an empty block is inserted in front
    /// instead, so that the text keeps its identity.
    pub fn split(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        at: Position,
        kind: Option<&str>,
    ) -> Result<Position, EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            split(schema, tx, at, kind)
        })
    }

    /// Joins a block with the one before it and returns the place where they meet. The front block
    /// keeps its identity and kind; the id of the rear one leads to it from now on
    /// ([`Structure::block_of`]).
    pub fn join_with_previous(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        block: SegmentId,
    ) -> Result<Position, EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            let index = find(tx, block)?;
            let front = index.checked_sub(1).ok_or(EditorError::UnknownBlock)?;
            let (front, rear) = (
                tx.structure.blocks[front].clone(),
                tx.structure.blocks[index].clone(),
            );
            check_text(schema, &rear)?;
            check_text(schema, &front)?;
            join(tx, front.id, rear.id)?;
            Ok(Position::new(front.id, front.len()))
        })
    }

    /// Moves a block behind another one, or to the start of the document.
    pub fn move_block(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        block: SegmentId,
        after: Option<SegmentId>,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let index = find(tx, block)?;
            let block = tx.structure.blocks[index].clone();
            if let Some(after) = after
                && find(tx, after)? == index
            {
                return Ok(());
            }
            let place = after.map(|id| place_behind(tx, id)).transpose()?;
            let through = end_of_block(tx.client.doc(), &block);
            // A slot to come back to.
            slot_of(tx, block.id)?;
            tx.push(Change::Put {
                segment: block.id,
                place,
                through,
            })?;
            Ok(())
        })
    }

    /// Removes a block with its text. If somebody is typing in it at the same time, it stays with
    /// what they typed.
    pub fn remove_block(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        block: SegmentId,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let index = find(tx, block)?;
            let block = tx.structure.blocks[index].clone();
            remove(tx, &block)
        })
    }

    /// Gives a block another kind.
    pub fn set_kind(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        block: SegmentId,
        kind: &str,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            let index = find(tx, block)?;
            let block = &tx.structure.blocks[index];
            if schema.content(&block.kind).is_none() {
                return Err(EditorError::Locked(block.kind.clone()));
            }
            if block.kind != kind {
                let segment = block.id;
                tx.push(Change::Kind {
                    segment,
                    kind: kind.to_owned(),
                })?;
            }
            Ok(())
        })
    }

    /// Sets an attribute of a block, or clears it with `None`.
    pub fn set_attribute(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        block: SegmentId,
        name: u16,
        value: Option<&str>,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            let index = find(tx, block)?;
            let block = &tx.structure.blocks[index];
            if schema.content(&block.kind).is_none() {
                return Err(EditorError::Locked(block.kind.clone()));
            }
            if block.attributes.get(&name).map(String::as_str) != value {
                let segment = block.id;
                tx.push(Change::Attribute {
                    segment,
                    name,
                    value: value.map(str::to_owned),
                })?;
            }
            Ok(())
        })
    }

    /// Sets a kind of formatting on a range that may reach over several blocks, or clears it with
    /// `None`. Blocks without text are left out.
    pub fn format(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        from: Position,
        to: Position,
        kind: MarkKind,
        value: Option<&CrdtValue>,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            let (first, last) = (find(tx, from.block)?, find(tx, to.block)?);
            let blocks = tx.structure.blocks.get(first..=last);
            // From behind to: there is nothing in between.
            let blocks = blocks.filter(|b| !b.is_empty());
            let blocks = blocks.ok_or(EditorError::UnknownBlock)?.to_vec();
            if let Some(locked) = blocks.iter().find(|b| schema.content(&b.kind).is_none()) {
                return Err(EditorError::Locked(locked.kind.clone()));
            }
            let doc = tx.client.doc();
            let start = checked(doc, &blocks[0], from.offset)?;
            let end = checked(doc, &blocks[blocks.len() - 1], to.offset)?;
            for (ix, block) in blocks.iter().enumerate() {
                let from = if ix == 0 { start } else { 0 };
                let to = if ix + 1 == blocks.len() {
                    end
                } else {
                    block.len()
                };
                for (segment, range) in block.cut(from..to.max(from)) {
                    let command = TextCommand::Mark {
                        range,
                        kind,
                        value: value.cloned(),
                    };
                    tx.text(segment.text_key(), &command)?;
                }
            }
            Ok(())
        })
    }

    /// Whether [`Self::undo`] and [`Self::redo`] have something to do.
    pub fn history(&self) -> (bool, bool) {
        (self.history.can_undo(), self.history.can_redo())
    }

    /// Reverts the last action of this editor, text and structure. What others did since stays: text
    /// they typed keeps its place, and a block they moved again stays where they put it. Returns
    /// `false` when there is nothing to undo.
    pub fn undo(&mut self, client: &mut SyncClient, now_ms: u64) -> Result<bool, EditorError> {
        self.shift(client, now_ms, false)
    }

    /// Reverts the last [`Self::undo`].
    pub fn redo(&mut self, client: &mut SyncClient, now_ms: u64) -> Result<bool, EditorError> {
        self.shift(client, now_ms, true)
    }

    fn shift(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        redo: bool,
    ) -> Result<bool, EditorError> {
        self.forget_refused(client);
        let acted = if redo {
            client.redo(&mut self.history, now_ms)
        } else {
            client.undo(&mut self.history, now_ms)
        };
        if acted.is_err() {
            // What it had taken back counts again.
            self.forget_refused(client);
        }
        Ok(acted?)
    }

    /// Edits the room refused are no steps any more, and an undo it refused did not happen.
    fn forget_refused(&mut self, client: &mut SyncClient) {
        for ids in client.take_refused() {
            self.history.forget(ids);
        }
    }
}
