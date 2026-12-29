//! Deletes and formatting that count or do not, as people have said ([`crate::says`]).

use crate::hlc::{OpId, PeerId};
use crate::ranges::IdSet;
use crate::says::{About, Effects};
use crate::text::anchor::AnchorSide;
use crate::text::op::{IdSpan, TextFill, push_span};
use crate::text::order::{IdKey, RunBody, RunState, key};
use crate::text::{
    DeleteSteps, TextAnchor, TextChange, TextError, TextMark, TextOp, TextSeq, id_add,
};

/// Log entry for the deletes of one peer: consecutive single-character deletes share an entry.
#[derive(Debug, Clone)]
pub(in crate::text) struct DeleteEntry {
    pub(in crate::text) steps: DeleteSteps,
    pub(in crate::text) spans: Vec<IdSpan>,
    /// Characters for which it has no effect. Within one entry, a character belongs to one
    /// operation.
    pub(in crate::text) off: IdSet,
}

impl DeleteEntry {
    pub(in crate::text) fn new(steps: DeleteSteps, spans: Vec<IdSpan>) -> Self {
        Self {
            steps,
            spans,
            off: IdSet::default(),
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
            off: spans.iter().flat_map(|&s| self.off.within(s)).collect(),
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
        next.off.iter().for_each(|span| self.off.insert(span));
        true
    }
}

/// A stored mark, and whether it is in effect.
#[derive(Debug, Clone)]
pub(in crate::text) struct MarkEntry {
    pub(in crate::text) mark: TextMark,
    pub(in crate::text) active: bool,
}

/// Characters someone deleted that would return if the delete were not in effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDeletion {
    /// The delete operations. Their peer is who deleted.
    pub ops: IdSpan,
    /// The characters.
    pub chars: Vec<IdSpan>,
}

impl DeleteEntry {
    /// Characters whose delete is in effect.
    pub(in crate::text) fn effective(&self) -> Vec<IdSpan> {
        if self.off.is_empty() {
            return self.spans.clone();
        }
        let on = self.spans.iter().flat_map(|&span| self.off.outside(span));
        on.collect()
    }

    /// The characters for which its operations `skip..skip + take` have no effect. The entry begins
    /// with the operation `first`.
    pub(in crate::text) fn off_in(
        &self,
        first: OpId,
        skip: u32,
        take: u32,
        effects: Effects<'_>,
    ) -> IdSet {
        let mut off = IdSet::default();
        let ops = IdSpan::new(id_add(first, skip), take.min(self.ops() - skip));
        effects.each_part(ops, |part, off_of| {
            let at = (part.id.seq - first.seq) as u32;
            let chars = self.chars_of(at, part.len).into_iter();
            chars.flat_map(off_of).for_each(|span| off.insert(span));
        });
        off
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

    /// Looks up again whether the deletes and the formatting among `ops` are in effect, after
    /// somebody has said something about them.
    #[doc(hidden)]
    pub fn switch(
        &mut self,
        ops: &[IdSpan],
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) {
        self.returned.clear();
        let mut cover: Vec<(IdSpan, bool)> = Vec::new();
        let mut switched: Vec<IdKey> = Vec::new();
        for ops in ops {
            let (peer, start) = key(ops.id);
            let end = start + u64::from(ops.len);
            let first = self.first_delete(*ops);
            for (&(_, seq), entry) in self.deletes.range_mut((peer, first)..(peer, end)) {
                let skip = start.saturating_sub(seq) as u32;
                let take = u32::try_from(end - seq.max(start)).unwrap_or(u32::MAX);
                let now = entry.off_in(OpId::new(ops.id.peer, seq), skip, take, effects);
                for chars in entry.chars_of(skip, take) {
                    let was: Vec<IdSpan> = entry.off.within(chars).collect();
                    let back = was.iter().flat_map(|&span| now.outside(span));
                    cover.extend(back.map(|span| (span, true)));
                    let gone = now.within(chars).flat_map(|span| entry.off.outside(span));
                    cover.extend(gone.map(|span| (span, false)));
                    entry.off.remove(chars);
                }
                now.iter().for_each(|span| entry.off.insert(span));
            }
            for (&at, entry) in self.marks.range((peer, start)..(peer, end)) {
                if entry.active != effects.is_on(entry.mark.op) {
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

    /// Characters that the deletes among `ops` name, whether or not those are in effect.
    #[doc(hidden)]
    pub fn deleted_by(&self, ops: IdSpan) -> Vec<IdSpan> {
        let entries = self.deletes_in(ops);
        entries
            .flat_map(|(_, skip, take, entry)| entry.chars_of(skip, take))
            .collect()
    }

    /// Delete operation ids and deleted character spans present in `ops` in one tree scan.
    #[doc(hidden)]
    pub fn delete_ops_and_chars_in(&self, ops: IdSpan) -> (Vec<IdSpan>, Vec<IdSpan>) {
        let mut op_spans = Vec::new();
        let mut char_spans = Vec::new();
        for (first, skip, take, entry) in self.deletes_in(ops) {
            let len = take.min(entry.ops().saturating_sub(skip));
            if len > 0 {
                push_span(&mut op_spans, IdSpan::new(id_add(first, skip), len));
            }
            for span in entry.chars_of(skip, take) {
                char_spans.push(span);
            }
        }
        (op_spans, char_spans)
    }

    /// Delete operation ids present in `ops` (whether or not in effect).
    #[doc(hidden)]
    pub fn delete_ops_in(&self, ops: IdSpan) -> Vec<IdSpan> {
        let mut out = Vec::new();
        for (first, skip, take, entry) in self.deletes_in(ops) {
            let len = take.min(entry.ops().saturating_sub(skip));
            if len > 0 {
                push_span(&mut out, IdSpan::new(id_add(first, skip), len));
            }
        }
        out
    }

    /// Mark operation ids present in `ops` (whether or not in effect).
    #[doc(hidden)]
    pub fn mark_ops_in(&self, ops: IdSpan) -> Vec<IdSpan> {
        let (peer, start) = key(ops.id);
        let end = start + u64::from(ops.len);
        let mut out = Vec::new();
        for (&(_, seq), _) in self.marks.range((peer, start)..(peer, end)) {
            push_span(&mut out, IdSpan::new(OpId::new(ops.id.peer, seq), 1));
        }
        out
    }

    /// Whether everything in `about` is exactly as somebody wants it who says `on`, and nobody
    /// disagrees.
    #[doc(hidden)]
    pub fn holds(&self, about: &About, on: bool, effects: Effects<'_>) -> bool {
        effects.holds(about, on, |ops| self.deleted_by(ops))
    }

    /// Text of characters by `author` that nobody else knows, although no delete hides them any
    /// more, now that something was said about the deletes `ops`.
    #[doc(hidden)]
    pub fn unknown_to_others(&self, author: PeerId, ops: &[IdSpan]) -> Vec<TextFill> {
        let mut out = Vec::new();
        let chars: IdSet = ops.iter().flat_map(|&ops| self.deleted_by(ops)).collect();
        for span in chars.iter().filter(|span| span.id.peer == author) {
            self.for_each_piece(span, |piece| {
                if piece.state.body == RunBody::Withheld && piece.state.covers == 0 {
                    let known = self.hidden.parts(piece.span);
                    out.extend(known.map(|(span, text)| TextFill {
                        span,
                        text: text.to_owned(),
                    }));
                }
            });
        }
        out
    }

    pub(in crate::text) fn add_mark(&mut self, mark: TextMark, active: bool) {
        if active {
            self.count_edges(mark.start, mark.end, true);
        }
        self.marks.insert(key(mark.op), MarkEntry { mark, active });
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

    /// Fast zero-allocation check for whether any delete entry in this text has an operation
    /// outside `ignored_ops`. When `false`, every delete on any character belongs to `ignored_ops`.
    #[doc(hidden)]
    pub fn has_delete_outside(&self, ignored_ops: &[IdSpan]) -> bool {
        'entries: for (&(peer, seq), entry) in &self.deletes {
            let len = entry.ops();
            let end = seq + u64::from(len);
            for span in ignored_ops {
                if span.id.peer.0 == peer
                    && span.id.seq <= seq
                    && span.id.seq + u64::from(span.len) >= end
                {
                    continue 'entries;
                }
            }
            return true;
        }
        false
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

    /// The deletes in effect on `chars`, whoever made them, and which of the characters they hide:
    /// what somebody who brings them back has to speak about. `None` when nothing is deleted.
    pub fn hiding(&self, chars: &[IdSpan]) -> Option<(Vec<IdSpan>, Vec<IdSpan>)> {
        let scope: IdSet = chars.iter().collect();
        let (mut ops, mut hidden) = (IdSet::default(), IdSet::default());
        for (&(peer, seq), entry) in &self.deletes {
            let first = OpId::new(PeerId(peer), seq);
            for span in entry.effective() {
                for part in scope.within(span) {
                    ops.insert(entry.ops_on(first, part));
                    hidden.insert(part);
                }
            }
        }
        (!ops.is_empty()).then(|| (ops.iter().collect(), hidden.iter().collect()))
    }

    /// Deletes the characters among `spans` that exist, also those someone else has deleted: if
    /// that returns, they stay deleted. `None` when there are none.
    pub fn delete_chars(
        &mut self,
        spans: &[IdSpan],
        op: OpId,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextOp>, TextError> {
        self.delete_chars_in(spans, op, Effects::default(), changes)
    }

    /// [`Self::delete_chars`] respecting statements/proposed units in `effects`.
    #[doc(hidden)]
    pub fn delete_chars_in(
        &mut self,
        spans: &[IdSpan],
        op: OpId,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> Result<Option<TextOp>, TextError> {
        let mut known = Vec::new();
        for span in spans {
            self.for_each_piece(*span, |piece| {
                if piece.state.body != RunBody::Refused {
                    push_span(&mut known, piece.span);
                }
            });
        }
        if known.is_empty() {
            return Ok(None);
        }
        self.delete_spans_in(known, op, effects, changes).map(Some)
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

    /// Takes back the refused [`TextOp::Fill`] with the id `op`.
    pub(in crate::text) fn retract_fill(&mut self, op: OpId, changes: &mut Vec<TextChange>) {
        for span in self.fills.remove(&key(op)).unwrap_or_default() {
            self.update_state(span, changes, |s| match s.body {
                RunBody::Text => RunState {
                    body: RunBody::Withheld,
                    ..s
                },
                _ => s,
            });
        }
    }

    /// Takes the refused delete operations `ops` out of the log.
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
    }
}
