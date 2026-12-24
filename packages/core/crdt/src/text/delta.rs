//! Everything a replica at some version is missing, and the form in which it travels.
//!
//! A replica that keeps deleted text is not a reason to hand it out: whoever catches up gets the
//! places of deleted characters, not what they said. Their text follows when they become visible
//! again. Only a store and another server of the same room get everything.

use super::op::{IdSpan, TextBody, TextFill};
use super::order::{Run, RunBody, RunIx, key};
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
    /// travel without their text. Characters `since` covers that are visible again come with their
    /// text, because the receiver may have got them without. Refused characters are always listed:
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
        let mut returned = IdSet::default();
        for (&(peer, seq), entry) in &self.taken_back {
            let op = OpId::new(PeerId(peer), seq);
            if since.contains(op) {
                continue;
            }
            let mut fill = Vec::new();
            if deleted == Deleted::WithText {
                let filled = entry.filled.iter().map(|&span| TextFill {
                    text: self.text_of(&[span]),
                    span,
                });
                // Characters that were refused since then have no text left.
                fill.extend(filled.filter(|f| f.text.chars().count() == f.span.len as usize));
            } else {
                for &span in &entry.chars {
                    let known = since.get(span.id.peer);
                    if span.id.seq <= known {
                        let len = (known - span.id.seq + 1).min(u64::from(span.len)) as u32;
                        returned.insert(IdSpan::new(span.id, len));
                    }
                }
            }
            out.push(TextOp::TakeBack {
                op,
                taken: entry.taken,
                targets: entry.targets.clone(),
                chars: entry.chars.clone(),
                fill,
            });
        }
        for span in returned.iter() {
            self.visible_text(span, &mut out);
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
    /// it is: characters that are deleted in the meantime lose their text, and text that a
    /// [`TextOp::TakeBack`] brings along follows separately ([`Self::returned`]).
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
            TextOp::TakeBack {
                op: id,
                taken,
                targets,
                chars,
                fill,
            } if !fill.is_empty() && self.taken_back.contains_key(&key(*id)) => {
                Some(vec![TextOp::TakeBack {
                    op: *id,
                    taken: *taken,
                    targets: targets.clone(),
                    chars: chars.clone(),
                    fill: Vec::new(),
                }])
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

    /// Characters the last [`Self::apply`] made visible again. Someone who has them without their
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
        let mut visible = Vec::new();
        self.for_each_piece(span, |piece| {
            if piece.state.visible() {
                visible.push(piece.span);
            }
        });
        for span in visible {
            self.push_span(span, Deleted::Withheld, out);
        }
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
