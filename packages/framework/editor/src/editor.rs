//! Commands: the only way to change a document.


use nativeview_crdt::CrdtValue;
use nativeview_crdt::text::MarkKind;
use nativeview_sync::{StateKey, SyncClient, SyncDoc, TextCommand};

use crate::error::EditorError;
use crate::log::{Change, SegmentId};
use crate::schema::Schema;
use crate::steps::{
    check_text, checked, clean, copy_attributes, delete_cuts, delete_text, editable, end_of_block,
    find, hiding, join, new_block, part_at, place_behind, remove, slot_of, write_text,
};
use crate::structure::Structure;
use crate::transaction::{StandsFor, Step, Transaction, Undo};

/// Steps an editor can undo.
const MAX_STEPS: usize = 1_000;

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
/// It holds the undo history and no copy of the document: [`Self::structure`] reads the blocks as
/// they are now. All commands take the client of the room and the time in milliseconds.
#[derive(Debug, Clone)]
pub struct Editor {
    key: StateKey,
    schema: Schema,
    undo: Vec<Step>,
    redo: Vec<Step>,
    stands_for: StandsFor,
}

impl Editor {
    /// Creates an editor for the document stored under `key`.
    pub fn new(key: StateKey, schema: Schema) -> Self {
        Self {
            key,
            schema,
            undo: Vec::new(),
            redo: Vec::new(),
            stands_for: StandsFor::default(),
        }
    }

    /// The blocks as they are now.
    pub fn structure(&self, doc: &SyncDoc) -> Structure {
        Structure::read(doc, self.key)
    }

    fn run<R>(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        join: bool,
        command: impl FnOnce(&Schema, &mut Transaction<'_>) -> Result<R, EditorError>,
    ) -> Result<R, EditorError> {
        let mut tx = Transaction::new(client, self.key, now_ms);
        let result = command(&self.schema, &mut tx);
        let step = tx.step;
        if !step.is_empty() {
            self.redo.clear();
            self.record(step, join);
        }
        result
    }

    fn record(&mut self, step: Step, join: bool) {
        if let (true, Some(last)) = (join, self.undo.last_mut()) {
            for undo in step {
                if let Undo::Text(key, next) = &undo
                    && let Some(Undo::Text(k, text)) = last.last_mut()
                    && k == key
                    && text.try_append(next)
                {
                    continue;
                }
                last.push(undo);
            }
            return;
        }
        if self.undo.len() == MAX_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(step);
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
            let block = editable(schema, tx, at.block)?;
            let offset = checked(tx.client.doc(), &block, at.offset)?;
            let kind = kind.unwrap_or(&block.kind).to_owned();
            if offset == 0 && !block.is_empty() {
                let index = find(tx, block.id)?;
                let before = index.checked_sub(1).map(|ix| tx.structure.blocks[ix].id);
                let place = before.map(|id| place_behind(tx, id)).transpose()?;
                let new = new_block(tx, place, &block.kind, "")?;
                copy_attributes(tx, &block, new)?;
                return Ok(Position::new(block.id, 0));
            }
            let place = place_behind(tx, block.id)?;
            let rear = if offset == block.len() {
                new_block(tx, Some(place), &kind, "")?
            } else {
                let rear = part_at(tx, &block, offset, place)?;
                if kind != block.kind || rear.separator.is_none() {
                    tx.push(Change::Kind {
                        segment: rear,
                        kind: kind.clone(),
                    })?;
                }
                rear
            };
            copy_attributes(tx, &block, rear)?;
            Ok(Position::new(rear, 0))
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
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    /// Reverts the last action of this editor, text and structure. What others did since stays: text
    /// they typed keeps its place, and a block they moved again stays where they put it. Returns
    /// `false` when there is nothing to undo.
    pub fn undo(&mut self, client: &mut SyncClient, now_ms: u64) -> Result<bool, EditorError> {
        self.forget_refused(client);
        let Some(step) = self.undo.pop() else {
            return Ok(false);
        };
        let mut tx = Transaction::new(client, self.key, now_ms);
        let result = tx.revert(step, &mut self.stands_for);
        self.redo.push(tx.step);
        result?;
        Ok(true)
    }

    /// Reverts the last [`Self::undo`].
    pub fn redo(&mut self, client: &mut SyncClient, now_ms: u64) -> Result<bool, EditorError> {
        self.forget_refused(client);
        let Some(step) = self.redo.pop() else {
            return Ok(false);
        };
        let mut tx = Transaction::new(client, self.key, now_ms);
        let result = tx.revert(step, &mut self.stands_for);
        self.undo.push(tx.step);
        result?;
        Ok(true)
    }

    /// Text edits the room refused are no steps any more.
    fn forget_refused(&mut self, client: &mut SyncClient) {
        for (key, ids) in client.take_refused_text() {
            for stack in [&mut self.undo, &mut self.redo] {
                stack.retain_mut(|step| {
                    step.retain_mut(|undo| match undo {
                        Undo::Text(k, text) if *k == key => text.forget(ids),
                        _ => true,
                    });
                    !step.is_empty()
                });
            }
        }
    }
}
