//! Describing and replacing a passage (`Passage`, `Editor::passage`, `Editor::rewrite`).

use nativeview_crdt::says::Stand;
use nativeview_crdt::text::{AnchorBias, IdSpan};
use nativeview_crdt::{OpId, PeerId, TextSeq};
use nativeview_sync::{StateKey, SyncClient, SyncDoc, SyncError};

use crate::FastMap;
use crate::editor::{Editor, Position};
use crate::error::EditorError;
use crate::log::{Change, Edge, Id, MAX_SPANS, Stretch, text_of_entry};
use crate::replace::{DeleteStand, edge_anchor, push_unique_peer, version};
use crate::rich::RichText;
use crate::steps::{check_text, checked};
use crate::structure::{Block, Segment};

/// A passage of one block as somebody saw it. Take it when a person or a program begins to work on
/// the passage, and give it to [`Editor::rewrite`] or [`crate::Edit::Rewrite`] with the result,
/// however long that takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Passage {
    pub(crate) stretches: Vec<Stretch>,
    /// Named characters per stretch (written as `Delete` ops in the unit, never repeated in `Stretch`).
    pub(crate) chars: Vec<Vec<IdSpan>>,
    /// Active local (non-crossing) mark ops in the passage when described.
    pub(crate) seen_marks: Vec<Id>,
}

impl Passage {
    /// Returns `true` when the passage contains no characters (a caret insertion point).
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.chars.iter().all(Vec::is_empty)
    }
}

impl Editor {
    /// Describes the text between two places of one block as it is now.
    pub fn passage(
        &self,
        doc: &SyncDoc,
        from: Position,
        to: Position,
    ) -> Result<Passage, EditorError> {
        self.with_structure(doc, |structure| {
            let index = structure.block_of(from.block);
            if index != structure.block_of(to.block) {
                return Err(EditorError::SeveralBlocks);
            }
            let block = &structure.blocks[index.ok_or(EditorError::UnknownBlock)?];
            check_text(self.schema(), block)?;
            let from = checked(doc, block, from.offset)?;
            let to = checked(doc, block, to.offset)?.max(from);
            describe(doc, block, from, to)
        })
    }

    /// Replaces a passage by `text` in one unit: the `Replace` entry, deletes naming the old
    /// characters, and the insert + formatting of `text` in a text of its own. Undo brings back
    /// exactly the old passage.
    pub fn rewrite(
        &mut self,
        client: &mut SyncClient,
        now_ms: u64,
        passage: &Passage,
        text: impl Into<RichText>,
    ) -> Result<Id, EditorError> {
        let text: RichText = text.into();
        self.run(client, now_ms, false, |_, tx| {
            let change = Change::Replace {
                stretches: passage.stretches.clone(),
                seen_marks: passage.seen_marks.clone(),
            };
            let entry = tx.push(change)?;
            for (stretch, chars) in passage.stretches.iter().zip(&passage.chars) {
                if !chars.is_empty() {
                    tx.delete(stretch.text, chars)?;
                }
            }
            let key = StateKey(text_of_entry(tx.key, entry));
            text.write(tx, key, 0)?;
            Ok(entry)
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
    let mut chars = Vec::new();
    let mut seen_marks: Vec<Id> = Vec::new();
    if from == to {
        let (ix, at) = block.locate(from).ok_or(EditorError::UnknownBlock)?;
        let (s, c, m) = stretch(doc, &block.segments[ix], at, at)?;
        stretches.push(s);
        chars.push(c);
        seen_marks.extend(m);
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
            let (s, c, m) = stretch(doc, segment, a, b)?;
            stretches.push(s);
            chars.push(c);
            seen_marks.extend(m);
        }
        before += len;
    }
    seen_marks.sort_unstable();
    seen_marks.dedup();
    if stretches.len() + seen_marks.len() > MAX_SPANS {
        return Err(EditorError::PassageTooLong);
    }
    Ok(Passage {
        stretches,
        chars,
        seen_marks,
    })
}

/// The bytes `from..to` of a segment, with their outer edges, named chars, and active local marks.
fn stretch(
    doc: &SyncDoc,
    segment: &Segment,
    from: usize,
    to: usize,
) -> Result<(Stretch, Vec<IdSpan>, Vec<Id>), EditorError> {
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
    let passage = seq.passage(from..to).map_err(SyncError::from)?;
    let local_marks: Vec<Id> = if seq.marks().next().is_some() {
        seq.local_mark_ops(&passage.start, &passage.end)
            .into_iter()
            .map(Id::from)
            .collect()
    } else {
        Vec::new()
    };
    Ok((
        Stretch {
            text,
            from: before.map_or(Edge::Segment(segment.id), Edge::Char),
            to: behind.unwrap_or(Edge::End),
        },
        passage.chars,
        local_marks,
    ))
}

pub(super) type UnitDeletesInfo = (
    Vec<Vec<IdSpan>>,
    Vec<(u64, Vec<IdSpan>)>,
    DeleteStand,
    Vec<PeerId>,
);

/// Resolves per-stretch deleted chars, delete op ids, and aggregate delete stand for a rewrite
/// unit, with a zero-HashMap fast path for single-stretch rewrites.
pub(super) fn resolve_unit_deletes(
    doc: &SyncDoc,
    stretches: &[Stretch],
    unit_ids: IdSpan,
    proposed: bool,
    stretches_by_id: Option<&FastMap<Id, &[Stretch]>>,
) -> UnitDeletesInfo {
    let says = doc.says();
    let has_says = says.has_says();

    // Fast path: 99%+ of rewrites cover a single stretch in one text -> single tree scan, zero maps.
    if let [s] = stretches {
        let Some(seq) = doc.read_text(StateKey(s.text)) else {
            return (vec![Vec::new()], Vec::new(), DeleteStand::Off, Vec::new());
        };
        let (ops, chars) = seq.delete_ops_and_chars_in(unit_ids);
        if ops.is_empty() {
            return (vec![Vec::new()], Vec::new(), DeleteStand::Off, Vec::new());
        }
        let mut acc = DeleteStandAcc::default();
        acc.observe(doc, says, has_says, s.text, &ops, proposed);
        let (delete_stand, delete_on_by) = acc.finish();
        return (vec![chars], vec![(s.text, ops)], delete_stand, delete_on_by);
    }

    let mut unit_deletes: Vec<(u64, Vec<IdSpan>)> = Vec::new();
    let mut deleted_by_text: FastMap<u64, Vec<IdSpan>> = FastMap::default();
    let mut count_by_text: FastMap<u64, usize> = FastMap::default();
    for s in stretches {
        *count_by_text.entry(s.text).or_insert(0) += 1;
    }

    let mut acc = DeleteStandAcc::default();

    for &text_raw in count_by_text.keys() {
        let Some(seq) = doc.read_text(StateKey(text_raw)) else {
            continue;
        };
        let (ops, chars) = seq.delete_ops_and_chars_in(unit_ids);
        if ops.is_empty() {
            continue;
        }
        deleted_by_text.insert(text_raw, chars);
        acc.observe(doc, says, has_says, text_raw, &ops, proposed);
        unit_deletes.push((text_raw, ops));
    }

    let (delete_stand, delete_on_by) = acc.finish();

    let stretch_chars: Vec<Vec<IdSpan>> = stretches
        .iter()
        .map(|s| {
            let Some(all) = deleted_by_text.get(&s.text) else {
                return Vec::new();
            };
            if count_by_text.get(&s.text).copied().unwrap_or(0) == 1 {
                return all.clone();
            }
            let Some(seq) = doc.read_text(StateKey(s.text)) else {
                return Vec::new();
            };
            let from_pos = resolve_nested_edge(&s.from, true, stretches_by_id)
                .and_then(|a| seq.anchor_position(&a));
            let to_pos = resolve_nested_edge(&s.to, false, stretches_by_id)
                .and_then(|a| seq.anchor_position(&a));
            let mut filtered = Vec::new();
            for &span in all {
                for i in 0..span.len {
                    let id = OpId::new(span.id.peer, span.id.seq + u64::from(i));
                    if let Some(pos) = seq.position(id)
                        && from_pos.is_none_or(|f| pos >= f)
                        && to_pos.is_none_or(|t| pos < t)
                    {
                        version::push_span(&mut filtered, IdSpan::new(id, 1));
                    }
                }
            }
            filtered
        })
        .collect();

    (stretch_chars, unit_deletes, delete_stand, delete_on_by)
}

/// Resolves an [`Edge`] to a [`nativeview_crdt::text::TextAnchor`], following inner rewrite cut
/// segments (`cut = 2k+1` -> inner `from`, `cut = 2k+2` -> inner `to`) up to 8 levels deep.
fn resolve_nested_edge(
    edge: &Edge,
    front: bool,
    stretches_by_id: Option<&FastMap<Id, &[Stretch]>>,
) -> Option<nativeview_crdt::text::TextAnchor> {
    let mut cur = *edge;
    let mut cur_front = front;
    for _ in 0..8 {
        if let Some(anchor) = edge_anchor(&cur, cur_front) {
            return Some(anchor);
        }
        let Edge::Segment(seg) = cur else {
            return None;
        };
        if seg.cut == 0 {
            return None;
        }
        let inner_id = seg.separator?;
        let inner_stretches = stretches_by_id?.get(&inner_id)?;
        let is_entry = seg.cut % 2 == 1;
        let k = ((seg.cut - 1) / 2) as usize;
        let inner_st = inner_stretches.get(k)?;
        if is_entry {
            cur = inner_st.from;
            cur_front = true;
        } else {
            cur = inner_st.to;
            cur_front = false;
        }
    }
    None
}

#[derive(Default)]
struct DeleteStandAcc {
    any_on: bool,
    any_off: bool,
    any_contested: bool,
    on_by: Vec<PeerId>,
}

impl DeleteStandAcc {
    fn observe(
        &mut self,
        doc: &SyncDoc,
        says: &nativeview_crdt::Says,
        has_says: bool,
        text_raw: u64,
        ops: &[IdSpan],
        proposed: bool,
    ) {
        if !has_says {
            if proposed {
                self.any_off = true;
            } else {
                self.any_on = true;
            }
            return;
        }
        let slot = doc.slot_name(StateKey(text_raw));
        for &op_span in ops {
            match says.stand(slot, op_span.id) {
                Stand::Contested => self.any_contested = true,
                Stand::On => self.any_on = true,
                Stand::Off => self.any_off = true,
                Stand::Unsaid if proposed => self.any_off = true,
                Stand::Unsaid => self.any_on = true,
            }
            for say in says.standing(slot, op_span.id) {
                if say.on {
                    push_unique_peer(&mut self.on_by, say.op.peer);
                }
            }
        }
    }

    fn finish(self) -> (DeleteStand, Vec<PeerId>) {
        let stand = if self.any_contested || (self.any_on && self.any_off) {
            DeleteStand::Contested
        } else if self.any_on {
            DeleteStand::On
        } else {
            DeleteStand::Off
        };
        (stand, self.on_by)
    }
}
