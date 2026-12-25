//! Operations that arrived before something they refer to.

use super::op::IdSpan;
use super::order::key;
use super::{
    MAX_WAITING_BYTES, MAX_WAITING_OPS, TextApply, TextChange, TextError,
    TextOp, TextSeq, id_add,
};
use crate::hlc::OpId;
use crate::ranges::IdSet;
use crate::says::Effects;

/// How far the references of an operation are known: index of the reference and sequence number in
/// it. What arrived stays, so each search goes on where the last one stopped.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Progress(usize, u64);

#[derive(Debug, Clone)]
pub(super) struct Waiting {
    pub(super) op: TextOp,
    progress: Progress,
}

impl TextSeq {
    /// End of the known stretch that the character `id` lies in, or `None` when it has not arrived.
    fn known_until(&self, id: OpId) -> Option<u64> {
        let (ix, _) = self.store.find(id)?;
        Some(self.store.run(ix).last_id().seq + 1)
    }

    /// The characters of `ids` that have arrived.
    fn known_chars(&self, ids: IdSpan) -> IdSet {
        let end = ids.id.seq + u64::from(ids.len);
        let mut out = IdSet::default();
        let mut at = ids.id.seq;
        while at < end {
            let id = OpId::new(ids.id.peer, at);
            if let Some(next) = self.known_until(id) {
                out.insert(IdSpan::new(id, (next.min(end) - at) as u32));
                at = next;
            } else if let Some(next) = self.store.next_known(id) {
                at = next;
            } else {
                break;
            }
        }
        out
    }

    /// The deletes and formatting among `ops` that have not arrived.
    #[doc(hidden)]
    pub fn missing_ops(&self, ops: IdSpan) -> Vec<IdSpan> {
        let mut known: IdSet = self
            .deletes_in(ops)
            .map(|(first, skip, take, entry)| {
                IdSpan::new(id_add(first, skip), take.min(entry.ops() - skip))
            })
            .collect();
        for mark in self.marks.range(key(ops.id)..=key(ops.last())) {
            known.insert(IdSpan::new(mark.1.mark.op, 1));
        }
        for op in self.waiting() {
            if !matches!(op, TextOp::Insert { .. }) {
                known.insert(op.op_ids());
            }
        }
        known.outside(ops)
    }

    /// First character `op` refers to that has not arrived, looking from `progress` on.
    pub(super) fn first_missing(
        &self,
        op: &TextOp,
        progress: Progress,
    ) -> Option<(OpId, Progress)> {
        let Progress(first, from) = progress;
        for (ix, ids) in op.references().enumerate().skip(first) {
            let end = ids.id.seq + u64::from(ids.len);
            let mut at = ids.id.seq;
            if ix == first {
                at = at.max(from);
            }
            while at < end {
                let id = OpId::new(ids.id.peer, at);
                match self.known_until(id) {
                    Some(next) => at = next,
                    None => return Some((id, Progress(ix, at))),
                }
            }
        }
        None
    }

    pub(super) fn wait_for(
        &mut self,
        id: OpId,
        op: &TextOp,
        progress: Progress,
    ) -> Result<TextApply, TextError> {
        let queue = self.waiting.get(&key(id));
        if queue.is_some_and(|ops| ops.iter().any(|w| w.op == *op)) {
            return Ok(TextApply::Waiting);
        }
        let bytes = op.heap_bytes();
        if self.waiting_ops >= MAX_WAITING_OPS || self.waiting_bytes + bytes > MAX_WAITING_BYTES {
            return Err(TextError::TooManyWaiting);
        }
        self.waiting.entry(key(id)).or_default().push(Waiting {
            op: op.clone(),
            progress,
        });
        self.waiting_ops += 1;
        self.waiting_bytes += bytes;
        Ok(TextApply::Waiting)
    }

    /// Operations that wait.
    pub(super) fn waiting(&self) -> impl Iterator<Item = &TextOp> {
        self.waiting.values().flatten().map(|w| &w.op)
    }

    /// Characters in `span` that waiting operations refer to, whether or not that is what they wait
    /// for right now.
    #[doc(hidden)]
    pub fn awaited(&self, span: IdSpan) -> Vec<IdSpan> {
        let mut out = IdSet::default();
        for ids in self.waiting().flat_map(TextOp::references) {
            out.insert(ids);
        }
        out.within(span).collect()
    }

    /// Applies everything that waited for one of `arrived`, and whatever that unblocks.
    pub(super) fn wake(
        &mut self,
        arrived: IdSpan,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) {
        if self.waiting.is_empty() {
            return;
        }
        let mut ready = self.take_waiting(arrived);
        while let Some(Waiting { op, progress }) = ready.pop() {
            // The operation was validated when it arrived, and re-queueing it for the next thing
            // it needs uses the room it just freed, so this cannot fail.
            if let Ok(TextApply::Applied) = self.apply_one(&op, progress, effects, changes) {
                ready.append(&mut self.take_waiting(op.op_ids()));
            }
        }
    }

    fn take_waiting(&mut self, arrived: IdSpan) -> Vec<Waiting> {
        let (from, to) = (key(arrived.id), key(id_add(arrived.id, arrived.len - 1)));
        let mut out = Vec::new();
        while let Some(k) = self.waiting.range(from..=to).next().map(|(&k, _)| k) {
            out.append(&mut self.waiting.remove(&k).unwrap_or_default());
        }
        self.waiting_ops -= out.len();
        self.waiting_bytes -= out.iter().map(|w| w.op.heap_bytes()).sum::<usize>();
        out
    }

    /// Drops the operations `ids` from those that wait.
    pub(super) fn forget_waiting(
        &mut self,
        ids: IdSpan,
        effects: Effects<'_>,
        changes: &mut Vec<TextChange>,
    ) {
        if self.waiting.is_empty() {
            return;
        }
        let end = ids.last().seq + 1;
        let mut rest: Vec<TextOp> = Vec::new();
        for queue in self.waiting.values_mut() {
            queue.retain_mut(|w| {
                // What was known may be gone with the operation that is taken back.
                w.progress = Progress::default();
                let own = w.op.op_ids();
                if own.id.peer != ids.id.peer || own.id.seq >= end || own.last().seq < ids.id.seq {
                    return true;
                }
                let before = ids.id.seq.saturating_sub(own.id.seq) as u32;
                if before > 0 {
                    rest.push(w.op.slice(0, before));
                }
                if own.last().seq >= end {
                    rest.push(w.op.slice((end - own.id.seq) as u32, u32::MAX));
                }
                false
            });
        }
        self.waiting.retain(|_, queue| !queue.is_empty());
        self.waiting_ops = self.waiting.values().map(Vec::len).sum();
        self.waiting_bytes = self.waiting().map(TextOp::heap_bytes).sum();
        // The remaining parts may need less than the whole did.
        for op in rest {
            let applied = self.apply_one(&op, Progress::default(), effects, changes);
            if let Ok(TextApply::Applied) = applied {
                self.wake(op.op_ids(), effects, changes);
            }
        }
    }

    /// The characters `op` refers to that are neither here nor part of an operation that waits
    /// itself.
    #[doc(hidden)]
    pub fn missing_references(&self, op: &TextOp) -> Vec<IdSpan> {
        let inserts = self.waiting().filter(|op| matches!(op, TextOp::Insert { .. }));
        let incoming: IdSet = inserts.map(TextOp::op_ids).collect();
        let missing = |ids| self.known_chars(ids).outside(ids);
        let missing = op.references().flat_map(missing);
        missing.flat_map(|gap| incoming.outside(gap)).collect()
    }

    /// Whether all of `ops`, applied in this order, would be taken. An operation can be refused for
    /// what it says, or because too much waits already.
    #[doc(hidden)]
    pub fn check(&self, ops: &[&TextOp]) -> Result<(), TextError> {
        let mut arrived = IdSet::default();
        let (mut waiting, mut bytes) = (0, 0);
        for op in ops {
            op.validate()?;
            let waits = op.references().any(|ids| {
                let missing = self.known_chars(ids).outside(ids);
                missing.iter().any(|&gap| !arrived.outside(gap).is_empty())
            });
            if waits {
                waiting += 1;
                bytes += op.heap_bytes();
            } else if let TextOp::Insert { .. } = op {
                arrived.insert(op.op_ids());
            }
        }
        if waiting > 0
            && (self.waiting_ops + waiting > MAX_WAITING_OPS
                || self.waiting_bytes + bytes > MAX_WAITING_BYTES)
        {
            return Err(TextError::TooManyWaiting);
        }
        Ok(())
    }
}
