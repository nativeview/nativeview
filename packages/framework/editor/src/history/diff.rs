//! Compare identities rather than strings. Equal characters typed by different people are
//! distinct, and two independent edits need not turn everything between them into a replacement.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{IdSet, PeerId};
use nativeview_sync::{StateKey, SyncDoc};

use super::{HistorySnapshot, VersionHistory};
use crate::{Block, EditorError, Id, SegmentId, SuggestedEdit, Suggestion};

/// Net changes between two arbitrary checkpoints, in either direction.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoryDiff {
    /// Distinct peers whose actions were traversed, including decisions and undo.
    pub authors: Vec<PeerId>,
    /// Changes in original order followed by newly appearing blocks in destination order.
    pub blocks: Vec<BlockDiff>,
    /// Suggestions added, removed, edited, or decided, ordered by id.
    pub suggestions: Vec<Id>,
}

/// A changed block. Missing `before` means added, missing `after` means removed.
/// Two positions indicate a change of content, formatting, order, structure, or open versions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockDiff {
    /// Stable block identity.
    pub id: SegmentId,
    /// Position in the original document.
    pub before: Option<usize>,
    /// Position in the destination.
    pub after: Option<usize>,
    /// The block's effective formatting changed.
    pub formatting: bool,
    /// Deleted runs, with byte ranges in the original block.
    pub deleted: Vec<SpanDiff>,
    /// Inserted runs, with byte ranges in the destination block.
    pub inserted: Vec<SpanDiff>,
}

/// One run by one writer. For a deletion this is the writer of the removed text.
/// The peers responsible for the transition are in [`HistoryDiff::authors`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanDiff {
    /// UTF-8 byte range in the appropriate block.
    pub range: Range<usize>,
    /// The letters in that range.
    pub text: String,
    /// Peer who wrote the letters.
    pub author: PeerId,
}

impl VersionHistory {
    /// Diffs by block and character identity. A split or join transfers characters between
    /// blocks, so those characters appear as a deletion in one and an insertion in another.
    pub fn diff(&self, from: usize, to: usize) -> Result<HistoryDiff, EditorError> {
        self.check(from)?;
        self.check(to)?;
        let a = self.snapshot(from)?;
        if from == to {
            return Ok(HistoryDiff::default());
        }
        let b = self.snapshot(to)?;
        let authors = self.revisions[from.min(to)..from.max(to)]
            .iter()
            .map(|r| r.ids.id.peer)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(HistoryDiff {
            authors,
            blocks: blocks(&a, &b),
            suggestions: suggestions(&a, &b),
        })
    }
}

fn suggested_edit_changed(edit: &SuggestedEdit, a: &SyncDoc, b: &SyncDoc) -> bool {
    let same_key = |key: StateKey| {
        let ta = a.read_text(key);
        let tb = b.read_text(key);
        ta.map_or("", |t| t.as_str()) == tb.map_or("", |t| t.as_str())
            && ta.map(|t| t.mark_spans()).unwrap_or_default()
                == tb.map(|t| t.mark_spans()).unwrap_or_default()
    };
    match edit {
        SuggestedEdit::Rewrite { text, .. } => !same_key(*text),
        SuggestedEdit::Insert { blocks } => blocks.iter().any(|(_, key)| !same_key(*key)),
        SuggestedEdit::Remove { .. } | SuggestedEdit::SetKind { .. } => false,
    }
}

fn suggestions(a: &HistorySnapshot, b: &HistorySnapshot) -> Vec<Id> {
    fn index(snapshot: &HistorySnapshot) -> BTreeMap<Id, &Suggestion> {
        snapshot
            .structure
            .suggestions
            .iter()
            .map(|s| (s.id, s))
            .collect()
    }
    let left = index(a);
    let right = index(b);
    let ids: BTreeSet<_> = left.keys().chain(right.keys()).copied().collect();
    ids.into_iter()
        .filter(|id| {
            let (Some(x), Some(y)) = (left.get(id), right.get(id)) else {
                return true;
            };
            x != y
                || x.parts
                    .iter()
                    .any(|part| suggested_edit_changed(&part.edit, &a.doc, &b.doc))
        })
        .collect()
}

fn blocks(a: &HistorySnapshot, b: &HistorySnapshot) -> Vec<BlockDiff> {
    let old = &a.structure.blocks;
    let new = &b.structure.blocks;
    let positions = |blocks: &[Block]| {
        blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.id, i))
            .collect::<BTreeMap<_, _>>()
    };
    let left = positions(old);
    let right = positions(new);
    let mut shared = new.iter().filter(|b| left.contains_key(&b.id));
    let pairs = old
        .iter()
        .enumerate()
        .map(|(i, block)| (block.id, Some(i), right.get(&block.id).copied()))
        .chain(
            new.iter()
                .enumerate()
                .filter(|(_, b)| !left.contains_key(&b.id))
                .map(|(i, b)| (b.id, None, Some(i))),
        );
    let mut changes = Vec::new();
    for (id, before, after) in pairs {
        let x = before.map(|i| &old[i]);
        let y = after.map(|i| &new[i]);
        let old_runs = runs(&a.doc, x);
        let new_runs = runs(&b.doc, y);
        let formatting = x.map(|block| block.marks(&a.doc)).unwrap_or_default()
            != y.map(|block| block.marks(&b.doc)).unwrap_or_default();
        if let (Some(x), Some(y)) = (x, y) {
            let same_order = shared.next().is_some_and(|block| block.id == id);
            if same_order
                && !formatting
                && old_runs == new_runs
                && x.kind == y.kind
                && x.attributes == y.attributes
                && x.split_from == y.split_from
                && x.segments
                    .iter()
                    .map(|s| s.id)
                    .eq(y.segments.iter().map(|s| s.id))
                && x.open == y.open
                && x.open
                    .iter()
                    .flat_map(|o| &o.versions)
                    .all(|v| v.marks(&a.doc) == v.marks(&b.doc))
            {
                continue;
            }
        }
        let deleted = difference(
            x.map(|block| block.text(&a.doc)).unwrap_or_default(),
            &old_runs,
            &new_runs,
        );
        let inserted = difference(
            y.map(|block| block.text(&b.doc)).unwrap_or_default(),
            &new_runs,
            &old_runs,
        );
        changes.push(BlockDiff {
            id,
            before,
            after,
            formatting,
            deleted,
            inserted,
        });
    }
    changes
}

fn runs(doc: &SyncDoc, block: Option<&Block>) -> Vec<IdSpan> {
    crate::replace::joined(
        block
            .into_iter()
            .flat_map(|block| &block.segments)
            .flat_map(|segment| {
                let Some(seq) = doc.read_text(segment.id.text_key()) else {
                    return Vec::new();
                };
                seq.passage(segment.range.clone())
                    .map(|p| p.chars)
                    .unwrap_or_default()
            }),
    )
}

fn difference(text: String, runs: &[IdSpan], other: &[IdSpan]) -> Vec<SpanDiff> {
    let kept: IdSet = other.iter().collect();
    let mut changes: Vec<SpanDiff> = Vec::new();
    let mut chars = text.char_indices().peekable();
    for &run in runs {
        let mut seq = run.id.seq;
        for span in kept.outside(run) {
            for _ in seq..span.id.seq {
                chars.next();
            }
            let start = chars.peek().map_or(text.len(), |&(i, _)| i);
            for _ in 0..span.len {
                chars.next();
            }
            let end = chars.peek().map_or(text.len(), |&(i, _)| i);
            if let Some(last) = changes.last_mut()
                && last.range.end == start
                && last.author == span.id.peer
            {
                last.range.end = end;
                last.text.push_str(&text[start..end]);
            } else {
                changes.push(SpanDiff {
                    range: start..end,
                    text: text[start..end].to_owned(),
                    author: span.id.peer,
                });
            }
            seq = span.last().seq + 1;
        }
        for _ in seq..=run.last().seq {
            chars.next();
        }
    }
    changes
}
