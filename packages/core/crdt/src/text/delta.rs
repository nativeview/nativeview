//! Everything a replica at some version is missing, and the form in which it travels.
//!
//! A replica that keeps deleted text is not a reason to hand it out: whoever catches up gets the
//! places of deleted characters, not what they said. Their text follows when they become visible
//! again. Only a store and another server of the same room get everything.

use super::op::{IdSpan, TextBody, push_span};
use super::order::{Run, RunBody, RunIx};
use super::{TextOp, TextSeq, TextSide, id_add};
use crate::hlc::{OpId, PeerId, VersionVector};
use crate::ranges::IdSet;

/// Longest text of one insert in a delta, well below the wire's field limit.
const MAX_DELTA_TEXT_BYTES: usize = 1024 * 1024;

/// Whether deleted characters travel with their text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Deleted {
    WithText,
    Withheld,
}

impl TextSeq {
    /// Operations not covered by `since`, parents before children, for another participant.
    ///
    /// Runs travel as one operation however many keystrokes produced them. Deleted characters
    /// travel without their text. If one that `since` covers is visible again because of what somebody
    /// said, its text has to follow ([`Self::visible_text`]). Refused characters are always listed:
    /// a version vector counts them as seen whether or not their place is known.
    ///
    /// What this produces cannot replace the replica: use [`Self::full_delta_since`] to store it.
    pub fn delta_since(&self, since: &VersionVector) -> Vec<TextOp> {
        self.delta(since, Deleted::Withheld)
    }

    /// [`Self::delta_since`] with the text of deleted characters, for a store or another server of
    /// the same room. Do not send it to participants.
    pub fn full_delta_since(&self, since: &VersionVector) -> Vec<TextOp> {
        self.delta(since, Deleted::WithText)
    }

    fn delta(&self, since: &VersionVector, deleted: Deleted) -> Vec<TextOp> {
        let mut out = Vec::new();
        self.inserts_since(since, deleted, &mut out);
        for (&(peer, seq), entry) in &self.deletes {
            let known = since.get(PeerId(peer)).saturating_sub(seq - 1);
            if known < u64::from(entry.ops()) {
                let known = known as u32;
                let rest = entry.slice(known, u32::MAX);
                out.push(TextOp::Delete {
                    op: OpId::new(PeerId(peer), seq + u64::from(known)),
                    steps: rest.steps,
                    spans: rest.spans,
                });
            }
        }
        for mark in self.marks.values().map(|m| &m.mark) {
            if since.contains(mark.op) {
                continue;
            }
            out.push(TextOp::Mark {
                op: mark.op,
                timestamp: mark.timestamp,
                kind: mark.kind,
                value: mark.value.clone(),
                start: mark.start,
                end: mark.end,
            });
        }
        for (&(peer, seq), filled) in &self.fills {
            let op = OpId::new(PeerId(peer), seq);
            if since.contains(op) {
                continue;
            }
            // Characters that were refused since then have no text left.
            let parts = match deleted {
                Deleted::WithText => self.texts_of(filled),
                Deleted::Withheld => self.texts_of(&self.visible_among(filled)),
            };
            out.push(TextOp::Fill { op, parts });
        }
        let gone = match deleted {
            Deleted::WithText => IdSet::default(),
            Deleted::Withheld => self.waiting_deletes(),
        };
        for op in self.waiting() {
            let ids = op.op_ids();
            if since.get(ids.id.peer) < ids.id.seq + u64::from(ids.len) - 1 {
                match without_text(op, &gone) {
                    Some(parts) => out.extend(parts),
                    None => out.push(op.clone()),
                }
            }
        }
        out
    }

    /// The applied operation `op` as other participants get it now, or `None` when it travels as
    /// it is: characters that are deleted in the meantime lose their text.
    #[doc(hidden)]
    pub fn outgoing(&self, op: &TextOp) -> Option<Vec<TextOp>> {
        match op {
            TextOp::Insert {
                body: TextBody::Text(_),
                ..
            } => {
                let ids = op.op_ids();
                let (mut known, mut hidden) = (0, false);
                self.for_each_piece(ids, |piece| {
                    known += piece.span.len;
                    hidden |= !piece.state.visible();
                });
                if known < ids.len {
                    return without_text(op, &self.waiting_deletes());
                }
                if !hidden {
                    return None;
                }
                let mut out = Vec::new();
                self.push_span(ids, Deleted::Withheld, &mut out);
                Some(out)
            }
            TextOp::Fill { op, parts } => {
                let filled: Vec<IdSpan> = parts.iter().map(|part| part.span).collect();
                let visible = self.visible_among(&filled);
                (visible != filled).then(|| {
                    let parts = self.texts_of(&visible);
                    vec![TextOp::Fill { op: *op, parts }]
                })
            }
            _ => None,
        }
    }

    /// Characters that will be deleted as soon as what they or their deletes wait for arrives.
    fn waiting_deletes(&self) -> IdSet {
        let deletes = self.waiting().filter_map(|op| match op {
            TextOp::Delete { spans, .. } => Some(spans),
            _ => None,
        });
        deletes.flatten().collect()
    }

    /// Characters the last [`Self::apply`] or [`Self::switch`] made visible again. Someone who has them without their
    /// text needs it now ([`Self::visible_text`]).
    #[doc(hidden)]
    #[inline]
    pub fn returned(&self) -> &[IdSpan] {
        &self.returned
    }

    /// Characters nobody deletes any more whose text has not arrived. Whoever reports a version has
    /// to leave them out of it ([`VersionVector::lower`]), or a lost delivery is never made up for.
    #[doc(hidden)]
    pub fn missing_text(&self) -> impl Iterator<Item = IdSpan> + '_ {
        let runs = self.store.iter().map(|(_, run)| run);
        let open = runs.filter(|r| r.state.body == RunBody::Withheld && r.state.covers == 0);
        open.map(|run| IdSpan::new(run.id, run.len))
            .filter(|&span| self.hidden.parts(span).next().is_none())
    }

    /// Appends inserts of the characters in `span` that are visible, with their text.
    #[doc(hidden)]
    pub fn visible_text(&self, span: IdSpan, out: &mut Vec<TextOp>) {
        for span in self.visible_among(&[span]) {
            self.push_span(span, Deleted::Withheld, out);
        }
    }

    /// Appends inserts of the known characters in `span` with their text, even when deleted
    /// (for authorized hidden-text requests on open passages).
    #[doc(hidden)]
    pub fn hidden_text(&self, span: IdSpan, out: &mut Vec<TextOp>) {
        self.push_span(span, Deleted::WithText, out);
    }

    /// Bounded variant of [`Self::hidden_text`] that stops before exceeding `max_bytes` of
    /// estimated wire payload, returning `false` on overflow without allocating unbounded buffers.
    #[doc(hidden)]
    pub fn hidden_text_bounded(
        &self,
        span: IdSpan,
        max_bytes: usize,
        used_bytes: &mut usize,
        out: &mut Vec<TextOp>,
    ) -> bool {
        let mut parts = Vec::new();
        self.for_each_piece(span, |piece| parts.push(piece.span));
        for part in parts {
            if let Some((ix, at)) = self.store.find(part.id)
                && !self.push_part_bounded(ix, at, part.len, max_bytes, used_bytes, out)
            {
                return false;
            }
        }
        true
    }

    /// Sub-spans of `spans` whose characters exist here without their text (withheld).
    pub fn missing_text_in(&self, spans: &[IdSpan]) -> Vec<IdSpan> {
        let mut out = Vec::new();
        for &span in spans {
            self.for_each_piece(span, |piece| {
                if piece.state.body == RunBody::Withheld
                    && self.hidden.parts(piece.span).next().is_none()
                {
                    push_span(&mut out, piece.span);
                }
            });
        }
        out
    }

    fn visible_among(&self, spans: &[IdSpan]) -> Vec<IdSpan> {
        let mut visible = Vec::new();
        for span in spans {
            self.for_each_piece(*span, |piece| {
                if piece.state.visible() {
                    push_span(&mut visible, piece.span);
                }
            });
        }
        visible
    }

    /// Inserts of the known characters in `span` with all their text.
    pub(super) fn full_inserts(&self, span: IdSpan) -> Vec<TextOp> {
        let mut out = Vec::new();
        self.push_span(span, Deleted::WithText, &mut out);
        out
    }

    fn inserts_since(&self, since: &VersionVector, deleted: Deleted, out: &mut Vec<TextOp>) {
        // Document order puts left children in front of their parent, so walk up to the first
        // ancestor that is already sent before sending a run.
        let mut sent = vec![false; self.store.slab_len()];
        let mut path: Vec<RunIx> = Vec::new();
        for (ix, _) in self.store.iter() {
            let mut cur = Some(ix);
            while let Some(ix) = cur
                && !sent[ix as usize]
            {
                sent[ix as usize] = true;
                path.push(ix);
                cur = self.store.find(self.store.run(ix).parent).map(|(p, _)| p);
            }
            while let Some(ix) = path.pop() {
                let run = self.store.run(ix);
                // The version vector of a peer covers refused ids whether or not it ever saw their
                // structure, so that part is always sent.
                let known = match run.state.body {
                    RunBody::Refused => 0,
                    _ => since.get(run.id.peer).saturating_sub(run.id.seq - 1),
                };
                if known < u64::from(run.len) {
                    let known = known as u32;
                    self.push_part(ix, known, run.len - known, deleted, out);
                }
            }
        }
    }

    /// Appends inserts of the known characters in `span`.
    fn push_span(&self, span: IdSpan, deleted: Deleted, out: &mut Vec<TextOp>) {
        let mut parts = Vec::new();
        self.for_each_piece(span, |piece| parts.push(piece.span));
        for part in parts {
            if let Some((ix, at)) = self.store.find(part.id) {
                self.push_part(ix, at, part.len, deleted, out);
            }
        }
    }

    /// Appends the characters `off..off + len` of one run.
    fn push_part(&self, ix: RunIx, off: u32, len: u32, deleted: Deleted, out: &mut Vec<TextOp>) {
        let run: &Run = self.store.run(ix);
        let mut push = |off: u32, body: TextBody| {
            let (parent, side) = if off == 0 {
                ((run.parent != OpId::ZERO).then_some(run.parent), run.side)
            } else {
                (Some(id_add(run.id, off - 1)), TextSide::Right)
            };
            out.push(TextOp::Insert {
                id: id_add(run.id, off),
                parent,
                side,
                body,
            });
        };
        let hidden = !run.visible() && deleted == Deleted::Withheld;
        match run.state.body {
            RunBody::Refused => push(off, TextBody::Refused(len)),
            RunBody::Withheld => push(off, TextBody::Withheld(len)),
            RunBody::Text if hidden => push(off, TextBody::Withheld(len)),
            RunBody::Text => {
                let text = self.text_of(&[IdSpan::new(id_add(run.id, off), len)]);
                let (mut off, mut rest) = (off, text.as_str());
                while !rest.is_empty() {
                    let mut cut = rest.len().min(MAX_DELTA_TEXT_BYTES);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    let (piece, tail) = rest.split_at(cut);
                    push(off, TextBody::Text(piece.to_owned()));
                    off += piece.chars().count() as u32;
                    rest = tail;
                }
            }
        }
    }

    /// Bounded variant of [`Self::push_part`] for `Deleted::WithText` that checks `max_bytes`
    /// before materializing or cloning text slices.
    fn push_part_bounded(
        &self,
        ix: RunIx,
        off: u32,
        len: u32,
        max_bytes: usize,
        used_bytes: &mut usize,
        out: &mut Vec<TextOp>,
    ) -> bool {
        const OP_OVERHEAD: usize = 40;
        let run: &Run = self.store.run(ix);
        let charge = |used: &mut usize, extra: usize| -> bool {
            let next = used.saturating_add(extra);
            if next > max_bytes {
                *used = next;
                false
            } else {
                *used = next;
                true
            }
        };
        let mut push = |off: u32, body: TextBody| {
            let (parent, side) = if off == 0 {
                ((run.parent != OpId::ZERO).then_some(run.parent), run.side)
            } else {
                (Some(id_add(run.id, off - 1)), TextSide::Right)
            };
            out.push(TextOp::Insert {
                id: id_add(run.id, off),
                parent,
                side,
                body,
            });
        };
        match run.state.body {
            RunBody::Refused => {
                if !charge(used_bytes, OP_OVERHEAD) {
                    return false;
                }
                push(off, TextBody::Refused(len));
            }
            RunBody::Withheld => {
                if !charge(used_bytes, OP_OVERHEAD) {
                    return false;
                }
                push(off, TextBody::Withheld(len));
            }
            RunBody::Text => {
                // Every UTF-8 character occupies at least 1 byte; reject before materializing
                // huge slices if the lower bound already exceeds `max_bytes`.
                if used_bytes
                    .saturating_add(OP_OVERHEAD)
                    .saturating_add(len as usize)
                    > max_bytes
                {
                    *used_bytes = used_bytes
                        .saturating_add(OP_OVERHEAD)
                        .saturating_add(len as usize);
                    return false;
                }
                let text = self.text_of(&[IdSpan::new(id_add(run.id, off), len)]);
                let (mut off, mut rest) = (off, text.as_str());
                while !rest.is_empty() {
                    let mut cut = rest.len().min(MAX_DELTA_TEXT_BYTES);
                    while !rest.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    if !charge(used_bytes, OP_OVERHEAD + cut) {
                        return false;
                    }
                    let (piece, tail) = rest.split_at(cut);
                    push(off, TextBody::Text(piece.to_owned()));
                    off += piece.chars().count() as u32;
                    rest = tail;
                }
            }
        }
        true
    }

    /// Ids of all characters whose insert was refused but whose place is kept.
    #[doc(hidden)]
    pub fn refused_spans(&self) -> impl Iterator<Item = IdSpan> + '_ {
        self.store
            .iter()
            .filter(|(_, run)| run.state.body == RunBody::Refused)
            .map(|(_, run)| IdSpan::new(run.id, run.len))
    }
}

/// The insert `op` in parts, those in `gone` without their text. `None` when that changes nothing.
fn without_text(op: &TextOp, gone: &IdSet) -> Option<Vec<TextOp>> {
    let ids = op.op_ids();
    let is_text = matches!(
        op,
        TextOp::Insert {
            body: TextBody::Text(_),
            ..
        }
    );
    let hidden: Vec<IdSpan> = gone.within(ids).filter(|_| is_text).collect();
    if hidden.is_empty() {
        return None;
    }
    let kept = gone.outside(ids);
    let mut parts: Vec<(IdSpan, bool)> = kept.into_iter().map(|span| (span, false)).collect();
    parts.extend(hidden.into_iter().map(|span| (span, true)));
    parts.sort_unstable_by_key(|(span, _)| span.id.seq);
    let part = |(span, hide): (IdSpan, bool)| {
        let mut part = op.slice((span.id.seq - ids.id.seq) as u32, span.len);
        if let TextOp::Insert { body, .. } = &mut part
            && hide
        {
            *body = TextBody::Withheld(span.len);
        }
        part
    };
    Some(parts.into_iter().map(part).collect())
}
