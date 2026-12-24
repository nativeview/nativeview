//! Applying operations of any replica, in any order, any number of times.

use super::op::{DeleteEntry, IdSpan, push_splice};
use super::order::{Run, RunIx, RunState, key};
use super::{
    AnchorSide, MAX_WAITING_BYTES, MAX_WAITING_DELETES, MAX_WAITING_OPS, TextBody, TextChange,
    TextError, TextMark, TextOp, TextSeq, TextSide, id_add,
};
use crate::hlc::{OpId, PeerId};

/// Outcome of [`TextSeq::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextApply {
    /// The operation (or a part of it) was new.
    Applied,
    /// Everything in it was known.
    Known,
    /// It refers to a character that has not arrived; it is kept and applied once that arrives.
    Waiting,
}

impl TextSeq {
    /// Applies `op` and appends its visible effect to `changes`.
    ///
    /// Commutative and idempotent: replicas that received the same operations are equal, whatever
    /// the order or number of deliveries. On `Err` nothing changed.
    pub fn apply(
        &mut self,
        op: &TextOp,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        op.validate()?;
        let outcome = self.apply_one(op, changes)?;
        if outcome == TextApply::Applied
            && !self.waiting.is_empty()
            && let TextOp::Insert { .. } = op
        {
            self.wake(op.op_ids(), changes);
        }
        Ok(outcome)
    }

    fn apply_one(
        &mut self,
        op: &TextOp,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        match op {
            TextOp::Insert {
                id,
                parent,
                side,
                body,
            } => match parent {
                Some(p) if self.store.find(*p).is_none() => self.wait_for(*p, op),
                _ => self.apply_insert(*id, *parent, *side, body, changes),
            },
            TextOp::Delete { op, steps, spans } => {
                let entry = DeleteEntry {
                    steps: *steps,
                    spans: spans.clone(),
                };
                self.apply_delete(*op, entry, changes)
            }
            TextOp::Mark {
                op: id,
                timestamp,
                kind,
                value,
                start,
                end,
            } => {
                if self.marks.contains_key(&key(*id)) {
                    return Ok(TextApply::Known);
                }
                for anchor in [start, end] {
                    if !anchor.is_edge() && self.store.find(anchor.id).is_none() {
                        return self.wait_for(anchor.id, op);
                    }
                }
                self.add_mark(TextMark {
                    op: *id,
                    timestamp: *timestamp,
                    kind: *kind,
                    value: value.clone(),
                    start: *start,
                    end: *end,
                });
                if let Some(range) = self.resolve_range(start, end)
                    && !range.is_empty()
                {
                    changes.push(TextChange::Format {
                        start: range.start,
                        end: range.end,
                    });
                }
                Ok(TextApply::Applied)
            }
        }
    }

    pub(super) fn add_mark(&mut self, mark: TextMark) {
        for anchor in [mark.start, mark.end] {
            if anchor.side == AnchorSide::After && !anchor.is_edge() {
                *self.after_anchors.entry(key(anchor.id)).or_insert(0) += 1;
            }
        }
        self.marks.insert(key(mark.op), mark);
    }

    fn wait_for(&mut self, id: OpId, op: &TextOp) -> Result<TextApply, TextError> {
        if self
            .waiting
            .get(&key(id))
            .is_some_and(|ops| ops.contains(op))
        {
            return Ok(TextApply::Waiting);
        }
        let bytes = waiting_bytes(op);
        if self.waiting_ops >= MAX_WAITING_OPS || self.waiting_bytes + bytes > MAX_WAITING_BYTES {
            return Err(TextError::TooManyWaiting);
        }
        self.waiting.entry(key(id)).or_default().push(op.clone());
        self.waiting_ops += 1;
        self.waiting_bytes += bytes;
        Ok(TextApply::Waiting)
    }

    /// Returns `true` when a waiting operation refers to a character in `span`, whether or not
    /// that is what it waits for right now.
    pub fn waits_for(&self, span: IdSpan) -> bool {
        self.waiting.values().flatten().any(|op| {
            let mut refers = false;
            op.for_each_reference(|r| {
                refers |= r.id.peer == span.id.peer
                    && r.id.seq <= span.last().seq
                    && span.id.seq <= r.last().seq;
            });
            refers
        })
    }

    /// Applies everything that waited for one of `arrived`, and whatever that unblocks.
    fn wake(&mut self, arrived: IdSpan, changes: &mut Vec<TextChange>) {
        let mut ready = self.take_waiting(arrived);
        while let Some(op) = ready.pop() {
            // The operation was validated when it arrived, and re-queueing it for its second
            // anchor uses the room it just freed, so this cannot fail.
            if let Ok(TextApply::Applied) = self.apply_one(&op, changes)
                && let TextOp::Insert { .. } = op
            {
                ready.append(&mut self.take_waiting(op.op_ids()));
            }
        }
    }

    fn take_waiting(&mut self, arrived: IdSpan) -> Vec<TextOp> {
        let (from, to) = (key(arrived.id), key(id_add(arrived.id, arrived.len - 1)));
        let mut out = Vec::new();
        while let Some(k) = self.waiting.range(from..=to).next().map(|(&k, _)| k) {
            out.append(&mut self.waiting.remove(&k).unwrap_or_default());
        }
        self.waiting_ops -= out.len();
        self.waiting_bytes -= out.iter().map(waiting_bytes).sum::<usize>();
        out
    }

    fn apply_insert(
        &mut self,
        id: OpId,
        parent: Option<OpId>,
        side: TextSide,
        body: &TextBody,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        let len = body.char_len().ok_or(TextError::TooLong)?;
        let (mut rest, state) = match body {
            TextBody::Text(text) => (text.as_str(), RunState::Visible),
            TextBody::Deleted(_) => ("", RunState::Deleted),
            TextBody::Refused(_) => ("", RunState::Refused),
        };
        let mut outcome = TextApply::Known;
        let mut off = 0u32;
        while off < len {
            let cur = id_add(id, off);
            if let Some((ix, at)) = self.store.find(cur) {
                let run = self.store.run(ix);
                let n = (run.len - at).min(len - off);
                if run.state < state {
                    self.set_state(IdSpan::new(cur, n), state, changes);
                    outcome = TextApply::Applied;
                }
                skip_chars(&mut rest, n);
                off += n;
                continue;
            }
            let mut n = len - off;
            if let Some(next) = self.store.next_known(cur) {
                n = u64::from(n).min(next - cur.seq) as u32;
            }
            let mut state = state;
            if let Some((start, end)) = self.doomed_at_or_after(cur) {
                if start <= cur.seq {
                    n = u64::from(n).min(end - cur.seq) as u32;
                    state = state.max(RunState::Deleted);
                    self.undoom(IdSpan::new(cur, n));
                } else {
                    n = u64::from(n).min(start - cur.seq) as u32;
                }
            }
            let piece = skip_chars(&mut rest, n);
            let piece = if state == RunState::Visible {
                piece
            } else {
                ""
            };
            let (parent, side) = if off == 0 {
                (parent, side)
            } else {
                (Some(id_add(id, off - 1)), TextSide::Right)
            };
            let at = self.integrate(IdSpan::new(cur, n), parent, side, piece, state);
            push_splice(changes, at, 0, piece.len());
            outcome = TextApply::Applied;
            off += n;
        }
        Ok(outcome)
    }

    /// Puts new characters where the tree wants them. The parent must be known. Returns the byte
    /// offset of the inserted text.
    pub(super) fn integrate(
        &mut self,
        span: IdSpan,
        parent: Option<OpId>,
        side: TextSide,
        text: &str,
        state: RunState,
    ) -> usize {
        // One operation is limited to `u32` characters and a wire field to 4 MiB; `insert` checks
        // the byte length of local text.
        let bytes = text.len() as u32;
        let mut split_off: Option<RunIx> = None;
        if let Some((ix, off)) = parent.and_then(|p| self.store.find(p)) {
            let run = *self.store.run(ix);
            let extends = side == TextSide::Right
                && off + 1 == run.len
                && run.id.peer == span.id.peer
                && run.id.seq + u64::from(run.len) == span.id.seq
                && run.state == state
                && run.len.checked_add(span.len).is_some()
                && run.bytes.checked_add(bytes).is_some()
                && !self.store.has_right_run(run.last_id());
            if extends {
                let at = self.store.start_byte(ix) + run.bytes as usize;
                self.store.extend(ix, span.len, bytes);
                self.text.insert_str(at, text);
                // The run may now touch its own continuation that arrived earlier.
                self.store.try_merge(ix);
                return at;
            }
            let cut = match side {
                TextSide::Right => off + 1,
                TextSide::Left => off,
            };
            if cut > 0 && cut < run.len {
                split_off = Some(self.split_run(ix, cut));
            }
        }
        let ix = self.store.place(Run::new(
            span.id,
            parent.unwrap_or(OpId::ZERO),
            side,
            span.len,
            bytes,
            state,
        ));
        let at = self.store.start_byte(ix);
        self.text.insert_str(at, text);
        self.store.merge_around(ix);
        if let Some(prev) = split_off.and_then(|right| self.store.prev(right)) {
            self.store.try_merge(prev);
        }
        at
    }

    pub(super) fn split_run(&mut self, ix: RunIx, at: u32) -> RunIx {
        let start = self.store.start_byte(ix);
        let bytes = self.char_bytes(ix, start, at) as u32;
        self.store.split(ix, at, bytes)
    }

    pub(super) fn apply_delete(
        &mut self,
        op: OpId,
        entry: DeleteEntry,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        let waiting: usize = self.doomed.values().map(|r| r.range_count()).sum();
        if waiting + entry.spans.len() > MAX_WAITING_DELETES {
            return Err(TextError::TooManyWaiting);
        }
        if !self.log_delete(op, entry.clone()) {
            return Ok(TextApply::Known);
        }
        for span in &entry.spans {
            self.set_state(*span, RunState::Deleted, changes);
        }
        Ok(TextApply::Applied)
    }

    /// Records a delete. Returns `false` when all its operations are in the log.
    fn log_delete(&mut self, op: OpId, entry: DeleteEntry) -> bool {
        let ops = entry.ops();
        let mut fresh = false;
        let mut off = 0u32;
        while off < ops {
            let cur = id_add(op, off);
            let prev = self
                .deletes
                .range(..=key(cur))
                .next_back()
                .filter(|((peer, _), _)| *peer == cur.peer.0)
                .map(|(&(_, seq), e)| (seq, e.ops()));
            if let Some((seq, n)) = prev
                && cur.seq - seq < u64::from(n)
            {
                off += (seq + u64::from(n) - cur.seq).min(u64::from(ops - off)) as u32;
                continue;
            }
            let mut n = ops - off;
            if let Some((&(peer, seq), _)) = self.deletes.range(key(cur)..).next()
                && peer == cur.peer.0
            {
                n = u64::from(n).min(seq - cur.seq) as u32;
            }
            let piece = entry.slice(off, n);
            let appended = prev.is_some_and(|(seq, n)| {
                seq + u64::from(n) == cur.seq
                    && self
                        .deletes
                        .get_mut(&(cur.peer.0, seq))
                        .is_some_and(|e| e.try_append(&piece))
            });
            if !appended {
                self.deletes.insert(key(cur), piece);
            }
            fresh = true;
            off += n;
        }
        fresh
    }

    /// Raises the state of every known character in `span` to at least `state` and remembers the
    /// unknown ones.
    pub(super) fn set_state(
        &mut self,
        span: IdSpan,
        state: RunState,
        changes: &mut Vec<TextChange>,
    ) {
        let mut off = 0u32;
        while off < span.len {
            let cur = id_add(span.id, off);
            let left = span.len - off;
            let Some((ix, at)) = self.store.find(cur) else {
                let n = self
                    .store
                    .next_known(cur)
                    .map_or(left, |next| u64::from(left).min(next - cur.seq) as u32);
                self.doomed
                    .entry(cur.peer.0)
                    .or_default()
                    .insert(cur.seq, cur.seq + u64::from(n));
                off += n;
                continue;
            };
            let run = *self.store.run(ix);
            let n = (run.len - at).min(left);
            off += n;
            if run.state >= state {
                continue;
            }
            let ix = if at > 0 { self.split_run(ix, at) } else { ix };
            if at + n < run.len {
                self.split_run(ix, n);
            }
            let bytes = self.store.run(ix).bytes as usize;
            if bytes > 0 {
                let start = self.store.start_byte(ix);
                self.text.replace_range(start..start + bytes, "");
                push_splice(changes, start, bytes, 0);
            }
            self.store.hide(ix, state);
            self.store.merge_around(ix);
        }
    }

    fn doomed_at_or_after(&self, id: OpId) -> Option<(u64, u64)> {
        self.doomed.get(&id.peer.0)?.range_at_or_after(id.seq)
    }

    fn undoom(&mut self, span: IdSpan) {
        let PeerId(peer) = span.id.peer;
        if let Some(ranges) = self.doomed.get_mut(&peer) {
            ranges.remove(span.id.seq, span.id.seq + u64::from(span.len));
            if ranges.is_empty() {
                self.doomed.remove(&peer);
            }
        }
    }
}

pub(super) fn waiting_bytes(op: &TextOp) -> usize {
    match op {
        TextOp::Insert {
            body: TextBody::Text(text),
            ..
        } => text.len(),
        TextOp::Mark {
            value: Some(value), ..
        } => value.heap_bytes(),
        _ => 0,
    }
}

/// Cuts the first `n` characters off `text` and returns them.
fn skip_chars<'a>(text: &mut &'a str, n: u32) -> &'a str {
    let at = if text.is_ascii() {
        (n as usize).min(text.len())
    } else {
        text.char_indices()
            .nth(n as usize)
            .map_or(text.len(), |(at, _)| at)
    };
    let (head, tail) = text.split_at(at);
    *text = tail;
    head
}
