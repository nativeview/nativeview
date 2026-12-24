//! Replacing a passage as a whole, by somebody who read it at some moment.
//!
//! Typing merges character by character. Replacing must not: "14" replaced by "30" and by "7
//! working" at the same time would become "307 working", which nobody wrote. So the new text is a
//! text of its own, and the passage it replaces is named by its characters. If anybody changed
//! those in the meantime, the versions stand side by side until a person decides.

use nativeview_crdt::TextSeq;
use nativeview_crdt::text::{AnchorBias, IdSpan, TextUndo};
use nativeview_sync::{StateKey, SyncClient, SyncDoc, SyncError, TextCommand};

use crate::editor::{Editor, Position};
use crate::error::EditorError;
use crate::log::{Change, Edge, Id, Ids, MAX_SPANS, SegmentId, Stretch, text_of_entry};
use crate::replace::{Replacement, without};
use crate::rich::RichText;
use crate::steps::{check_text, checked};
use crate::structure::{Block, Segment};
use crate::transaction::Transaction;

/// A passage of one block as somebody saw it. Take it when a person or a program begins to work on
/// the passage, and give it to [`Editor::rewrite`] with the result, however long that takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    /// The block it was in.
    pub block: SegmentId,
    pub(crate) stretches: Vec<Stretch>,
}

impl Editor {
    /// Describes the text between two places of one block as it is now.
    pub fn passage(
        &self,
        doc: &SyncDoc,
        from: Position,
        to: Position,
    ) -> Result<Passage, EditorError> {
        let structure = self.structure(doc);
        let index = structure.block_of(from.block);
        if index != structure.block_of(to.block) {
            return Err(EditorError::SeveralBlocks);
        }
        let block = &structure.blocks[index.ok_or(EditorError::UnknownBlock)?];
        check_text(self.schema(), block)?;
        let from = checked(doc, block, from.offset)?;
        let to = checked(doc, block, to.offset)?.max(from);
        describe(doc, block, from, to)
    }

    /// Replaces a passage by `text`. Undo brings back exactly the old passage.
    ///
    /// If somebody has typed or deleted in it since it was described, or replaced it as well, the
    /// block gets an [`crate::OpenPassage`] with all versions. The same happens when their change
    /// arrives later.
    pub fn rewrite(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        passage: &Passage,
        text: impl Into<RichText>,
    ) -> Result<Id, EditorError> {
        let text: RichText = text.into();
        self.run(client, now_ms, false, |_, tx| {
            let mut deletes = Vec::new();
            for stretch in &passage.stretches {
                deletes.extend(delete(tx, stretch.text, stretch.chars())?);
            }
            let change = Change::Replace {
                stretches: passage.stretches.clone(),
                deletes,
            };
            let entry = tx.replace(change, None)?;
            let key = StateKey(text_of_entry(tx.key, entry));
            text.write(tx, key, 0)?;
            Ok(entry)
        })
    }

    /// Decides for one version of an open passage, by its index. The others go, and undo brings
    /// them all back.
    pub fn choose(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        passage: Id,
        version: usize,
    ) -> Result<(), EditorError> {
        self.run(client, now_ms, false, |_, tx| {
            let open = tx.structure.blocks.iter().flat_map(|b| &b.open);
            let open = open.clone().find(|open| open.id == passage).cloned();
            let open = open.ok_or(EditorError::UnknownPassage)?;
            let chosen = open.versions.get(version);
            let chosen = chosen.ok_or(EditorError::UnknownPassage)?.replacement;
            let known: Vec<Replacement> = open
                .versions
                .iter()
                .filter_map(|v| {
                    let all = &tx.structure.replacements;
                    all.iter().find(|r| Some(r.id) == v.replacement).cloned()
                })
                .collect();
            for other in known.iter().filter(|r| Some(r.id) != chosen) {
                drop_replacement(tx, other)?;
            }
            let Some(chosen) = known.iter().find(|r| Some(r.id) == chosen) else {
                return Ok(());
            };
            // What others put into the passage goes with it, and is no surprise any more.
            tx.refresh();
            let mut inside = Vec::new();
            for segment in tx.structure.inside(chosen.id) {
                let text = tx.client.doc().read_text(segment.id.text_key());
                let chars = match text.filter(|_| !segment.range.is_empty()) {
                    Some(text) => text.passage(segment.range).map_err(SyncError::from)?.chars,
                    None => Vec::new(),
                };
                inside.push((segment.id, chars));
            }
            for (segment, chars) in inside {
                delete(tx, segment.text, chars)?;
                if segment.cut == 0 {
                    tx.push(Change::Join {
                        segment,
                        onto: None,
                    })?;
                }
            }
            let known = tx.deletes_on_passage(chosen.id);
            tx.accept(chosen.id, known, false)?;
            Ok(())
        })
    }
}

/// The whole text of a block as a passage.
pub(crate) fn whole(doc: &SyncDoc, block: &Block) -> Result<Passage, EditorError> {
    describe(doc, block, 0, block.len())
}

fn describe(doc: &SyncDoc, block: &Block, from: usize, to: usize) -> Result<Passage, EditorError> {
    if block.open_at().any(|at| (from..=to).contains(&at)) {
        return Err(EditorError::OpenPassage);
    }
    let mut stretches = Vec::new();
    if from == to {
        let (ix, at) = block.locate(from).ok_or(EditorError::UnknownBlock)?;
        stretches.push(stretch(doc, &block.segments[ix], at, at)?);
    }
    let mut before = 0;
    for segment in &block.segments {
        let len = segment.range.len();
        let (a, b) = (
            from.clamp(before, before + len),
            to.clamp(before, before + len),
        );
        if a < b {
            let start = segment.range.start;
            let (a, b) = (start + a - before, start + b - before);
            stretches.push(stretch(doc, segment, a, b)?);
        }
        before += len;
    }
    // One more for each delete that is named when it is replaced.
    let pieces: usize = stretches.iter().map(|s| s.chars.len() + 2).sum();
    if pieces > MAX_SPANS {
        return Err(EditorError::PassageTooLong);
    }
    Ok(Passage {
        block: block.id,
        stretches,
    })
}

/// Withdraws a replacement: its text goes, and the passage returns with everything that others did
/// to it.
fn drop_replacement(tx: &mut Transaction<'_>, other: &Replacement) -> Result<(), EditorError> {
    if other.in_effect() {
        let voices = other.voices.iter().map(|(id, _)| *id).collect();
        tx.withdraw(other.id, voices)?;
    }
    let ops: Vec<IdSpan> = other
        .voices
        .iter()
        .flat_map(|(_, ops)| ops.iter().copied())
        .collect();
    for stretch in &other.stretches {
        let Some(text) = tx.client.doc().read_text(StateKey(stretch.text)) else {
            continue;
        };
        let chars = stretch.chars();
        let mut targets: Vec<IdSpan> = Vec::new();
        for deletion in text.deletes_on(&chars) {
            let own = without(&[deletion.ops], &ops).is_empty();
            if own && !targets.contains(&deletion.ops) {
                targets.push(deletion.ops);
            }
        }
        if !targets.is_empty() {
            let undo = TextUndo::TakeBack {
                targets,
                chars,
                taken: true,
            };
            tx.text(StateKey(stretch.text), &TextCommand::Revert(&undo))?;
        }
    }
    if other.is_suggested {
        tx.push(Change::Decline { entry: other.id })?;
        return Ok(());
    }
    let text = text_of_entry(tx.key, other.id);
    let chars = tx.client.doc().read_text(StateKey(text));
    let chars = chars.map_or_else(Vec::new, |t| t.visible_spans().collect());
    delete(tx, text, chars)?;
    Ok(())
}

/// Deletes characters by id, also those somebody else has deleted. Returns the operation.
pub(crate) fn delete(
    tx: &mut Transaction<'_>,
    text: u64,
    chars: Vec<IdSpan>,
) -> Result<Option<Ids>, EditorError> {
    if chars.is_empty() {
        return Ok(None);
    }
    let made = tx.step.len();
    let undo = TextUndo::Remove(chars);
    tx.text(StateKey(text), &TextCommand::Revert(&undo))?;
    Ok(tx.step.get(made).map(|(_, ops)| (*ops).into()))
}

/// The bytes `from..to` of a segment, with their edges.
fn stretch(
    doc: &SyncDoc,
    segment: &Segment,
    from: usize,
    to: usize,
) -> Result<Stretch, EditorError> {
    let text = segment.id.text;
    let empty = TextSeq::new();
    let seq = doc.read_text(StateKey(text)).unwrap_or(&empty);
    let next = |at, bias| {
        let anchor = seq.anchor(at, bias).map_err(SyncError::from)?;
        Ok::<_, EditorError>((!anchor.is_edge()).then(|| anchor.id.into()))
    };
    let before = if from == segment.range.start {
        None
    } else {
        next(from, AnchorBias::Left)?
    };
    let behind = if to == segment.range.end {
        segment.next.map(Edge::Segment)
    } else {
        next(to, AnchorBias::Right)?.map(Edge::Char)
    };
    let chars = if from == to {
        Vec::new()
    } else {
        let passage = seq.passage(from..to).map_err(SyncError::from)?;
        passage.chars.into_iter().map(Ids::from).collect()
    };
    Ok(Stretch {
        text,
        from: before.map_or(Edge::Segment(segment.id), Edge::Char),
        to: behind.unwrap_or(Edge::End),
        chars,
    })
}
