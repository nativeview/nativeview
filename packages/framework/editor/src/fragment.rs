//! Copying part of a document to another place, with kinds, attributes, and formatting.

use std::collections::BTreeMap;

use nativeview_sync::{SyncClient, SyncDoc};

use crate::editor::{Editor, Position};
use crate::error::EditorError;
use crate::log::{Change, Place, SegmentId};
use crate::rich::RichText;
use crate::schema::BlockContent;
use crate::steps::{add_block, checked, editable, end_of, find, place_behind, settled, split};
use crate::structure::Block;
use crate::transaction::Transaction;

/// Part of a document, cut loose from it. Pasted, it is new text of whoever pastes it. Where the
/// words come from stays with them ([`crate::Schema::with_origin`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fragment {
    /// The blocks. The first and the last one may be parts of blocks.
    pub blocks: Vec<FragmentBlock>,
}

/// One block of a [`Fragment`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FragmentBlock {
    /// Its kind.
    pub kind: String,
    /// Its attributes.
    pub attributes: BTreeMap<u16, String>,
    /// Its text.
    pub text: RichText,
}

impl Editor {
    /// Copies what is between two places.
    pub fn copy(
        &self,
        doc: &SyncDoc,
        from: Position,
        to: Position,
    ) -> Result<Fragment, EditorError> {
        let structure = self.structure(doc);
        let at = |id| structure.block_of(id).ok_or(EditorError::UnknownBlock);
        let (first, last) = (at(from.block)?, at(to.block)?);
        let blocks = structure.blocks.get(first..=last);
        let blocks = blocks.ok_or(EditorError::UnknownBlock)?;
        let mut out = Fragment::default();
        for (ix, block) in blocks.iter().enumerate() {
            let start = if ix == 0 {
                checked(doc, block, from.offset)?
            } else {
                0
            };
            let end = if ix + 1 == blocks.len() {
                checked(doc, block, to.offset)?
            } else {
                block.len()
            };
            let range = start..end.max(start);
            settled(block, &range)?;
            let mut text = RichText::new(&block.text(doc)[range.clone()]);
            for &(kind, is_origin) in self.schema().marks() {
                let marks = block.marks_in(doc, range.clone(), |text, bytes, extra| {
                    if is_origin {
                        return text.marks_on_own_text(kind.id, bytes);
                    }
                    let mut marks = text.mark_spans_with_extra(bytes, extra);
                    marks.retain(|mark| mark.kind == kind.id);
                    marks
                });
                for (range, value) in marks {
                    text = text.with_mark(range, kind, value);
                }
            }
            out.blocks.push(FragmentBlock {
                kind: block.kind.clone(),
                attributes: block.attributes.clone(),
                text,
            });
        }
        Ok(out)
    }

    /// Inserts a copy and returns the place behind it. One block goes into the text at `at`. Several
    /// split it: the first one continues what stands in front, the last one what follows.
    pub fn paste(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        at: Position,
        fragment: &Fragment,
    ) -> Result<Position, EditorError> {
        self.run(client, now_ms, false, |schema, tx| {
            let block = editable(schema, tx, at.block)?;
            let offset = checked(tx.client.doc(), &block, at.offset)?;
            let is_text = |b: &FragmentBlock| schema.content(&b.kind) == Some(BlockContent::Text);
            let at = Position::new(block.id, offset);
            let (first, rest) = match fragment.blocks.split_first() {
                None => return Ok(at),
                Some((only, [])) if is_text(only) => return write_at(tx, at, &only.text),
                Some((first, rest)) if is_text(first) => (Some(first), rest),
                Some(_) => (None, fragment.blocks.as_slice()),
            };
            let (last, middle) = match rest.split_last() {
                Some((last, middle)) if is_text(last) => (Some(last), middle),
                _ => (None, rest),
            };
            if block.open_at().any(|open| open == offset) {
                return Err(EditorError::OpenPassage);
            }
            let was_empty = block.is_empty();
            let rear = split(schema, tx, at, None)?;
            tx.refresh();
            // At its very start the block keeps its text, and an empty one stands in front.
            let front = if rear.block == block.id {
                let index = find(tx, rear.block)?;
                let front = index.checked_sub(1).ok_or(EditorError::UnknownBlock)?;
                Position::new(tx.structure.blocks[front].id, 0)
            } else {
                at
            };
            if let Some(first) = first {
                write_at(tx, front, &first.text)?;
                if front.offset == 0 {
                    dress(tx, front.block, first)?;
                }
            }
            tx.refresh();
            if !middle.is_empty() {
                // Nobody can have changed the new blocks yet, so the document is read only once.
                let mut place = place_behind(tx, front.block)?;
                for block in middle {
                    place = add(tx, place, block)?;
                }
                tx.refresh();
            }
            let Some(last) = last else {
                return Ok(rear);
            };
            let is_end = tx.structure.blocks[find(tx, rear.block)?].is_empty();
            let end = write_at(tx, rear, &last.text)?;
            if is_end || was_empty {
                dress(tx, rear.block, last)?;
            }
            Ok(end)
        })
    }
}

fn write_at(
    tx: &mut Transaction<'_>,
    at: Position,
    text: &RichText,
) -> Result<Position, EditorError> {
    let block: &Block = &tx.structure.blocks[find(tx, at.block)?];
    if block.open_at().any(|open| open == at.offset) {
        return Err(EditorError::OpenPassage);
    }
    let (segment, offset) = block.locate(at.offset).ok_or(EditorError::UnknownBlock)?;
    let key = block.segments[segment].id.text_key();
    text.write(tx, key, offset)?;
    Ok(Position::new(at.block, at.offset + text.as_str().len()))
}

/// Adds a copied block at `place` and returns the place behind it.
fn add(tx: &mut Transaction<'_>, place: Place, from: &FragmentBlock) -> Result<Place, EditorError> {
    let (slot, id) = add_block(tx, Some(place), &from.kind)?;
    from.text.write(tx, id.text_key(), 0)?;
    for (&name, value) in &from.attributes {
        tx.push(Change::Attribute {
            segment: id,
            name,
            value: Some(value.clone()),
        })?;
    }
    let behind = end_of(tx.client.doc(), id, &(0..from.text.as_str().len()));
    Ok(Place { slot, behind })
}

/// Gives a block the kind and the attributes of a copied one.
fn dress(
    tx: &mut Transaction<'_>,
    segment: SegmentId,
    from: &FragmentBlock,
) -> Result<(), EditorError> {
    let block = tx.structure.blocks[find(tx, segment)?].clone();
    if block.kind != from.kind {
        let kind = from.kind.clone();
        tx.push(Change::Kind {
            segment,
            kind,
            was: None,
        })?;
    }
    let names = block.attributes.keys().chain(from.attributes.keys());
    let mut names: Vec<u16> = names.copied().collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        let value = from.attributes.get(&name).cloned();
        if block.attributes.get(&name) != value.as_ref() {
            tx.push(Change::Attribute {
                segment,
                name,
                value,
            })?;
        }
    }
    Ok(())
}
