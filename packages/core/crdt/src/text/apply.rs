//! Applying operations of any replica, in any order, any number of times.

use super::op::{IdSpan, push_span, push_splice};
use super::order::{Run, RunBody, RunIx, RunState, key};
use super::switch::DeleteEntry;
use super::waiting::Progress;
use super::{TextBody, TextChange, TextError, TextMark, TextOp, TextSeq, TextSide, id_add};
use crate::hlc::OpId;
use crate::says::Effects;

/// Outcome of [`TextSeq::apply`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextApply {
    /// The operation (or a part of it) was new.
    Applied,
    /// Everything in it was known.
    Known,
    /// It refers to something that has not arrived; it is kept and applied once that arrives.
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
        self.apply_in(op, Effects::default(), changes)
    }

    /// [`Self::apply`] in a document where people have said something about the deletes and the
    /// formatting of this text.
    pub fn apply_in(
        &mut self,
        op: &TextOp,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        op.validate()?;
        self.returned.clear();
        let outcome = self.apply_one(op, Progress::default(), effects, changes)?;
        if outcome == TextApply::Applied {
            self.wake(op.op_ids(), effects, changes);
        }
        Ok(outcome)
    }

    /// Applies a valid operation whose references are known up to `progress`.
    pub(super) fn apply_one(
        &mut self,
        op: &TextOp,
        progress: Progress,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> Result<TextApply, TextError> {
        let known = match op {
            TextOp::Mark { op, .. } => self.marks.contains_key(&key(*op)),
            TextOp::Fill { op, .. } => self.fills.contains_key(&key(*op)),
            _ => false,
        };
        if known {
            return Ok(TextApply::Known);
        }
        if let Some((id, progress)) = self.first_missing(op, progress) {
            return self.wait_for(id, op, progress);
        }
        match op {
            TextOp::Insert {
                id,
                parent,
                side,
                body,
            } => self.apply_insert(*id, *parent, *side, body, changes),
            TextOp::Delete { op, steps, spans } => {
                let entry = DeleteEntry::new(*steps, spans.clone());
                Ok(self.apply_delete(*op, &entry, effects, changes))
            }
            TextOp::Mark {
                op,
                timestamp,
                kind,
                value,
                start,
                end,
            } => {
                let is_on = effects.is_on(*op);
                self.add_mark(
                    TextMark {
                        op: *op,
                        timestamp: *timestamp,
                        kind: *kind,
                        value: value.clone(),
                        start: *start,
                        end: *end,
                    },
                    is_on,
                );
                if is_on {
                    self.push_format(start, end, changes);
                }
                Ok(TextApply::Applied)
            }
            TextOp::Fill { op, parts } => {
                for part in parts {
                    self.fill(part.span, &part.text, changes);
                }
                let filled = parts.iter().map(|part| part.span).collect();
                self.fills.insert(key(*op), filled);
                Ok(TextApply::Applied)
            }
        }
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
        let (mut rest, body) = match body {
            TextBody::Text(text) => (text.as_str(), RunBody::Text),
            TextBody::Withheld(_) => ("", RunBody::Withheld),
            TextBody::Refused(_) => ("", RunBody::Refused),
        };
        let mut outcome = TextApply::Known;
        let mut off = 0u32;
        while off < len {
            let cur = id_add(id, off);
            if let Some((ix, at)) = self.store.find(cur) {
                let run = self.store.run(ix);
                let n = (run.len - at).min(len - off);
                let span = IdSpan::new(cur, n);
                let old = run.state.body;
                let piece = skip_chars(&mut rest, n);
                if old < body {
                    match body {
                        RunBody::Text => self.fill(span, piece, changes),
                        _ => self.update_state(span, changes, |s| RunState { body, ..s }),
                    }
                    outcome = TextApply::Applied;
                }
                off += n;
                continue;
            }
            let mut n = len - off;
            if let Some(next) = self.store.next_known(cur) {
                n = u64::from(n).min(next - cur.seq) as u32;
            }
            let piece = skip_chars(&mut rest, n);
            let (parent, side) = if off == 0 {
                (parent, side)
            } else {
                (Some(id_add(id, off - 1)), TextSide::Right)
            };
            let state = RunState::new(body);
            if body != RunBody::Withheld {
                // Text kept through [`TextSeq::reset`] that is no secret any more.
                self.hidden.remove(IdSpan::new(cur, n));
            }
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
        let bytes = if self.store.run(ix).visible() {
            self.char_bytes(ix, self.store.start_byte(ix), at) as u32
        } else {
            0
        };
        self.store.split(ix, at, bytes)
    }

    /// Hides characters. All of them must be known.
    pub(super) fn apply_delete(
        &mut self,
        op: OpId,
        entry: &DeleteEntry,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) -> TextApply {
        let fresh = self.log_delete(op, entry, effects);
        if fresh.is_empty() {
            return TextApply::Known;
        }
        for span in fresh.iter().flat_map(DeleteEntry::effective) {
            self.cover(span, true, changes);
        }
        TextApply::Applied
    }

    /// Records a delete. Returns the parts that were not in the log.
    fn log_delete(
        &mut self,
        op: OpId,
        entry: &DeleteEntry,
        effects: Effects<'_>,
    ) -> Vec<DeleteEntry> {
        let ops = entry.ops();
        let mut fresh = Vec::new();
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
            let mut piece = entry.slice(off, n);
            piece.off = piece.off_in(cur, 0, n, effects);
            let appended = prev.is_some_and(|(seq, n)| {
                seq + u64::from(n) == cur.seq
                    && self
                        .deletes
                        .get_mut(&(cur.peer.0, seq))
                        .is_some_and(|e| e.try_append(&piece))
            });
            if !appended {
                self.deletes.insert(key(cur), piece.clone());
            }
            fresh.push(piece);
            off += n;
        }
        fresh
    }

    /// Counts one effective delete more (`up`) or less on the characters of `span`.
    pub(super) fn cover(&mut self, span: IdSpan, up: bool, changes: &mut Vec<TextChange>) {
        self.update_state(span, changes, |s| RunState {
            covers: if up { s.covers + 1 } else { s.covers - 1 },
            ..s
        });
    }

    /// Supplies the text of characters that arrived without it.
    pub(super) fn fill(&mut self, span: IdSpan, text: &str, changes: &mut Vec<TextChange>) {
        let mut rest = text;
        let mut at = span.id.seq;
        let mut open = Vec::new();
        self.for_each_piece(span, |piece| {
            skip_chars(&mut rest, (piece.span.id.seq - at) as u32);
            at = piece.span.last().seq + 1;
            let text = skip_chars(&mut rest, piece.span.len);
            if piece.state.body == RunBody::Withheld {
                open.push((piece.span, text));
            }
        });
        for (span, text) in open {
            // The author still has it.
            self.hidden.remove(span);
            self.hidden.put(span, text);
            self.update_state(span, changes, |s| RunState {
                body: RunBody::Text,
                ..s
            });
        }
    }

    /// Changes the state of every known character in `span`, and moves its text into or out of the
    /// visible text accordingly.
    pub(super) fn update_state(
        &mut self,
        span: IdSpan,
        changes: &mut Vec<TextChange>,
        change: impl Fn(RunState) -> RunState,
    ) {
        let mut off = 0u32;
        while off < span.len {
            let cur = id_add(span.id, off);
            let left = span.len - off;
            let Some((ix, at)) = self.store.find(cur) else {
                match self.store.next_known(cur) {
                    Some(next) if next - cur.seq < u64::from(left) => {
                        off += (next - cur.seq) as u32;
                        continue;
                    }
                    _ => return,
                }
            };
            let run = *self.store.run(ix);
            let n = (run.len - at).min(left);
            off += n;
            let state = change(run.state);
            if state == run.state {
                continue;
            }
            let ix = if at > 0 { self.split_run(ix, at) } else { ix };
            if at + n < run.len {
                self.split_run(ix, n);
            }
            let piece = IdSpan::new(cur, n);
            let mut bytes = self.store.run(ix).bytes as usize;
            if run.visible() && !state.visible() {
                let start = self.store.start_byte(ix);
                self.hidden.put(piece, &self.text[start..start + bytes]);
                self.text.replace_range(start..start + bytes, "");
                push_splice(changes, start, bytes, 0);
                bytes = 0;
            } else if !run.visible() && state.visible() {
                let mut text = String::new();
                let found = self.hidden.read(piece, &mut text);
                debug_assert_eq!(found, n, "hidden characters keep their text");
                self.hidden.remove(piece);
                let start = self.store.start_byte(ix);
                self.text.insert_str(start, &text);
                bytes = text.len();
                push_splice(changes, start, 0, bytes);
                push_span(&mut self.returned, piece);
            }
            if state.body == RunBody::Refused {
                self.hidden.remove(piece);
            }
            self.store.set_state(ix, state, bytes as u32);
            self.store.merge_around(ix);
        }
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
