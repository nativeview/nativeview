//! What commands are made of: parts of a [`Transaction`].

use core::cmp::Reverse;
use core::ops::Range;
use std::borrow::Cow;

use nativeview_crdt::text::AnchorBias;
use nativeview_sync::{StateKey, SyncDoc, TextCommand};
use unicode_segmentation::GraphemeCursor;

use crate::editor::Position;
use crate::error::EditorError;
use crate::log::{Behind, Change, Id, Place, SegmentId, text_of_entry};
use crate::schema::{BlockContent, Schema};
use crate::structure::Block;
use crate::transaction::Transaction;
use crate::{SEPARATOR, SEPARATOR_STR};

/// The last place in front of or at `offset` where a cluster of characters ends.
pub(crate) fn snap(text: &str, offset: usize) -> usize {
    let mut at = text.floor_char_boundary(offset);
    while at > 0 && at < text.len() {
        let mut cursor = GraphemeCursor::new(at, text.len(), true);
        if cursor.is_boundary(text, 0) == Ok(true) {
            return at;
        }
        at = text.floor_char_boundary(at - 1);
    }
    at
}

pub(crate) fn end_of(doc: &SyncDoc, segment: SegmentId, range: &Range<usize>) -> Behind {
    let text = doc
        .read_text(segment.text_key())
        .filter(|_| !range.is_empty());
    let last = text.and_then(|t| t.anchor(range.end, AnchorBias::Left).ok());
    Behind {
        segment,
        char: last.filter(|a| !a.is_edge()).map(|a| a.id.into()),
    }
}

pub(crate) fn end_of_block(doc: &SyncDoc, block: &Block) -> Option<Behind> {
    let last = block.segments.last()?;
    Some(end_of(doc, last.id, &last.range))
}

pub(crate) fn find(tx: &Transaction<'_>, id: SegmentId) -> Result<usize, EditorError> {
    tx.structure.block_of(id).ok_or(EditorError::UnknownBlock)
}

pub(crate) fn check_text(schema: &Schema, block: &Block) -> Result<(), EditorError> {
    match schema.content(&block.kind) {
        Some(BlockContent::Text) => Ok(()),
        Some(BlockContent::Atom) => Err(EditorError::NoText),
        None => Err(EditorError::Locked(block.kind.clone())),
    }
}

pub(crate) fn editable(
    schema: &Schema,
    tx: &Transaction<'_>,
    id: SegmentId,
) -> Result<Block, EditorError> {
    let block = &tx.structure.blocks[find(tx, id)?];
    check_text(schema, block)?;
    Ok(block.clone())
}

pub(crate) fn checked(doc: &SyncDoc, block: &Block, offset: usize) -> Result<usize, EditorError> {
    let len = block.len();
    if offset > len {
        return Err(EditorError::OutOfRange { offset, len });
    }
    if offset == 0 || offset == len {
        return Ok(offset);
    }
    // Zero-allocation O(segments) ASCII grapheme-boundary fast path for single and multi-segment blocks.
    let mut before = 0usize;
    let mut prev_byte: Option<u8> = None;
    for seg in &block.segments {
        let seg_len = seg.range.len();
        if seg_len == 0 {
            continue;
        }
        let slice = doc
            .read_text(seg.id.text_key())
            .map_or("", |t| &t.as_str()[seg.range.clone()]);
        let bytes = slice.as_bytes();
        if offset > before && offset < before + seg_len {
            let local = offset - before;
            let (prev, next) = (bytes[local - 1], bytes[local]);
            if prev.is_ascii() && next.is_ascii() && !(prev == b'\r' && next == b'\n') {
                return Ok(offset);
            }
            if block.segments.len() == 1 {
                return Ok(snap(slice, local));
            }
            break;
        }
        if offset == before {
            if let Some(prev) = prev_byte {
                let next = bytes[0];
                if prev.is_ascii() && next.is_ascii() && !(prev == b'\r' && next == b'\n') {
                    return Ok(offset);
                }
            }
            break;
        }
        prev_byte = bytes.last().copied();
        before += seg_len;
    }
    Ok(snap(&block.text(doc), offset))
}

/// Refuses a range with an open passage in it: deleting it would decide for one of the versions.
pub(crate) fn settled(block: &Block, range: &Range<usize>) -> Result<(), EditorError> {
    if block
        .open_at()
        .any(|at| range.contains(&at) || at == range.end)
        && !range.is_empty()
    {
        return Err(EditorError::OpenPassage);
    }
    Ok(())
}

/// The entry a segment stands at. One whose own entry was refused gets a new one in place.
pub(crate) fn slot_of(tx: &mut Transaction<'_>, segment: SegmentId) -> Result<Id, EditorError> {
    if let Some(slot) = tx.structure.slots.get(&segment) {
        return Ok(*slot);
    }
    let index = find(tx, segment)?;
    let before = index.checked_sub(1).map(|ix| tx.structure.blocks[ix].id);
    let place = before.map(|id| place_behind(tx, id)).transpose()?;
    Ok(tx.push(Change::Put {
        segment,
        place,
        through: None,
    })?)
}

pub(crate) fn place_behind(tx: &mut Transaction<'_>, id: SegmentId) -> Result<Place, EditorError> {
    let block = tx.structure.blocks[find(tx, id)?].clone();
    let slot = slot_of(tx, block.id)?;
    let behind = end_of_block(tx.client.doc(), &block).ok_or(EditorError::UnknownBlock)?;
    Ok(Place { slot, behind })
}

pub(crate) fn new_block(
    tx: &mut Transaction<'_>,
    place: Option<Place>,
    kind: &str,
    text: &str,
) -> Result<SegmentId, EditorError> {
    let (_, id) = add_block(tx, place, kind)?;
    insert_raw(tx, id.text_key(), 0, text)?;
    Ok(id)
}

/// Adds an empty block and returns its slot as well.
pub(crate) fn add_block(
    tx: &mut Transaction<'_>,
    place: Option<Place>,
    kind: &str,
) -> Result<(Id, SegmentId), EditorError> {
    let slot = tx.push(Change::New {
        place,
        kind: kind.to_owned(),
    })?;
    Ok((slot, SegmentId::start(text_of_entry(tx.key, slot))))
}

/// A separator that comes with pasted text would split the block.
pub(crate) fn clean(text: &str) -> Cow<'_, str> {
    if text.contains(SEPARATOR) {
        Cow::Owned(text.replace(SEPARATOR, "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

pub(crate) fn insert_raw(
    tx: &mut Transaction<'_>,
    key: StateKey,
    at: usize,
    text: &str,
) -> Result<(), EditorError> {
    if !text.is_empty() {
        tx.text(key, &TextCommand::Insert { at, text })?;
    }
    Ok(())
}

pub(crate) fn delete_text(
    tx: &mut Transaction<'_>,
    block: &Block,
    range: Range<usize>,
) -> Result<(), EditorError> {
    settled(block, &range)?;
    delete_cuts(tx, block.cut(range))
}

/// Deletes parts of texts. Several can be in the same text, in any order.
pub(crate) fn delete_cuts(
    tx: &mut Transaction<'_>,
    mut cuts: Vec<(SegmentId, Range<usize>)>,
) -> Result<(), EditorError> {
    // From the end, so that the offsets of the others stay right.
    cuts.sort_unstable_by_key(|(_, range)| Reverse(range.start));
    for (segment, range) in cuts {
        tx.text(segment.text_key(), &TextCommand::Delete(range))?;
    }
    Ok(())
}

/// Entries that remove blocks, for the text they have now.
pub(crate) fn hiding(doc: &SyncDoc, blocks: &[Block]) -> Vec<Change> {
    let segments = blocks.iter().flat_map(|b| &b.segments);
    segments
        .map(|s| Change::Hide {
            segment: s.id,
            through: end_of(doc, s.id, &s.range),
        })
        .collect()
}

pub(crate) fn remove(tx: &mut Transaction<'_>, block: &Block) -> Result<(), EditorError> {
    let gone = hiding(tx.client.doc(), core::slice::from_ref(block));
    delete_text(tx, block, 0..block.len())?;
    for change in gone {
        tx.push(change)?;
    }
    Ok(())
}

/// Makes the block `rear` continue the block `front`.
pub(crate) fn join(
    tx: &mut Transaction<'_>,
    front: SegmentId,
    rear: SegmentId,
) -> Result<(), EditorError> {
    let front = tx.structure.blocks[find(tx, front)?].clone();
    let segment = tx.structure.blocks[find(tx, rear)?].id;
    let onto = end_of_block(tx.client.doc(), &front).ok_or(EditorError::UnknownBlock)?;
    tx.push(Change::Join {
        segment,
        onto: Some(onto),
    })?;
    Ok(())
}

pub(crate) fn copy_attributes(
    tx: &mut Transaction<'_>,
    from: &Block,
    segment: SegmentId,
) -> Result<(), EditorError> {
    for (&name, value) in &from.attributes {
        tx.push(Change::Attribute {
            segment,
            name,
            value: Some(value.clone()),
        })?;
    }
    Ok(())
}

/// Makes the rear part of `block` a block at `place`. The text stays where it is.
pub(crate) fn part_at(
    tx: &mut Transaction<'_>,
    block: &Block,
    offset: usize,
    place: Place,
) -> Result<SegmentId, EditorError> {
    if block.open_at().any(|at| at == offset) {
        return Err(EditorError::OpenPassage);
    }
    let (index, at) = block.locate(offset).ok_or(EditorError::UnknownBlock)?;
    let front = &block.segments[index];
    let mut rest: Vec<SegmentId> = block.segments[index + 1..].iter().map(|s| s.id).collect();
    let onto = end_of(tx.client.doc(), front.id, &(front.range.start..at));
    let place = Place {
        behind: onto,
        ..place
    };
    let rear = if at == front.range.end {
        // Exactly between two parts: the second one becomes a block again.
        let rear = rest.remove(0);
        tx.push(Change::Part { segment: rear })?;
        tx.push(Change::Put {
            segment: rear,
            place: Some(place),
            through: None,
        })?;
        rear
    } else {
        let insert = TextCommand::Insert {
            at,
            text: SEPARATOR_STR,
        };
        let separator = tx.text(front.id.text_key(), &insert)?;
        let rear = SegmentId {
            separator: Some(separator.id.into()),
            ..SegmentId::start(front.id.text)
        };
        tx.push(Change::Put {
            segment: rear,
            place: Some(place),
            through: None,
        })?;
        rear
    };
    tx.refresh();
    // Whatever came behind follows the rear part.
    for segment in rest {
        let rear = &tx.structure.blocks[find(tx, rear)?];
        if rear.segments.iter().any(|s| s.id == segment) {
            continue;
        }
        let onto = end_of_block(tx.client.doc(), rear).ok_or(EditorError::UnknownBlock)?;
        tx.push(Change::Join {
            segment,
            onto: Some(onto),
        })?;
        tx.refresh();
    }
    Ok(rear)
}

/// Splits a block and returns the start of the rear part.
pub(crate) fn split(
    schema: &Schema,
    tx: &mut Transaction<'_>,
    at: Position,
    kind: Option<&str>,
) -> Result<Position, EditorError> {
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
                was: None,
            })?;
        }
        rear
    };
    copy_attributes(tx, &block, rear)?;
    Ok(Position::new(rear, 0))
}
