//! Undo, redo, and restoring: operations that switch deletes and marks off and on again.

mod early;
mod seal;

use crate::hlc::{OpId, PeerId};
use crate::ranges::{IdSet, SeqRanges};
use crate::text::anchor::AnchorSide;
use crate::text::op::{IdSpan, TextFill};
use crate::text::order::{IdKey, RunBody, RunState, key};
use crate::text::votes::Votes;
use crate::text::{
    DeleteSteps, TextAnchor, TextChange, TextEdit, TextError, TextMark, TextOp, TextSeq, TextUndo,
    id_add,
};

/// Log entry for the deletes of one peer: consecutive single-character deletes share an entry.
#[derive(Debug, Clone)]
pub(in crate::text) struct DeleteEntry {
    pub(in crate::text) steps: DeleteSteps,
    pub(in crate::text) spans: Vec<IdSpan>,
    /// Who has taken it back, by deleted character: within one entry, a character belongs to one
    /// operation.
    pub(in crate::text) votes: Votes,
}

impl DeleteEntry {
    pub(in crate::text) fn new(steps: DeleteSteps, spans: Vec<IdSpan>) -> Self {
        Self {
            steps,
            spans,
            votes: Votes::default(),
        }
    }

    pub(in crate::text) fn ops(&self) -> u32 {
        match self.steps {
            DeleteSteps::Once => 1,
            DeleteSteps::Forward | DeleteSteps::Backward => self.spans.first().map_or(1, |s| s.len),
        }
    }

    /// Characters deleted by the operations `skip..skip + take`.
    pub(in crate::text) fn chars_of(&self, skip: u32, take: u32) -> Vec<IdSpan> {
        match (self.steps, self.spans.as_slice()) {
            (DeleteSteps::Forward | DeleteSteps::Backward, [span]) => {
                let len = (span.len - skip).min(take);
                let first = match self.steps {
                    DeleteSteps::Backward => span.len - skip - len,
                    _ => skip,
                };
                vec![IdSpan::new(id_add(span.id, first), len)]
            }
            _ => self.spans.clone(),
        }
    }

    /// Entry without its first `skip` operations and at most `take` of the rest.
    pub(in crate::text) fn slice(&self, skip: u32, take: u32) -> Self {
        let spans = self.chars_of(skip, take);
        Self {
            steps: self.steps,
            votes: self.votes.part(&spans),
            spans,
        }
    }

    /// Appends the entry `next`, whose operations directly follow, when both form one key-repeat.
    pub(in crate::text) fn try_append(&mut self, next: &Self) -> bool {
        let ([a], [b]) = (self.spans.as_mut_slice(), next.spans.as_slice()) else {
            return false;
        };
        let single = |steps, len| steps == DeleteSteps::Once && len == 1;
        let runs = |e: DeleteSteps, len, want| e == want || single(e, len);
        if a.id.peer != b.id.peer || a.len.checked_add(b.len).is_none() {
            return false;
        }
        if runs(self.steps, a.len, DeleteSteps::Forward)
            && runs(next.steps, b.len, DeleteSteps::Forward)
            && a.id.seq + u64::from(a.len) == b.id.seq
        {
            self.steps = DeleteSteps::Forward;
        } else if runs(self.steps, a.len, DeleteSteps::Backward)
            && runs(next.steps, b.len, DeleteSteps::Backward)
            && b.id.seq + u64::from(b.len) == a.id.seq
        {
            self.steps = DeleteSteps::Backward;
            a.id = b.id;
        } else {
            return false;
        }
        a.len += b.len;
        self.votes.append(&next.votes);
        true
    }
}

/// Log entry of a [`TextOp::TakeBack`].
#[derive(Debug, Clone)]
pub(in crate::text) struct TakeBack {
    pub(in crate::text) taken: bool,
    pub(in crate::text) targets: Vec<IdSpan>,
    pub(in crate::text) chars: Vec<IdSpan>,
    /// Characters it supplied the text of.
    pub(in crate::text) filled: Vec<IdSpan>,
}

/// A stored mark and who has taken it back.
#[derive(Debug, Clone)]
pub(in crate::text) struct MarkEntry {
    pub(in crate::text) mark: TextMark,
    pub(in crate::text) votes: Votes,
    /// Nobody has taken it back.
    pub(in crate::text) active: bool,
}

/// Characters someone deleted that would return if the delete were taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDeletion {
    /// The delete operations. Their peer is who deleted.
    pub ops: IdSpan,
    /// The characters.
    pub chars: Vec<IdSpan>,
}

fn minus(a: &SeqRanges, b: &SeqRanges) -> SeqRanges {
    let mut out = a.clone();
    for (from, to) in b.iter() {
        out.remove(from, to);
    }
    out
}

fn spans_of(like: IdSpan, ranges: &SeqRanges) -> impl Iterator<Item = IdSpan> + '_ {
    let span = move |(from, to): (u64, u64)| {
        IdSpan::new(OpId::new(like.id.peer, from), (to - from) as u32)
    };
    ranges.iter().map(span)
}

impl DeleteEntry {
    /// Characters whose delete is in effect.
    pub(in crate::text) fn effective(&self) -> Vec<IdSpan> {
        if self.votes.is_empty() {
            return self.spans.clone();
        }
        let part = |&span: &IdSpan| {
            let mut left = SeqRanges::new();
            left.insert(span.id.seq, span.id.seq + u64::from(span.len));
            let left = minus(&left, &self.votes.taken(span));
            spans_of(span, &left).collect::<Vec<_>>()
        };
        self.spans.iter().flat_map(part).collect()
    }

    /// Operations of this entry, which begins with `first`, that deleted `chars`: a part of one of
    /// its spans.
    fn ops_on(&self, first: OpId, chars: IdSpan) -> IdSpan {
        let at = |span: &IdSpan| (chars.id.seq - span.id.seq) as u32;
        match (self.steps, self.spans.first()) {
            (DeleteSteps::Forward, Some(span)) => IdSpan::new(id_add(first, at(span)), chars.len),
            (DeleteSteps::Backward, Some(span)) => {
                IdSpan::new(id_add(first, span.len - at(span) - chars.len), chars.len)
            }
            _ => IdSpan::new(first, 1),
        }
    }
}

impl TextSeq {
    pub(in crate::text) fn apply_take_back(
        &mut self,
        op: OpId,
        entry: TakeBack,
        early: Vec<IdSpan>,
        changes: &mut Vec<TextChange>,
    ) {
        for span in early {
            let about = (span.id.peer.0, key(op));
            self.early.entry(about).or_default().push(span);
        }
        let says = Some((op.seq, entry.taken));
        self.change_votes(op.peer, says, &entry.targets, &entry.chars, changes);
        self.taken_back.insert(key(op), entry);
    }

    /// Whether `targets` are deletes of `peer` and someone else has taken one of them back for some
    /// of `chars`.
    pub(in crate::text) fn is_kept_by_others(
        &self,
        peer: PeerId,
        targets: &[IdSpan],
        chars: &[IdSpan],
    ) -> bool {
        let scope: IdSet = chars.iter().collect();
        let own = targets.iter().all(|target| target.id.peer == peer);
        own && targets.iter().any(|target| {
            self.deletes_in(*target).any(|(_, skip, take, entry)| {
                let deleted = entry.chars_of(skip, take);
                let mut parts = deleted.iter().flat_map(|part| scope.within(*part));
                parts.any(|part| !entry.votes.taken_without(Some(peer), part).is_empty())
            })
        })
    }

    /// The log entries with deletes among `ops`: first operation of the entry, how many of its
    /// operations to skip, how many to take at most, and the entry.
    pub(in crate::text) fn deletes_in(
        &self,
        ops: IdSpan,
    ) -> impl Iterator<Item = (OpId, u32, u32, &DeleteEntry)> {
        let (peer, start) = key(ops.id);
        let end = start + u64::from(ops.len);
        let entries = self
            .deletes
            .range((peer, self.first_delete(ops))..(peer, end));
        entries.map(move |(&(_, seq), entry)| {
            let skip = start.saturating_sub(seq) as u32;
            let take = u32::try_from(end - seq.max(start)).unwrap_or(u32::MAX);
            (OpId::new(ops.id.peer, seq), skip, take, entry)
        })
    }

    /// Where the first log entry begins that reaches into `ops`.
    fn first_delete(&self, ops: IdSpan) -> u64 {
        let (peer, start) = key(ops.id);
        self.deletes
            .range(..=(peer, start))
            .next_back()
            .filter(|((p, seq), entry)| *p == peer && seq + u64::from(entry.ops()) > start)
            .map_or(start, |((_, seq), _)| *seq)
    }

    /// Counts what `by` says about `targets`, limited to `chars` for deletes, and updates everything
    /// whose effect starts or ends with that. `says` is the number of the statement and whether it
    /// takes the targets back; `None` makes `by` say nothing about them.
    fn change_votes(
        &mut self,
        by: PeerId,
        says: Option<(u64, bool)>,
        targets: &[IdSpan],
        chars: &[IdSpan],
        changes: &mut Vec<TextChange>,
    ) {
        let scope: IdSet = chars.iter().collect();
        let mut cover: Vec<(IdSpan, bool)> = Vec::new();
        let mut switched: Vec<IdKey> = Vec::new();
        for target in targets {
            let (peer, start) = key(target.id);
            let end = start + u64::from(target.len);
            let first = self.first_delete(*target);
            for (&(_, seq), entry) in self.deletes.range_mut((peer, first)..(peer, end)) {
                let skip = start.saturating_sub(seq) as u32;
                let take = u32::try_from(end - seq.max(start)).unwrap_or(u32::MAX);
                let deleted = entry.chars_of(skip, take);
                for part in deleted.iter().flat_map(|&part| scope.within(part)) {
                    if entry.votes.repeats(by, part, says) {
                        continue;
                    }
                    let before = entry.votes.taken(part);
                    entry.votes.set(by, part, says);
                    let after = entry.votes.taken(part);
                    cover.extend(spans_of(part, &minus(&after, &before)).map(|s| (s, false)));
                    cover.extend(spans_of(part, &minus(&before, &after)).map(|s| (s, true)));
                }
            }
            for (&at, entry) in self.marks.range_mut((peer, start)..(peer, end)) {
                let id = IdSpan::new(entry.mark.op, 1);
                entry.votes.set(by, id, says);
                if entry.active != entry.votes.taken(id).is_empty() {
                    switched.push(at);
                }
            }
        }
        for (span, up) in cover {
            self.cover(span, up, changes);
        }
        for at in switched {
            let Some(entry) = self.marks.get_mut(&at) else {
                continue;
            };
            entry.active = !entry.active;
            let (active, start, end) = (entry.active, entry.mark.start, entry.mark.end);
            self.count_edges(start, end, active);
            self.push_format(&start, &end, changes);
        }
    }

    pub(in crate::text) fn add_mark(&mut self, mark: TextMark) {
        self.count_edges(mark.start, mark.end, true);
        let entry = MarkEntry {
            votes: Votes::default(),
            active: true,
            mark,
        };
        self.marks.insert(key(entry.mark.op), entry);
    }

    /// Counts the edges of an effective mark that stick to a character from behind.
    pub(in crate::text) fn count_edges(&mut self, start: TextAnchor, end: TextAnchor, more: bool) {
        self.typed_end = None;
        for anchor in [start, end] {
            if anchor.side != AnchorSide::After || anchor.is_edge() {
                continue;
            }
            let count = self.after_anchors.entry(key(anchor.id)).or_insert(0);
            if more {
                *count += 1;
            } else {
                *count -= 1;
                if *count == 0 {
                    self.after_anchors.remove(&key(anchor.id));
                }
            }
        }
    }

    pub(in crate::text) fn push_format(
        &self,
        start: &TextAnchor,
        end: &TextAnchor,
        changes: &mut Vec<TextChange>,
    ) {
        if let Some(range) = self.resolve_range(start, end)
            && !range.is_empty()
        {
            changes.push(TextChange::Format {
                start: range.start,
                end: range.end,
            });
        }
    }

    /// Makes the local statement `op` about earlier operations. `None` when none of them is known.
    pub(in crate::text) fn take_back(
        &mut self,
        targets: Vec<IdSpan>,
        chars: Vec<IdSpan>,
        taken: bool,
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextEdit>, TextError> {
        if targets.is_empty() {
            return Ok(None);
        }
        let mut fill: Vec<TextFill> = Vec::new();
        if taken {
            for span in chars.iter().filter(|s| s.id.peer == op.peer) {
                self.for_each_piece(*span, |piece| {
                    if piece.state.body == RunBody::Withheld {
                        let known = self.hidden.parts(piece.span);
                        fill.extend(known.map(|(span, text)| TextFill {
                            span,
                            text: text.to_owned(),
                        }));
                    }
                });
            }
        }
        let undo = TextUndo::TakeBack {
            targets: targets.clone(),
            chars: chars.clone(),
            taken: !taken,
        };
        let op = TextOp::TakeBack {
            op,
            taken,
            targets,
            chars,
            fill,
        };
        self.apply(&op, changes)?;
        Ok(Some(TextEdit { op, undo }))
    }

    /// Everything that is deleted right now, by delete operation.
    pub fn deletions(&self) -> Vec<TextDeletion> {
        let mut out = Vec::new();
        for (&(peer, seq), entry) in &self.deletes {
            let first = OpId::new(PeerId(peer), seq);
            let mut chars = entry.effective();
            chars.retain(|span| self.is_deleted(*span));
            if entry.steps == DeleteSteps::Once {
                if !chars.is_empty() {
                    let ops = IdSpan::new(first, 1);
                    out.push(TextDeletion { ops, chars });
                }
                continue;
            }
            out.extend(chars.into_iter().map(|span| TextDeletion {
                ops: entry.ops_on(first, span),
                chars: vec![span],
            }));
        }
        out
    }

    /// The deletes in effect on `chars`, also on characters whose text is unknown here.
    pub fn deletes_on(&self, chars: &[IdSpan]) -> Vec<TextDeletion> {
        let scope: IdSet = chars.iter().collect();
        let mut out = Vec::new();
        for (&(peer, seq), entry) in &self.deletes {
            let first = OpId::new(PeerId(peer), seq);
            let effective = entry.effective();
            for span in effective.iter().flat_map(|&span| scope.within(span)) {
                let ops = entry.ops_on(first, span);
                out.push(TextDeletion {
                    ops,
                    chars: vec![span],
                });
            }
        }
        out
    }

    /// Whether some character of `span` has a text that could return.
    fn is_deleted(&self, span: IdSpan) -> bool {
        let mut found = false;
        self.for_each_piece(span, |piece| found |= piece.state.body == RunBody::Text);
        found
    }

    /// Text of characters by id, whether they are visible or deleted. Characters without a text
    /// are left out.
    pub fn text_of(&self, spans: &[IdSpan]) -> String {
        let mut out = String::new();
        for span in spans {
            self.for_each_piece(*span, |piece| {
                if piece.bytes.is_empty() {
                    self.hidden.read(piece.span, &mut out);
                } else {
                    out.push_str(&self.text[piece.bytes]);
                }
            });
        }
        out
    }

    /// Brings deleted characters back, whoever deleted them. For undoing one's own delete, use
    /// [`Self::revert`].
    ///
    /// The operation names the deletes it switches off, so the room can decide whether its author
    /// may do that ([`TextOp::TakeBack`]). `None` when none of `chars` is deleted.
    pub fn restore(
        &mut self,
        chars: &[IdSpan],
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextEdit>, TextError> {
        IdSpan::new(op, 1).validate()?;
        let scope: IdSet = chars.iter().collect();
        let (mut ops, mut returning) = (IdSet::default(), IdSet::default());
        for (&(peer, seq), entry) in &self.deletes {
            let first = OpId::new(PeerId(peer), seq);
            for span in entry.effective() {
                for part in scope.within(span) {
                    ops.insert(entry.ops_on(first, part));
                    returning.insert(part);
                }
            }
        }
        self.take_back(
            ops.iter().collect(),
            returning.iter().collect(),
            true,
            op,
            changes,
        )
    }

    /// Forgets everything, to receive it again. Withheld text stays: nobody else has it.
    #[doc(hidden)]
    pub fn reset(&mut self) {
        let mut fresh = Self::new();
        for (_, run) in self.store.iter() {
            if run.state.body == RunBody::Withheld {
                for (span, text) in self.hidden.parts(IdSpan::new(run.id, run.len)) {
                    fresh.hidden.put(span, text);
                }
            }
        }
        *self = fresh;
    }

    /// Removes the statement `op`, which was refused.
    pub(in crate::text) fn retract_take_back(&mut self, op: OpId, changes: &mut Vec<TextChange>) {
        let Some(entry) = self.taken_back.remove(&key(op)) else {
            return;
        };
        self.early.retain(|(_, statement), _| *statement != key(op));
        self.change_votes(op.peer, None, &entry.targets, &entry.chars, changes);
        // What this author said before counts again.
        let mine = (op.peer.0, 0)..=(op.peer.0, u64::MAX);
        let earlier: Vec<(IdKey, TakeBack)> = self
            .taken_back
            .range(mine)
            .filter(|(_, e)| e.targets.iter().any(|t| overlaps(t, &entry.targets)))
            .map(|(&at, e)| (at, e.clone()))
            .collect();
        for ((_, seq), e) in earlier {
            let says = Some((seq, e.taken));
            self.change_votes(op.peer, says, &e.targets, &e.chars, changes);
        }
        for span in entry.filled {
            self.update_state(span, changes, |s| match s.body {
                RunBody::Text => RunState {
                    body: RunBody::Withheld,
                    ..s
                },
                _ => s,
            });
        }
    }

    /// Takes the refused delete operations `ops` out of the log. What their author said about them
    /// later has no effect any more.
    pub(in crate::text) fn retract_delete(&mut self, ops: IdSpan, changes: &mut Vec<TextChange>) {
        let peer = ops.id.peer;
        let end = ops.id.seq + u64::from(ops.len);
        let mut freed = Vec::new();
        while let Some((&(p, seq), entry)) = self.deletes.range(..(peer.0, end)).next_back()
            && p == peer.0
            && seq + u64::from(entry.ops()) > ops.id.seq
        {
            let Some(entry) = self.deletes.remove(&(p, seq)) else {
                break;
            };
            let from = ops.id.seq.saturating_sub(seq) as u32;
            let to = (end - seq).min(u64::from(entry.ops())) as u32;
            if from > 0 {
                self.deletes.insert((p, seq), entry.slice(0, from));
            }
            if to < entry.ops() {
                self.deletes.insert((p, end), entry.slice(to, u32::MAX));
            }
            freed.extend(entry.slice(from, to - from).effective());
        }
        for span in freed {
            self.cover(span, false, changes);
        }
        self.expect_again(ops);
    }
}

fn overlaps(a: &IdSpan, spans: &[IdSpan]) -> bool {
    spans
        .iter()
        .any(|b| a.id.peer == b.id.peer && a.id.seq <= b.last().seq && b.id.seq <= a.last().seq)
}
