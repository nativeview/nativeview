//! Operations that arrived before something they refer to.

use super::op::{IdSpan, TextReference, push_span};
use super::order::key;
use super::{
    MAX_EARLY_STATEMENTS, MAX_WAITING_BYTES, MAX_WAITING_OPS, TextApply, TextChange, TextError,
    TextOp, TextSeq, id_add,
};
use crate::hlc::{OpId, PeerId};
use crate::ranges::IdSet;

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
    /// End of the known stretch that `id` lies in, or `None` when `id` has not arrived.
    fn known_until(&self, reference: TextReference, id: OpId) -> Option<u64> {
        if let TextReference::Chars(_) = reference {
            let (ix, _) = self.store.find(id)?;
            return Some(self.store.run(ix).last_id().seq + 1);
        }
        if self.marks.contains_key(&key(id)) || self.taken_back.contains_key(&key(id)) {
            return Some(id.seq + 1);
        }
        let (&(peer, seq), entry) = self.deletes.range(..=key(id)).next_back()?;
        let end = seq + u64::from(entry.ops());
        (peer == id.peer.0 && id.seq < end).then_some(end)
    }

    /// The parts of a reference that have arrived.
    pub(super) fn known_parts(&self, reference: TextReference) -> Vec<IdSpan> {
        let ids = reference.ids();
        let end = ids.id.seq + u64::from(ids.len);
        if let TextReference::Ops(_) = reference {
            // One walk over the log: a statement can be about any number of operations.
            let mut known: IdSet = self
                .deletes_in(ids)
                .map(|(first, skip, take, entry)| {
                    IdSpan::new(id_add(first, skip), take.min(entry.ops() - skip))
                })
                .collect();
            let single = key(ids.id)..(ids.id.peer.0, end);
            let marks = self.marks.range(single.clone()).map(|(&at, _)| at);
            let statements = self.taken_back.range(single).map(|(&at, _)| at);
            for (peer, seq) in marks.chain(statements) {
                known.insert(IdSpan::new(OpId::new(PeerId(peer), seq), 1));
            }
            return known.within(ids).collect();
        }
        let mut out = Vec::new();
        let mut at = ids.id.seq;
        while at < end {
            let id = OpId::new(ids.id.peer, at);
            if let Some(next) = self.known_until(reference, id) {
                push_span(&mut out, IdSpan::new(id, (next.min(end) - at) as u32));
                at = next;
            } else if let Some(next) = self.next_known(reference, id) {
                at = next;
            } else {
                break;
            }
        }
        out
    }

    /// First character `op` refers to that has not arrived, looking from `progress` on.
    pub(super) fn first_missing(
        &self,
        op: &TextOp,
        progress: Progress,
    ) -> Option<(OpId, Progress)> {
        let Progress(first, from) = progress;
        for (ix, reference) in op.references().enumerate().skip(first) {
            let TextReference::Chars(ids) = reference else {
                continue;
            };
            let end = ids.id.seq + u64::from(ids.len);
            let mut at = ids.id.seq;
            if ix == first {
                at = at.max(from);
            }
            while at < end {
                let id = OpId::new(ids.id.peer, at);
                match self.known_until(reference, id) {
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
        for reference in self.waiting().flat_map(TextOp::references) {
            if let TextReference::Chars(ids) = reference {
                out.insert(ids);
            }
        }
        out.within(span).collect()
    }

    /// Applies everything that waited for one of `arrived`, and whatever that unblocks.
    pub(super) fn wake(&mut self, arrived: IdSpan, changes: &mut Vec<TextChange>) {
        if self.waiting.is_empty() {
            return;
        }
        let mut ready = self.take_waiting(arrived);
        while let Some(Waiting { op, progress }) = ready.pop() {
            // The operation was validated when it arrived, and re-queueing it for the next thing
            // it needs uses the room it just freed, so this cannot fail.
            if let Ok(TextApply::Applied) = self.apply_one(&op, progress, changes) {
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
    pub(super) fn forget_waiting(&mut self, ids: IdSpan, changes: &mut Vec<TextChange>) {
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
            if let Ok(TextApply::Applied) = self.apply_one(&op, Progress::default(), changes) {
                self.wake(op.op_ids(), changes);
            }
        }
    }

    /// What `op` refers to that is neither here nor part of an operation that waits itself.
    #[doc(hidden)]
    pub fn missing_references(&self, op: &TextOp) -> Vec<TextReference> {
        let mut incoming: Option<[IdSet; 2]> = None;
        let mut out = Vec::new();
        for reference in op.references() {
            let known: IdSet = self.known_parts(reference).iter().collect();
            for gap in known.outside(reference.ids()) {
                let [chars, ops] = incoming.get_or_insert_with(|| self.incoming());
                match reference {
                    TextReference::Chars(_) => {
                        out.extend(chars.outside(gap).into_iter().map(TextReference::Chars));
                    }
                    TextReference::Ops(_) => {
                        out.extend(ops.outside(gap).into_iter().map(TextReference::Ops));
                    }
                }
            }
        }
        out
    }

    /// Whether all of `ops`, applied in this order, would be taken. An operation can be refused for
    /// what it says, or because too much waits already.
    #[doc(hidden)]
    pub fn check(&self, ops: &[&TextOp]) -> Result<(), TextError> {
        let mut arrived = [IdSet::default(), IdSet::default()];
        let (mut waiting, mut bytes, mut early) = (0, 0, 0);
        for op in ops {
            op.validate()?;
            let (mut waits, mut is_early) = (false, false);
            for reference in op.references() {
                let known: IdSet = self.known_parts(reference).iter().collect();
                let kind = usize::from(matches!(reference, TextReference::Ops(_)));
                let missing = known.outside(reference.ids());
                if missing
                    .iter()
                    .any(|&gap| !arrived[kind].outside(gap).is_empty())
                {
                    match reference {
                        TextReference::Chars(_) => waits = true,
                        TextReference::Ops(_) => is_early = true,
                    }
                }
            }
            if waits {
                waiting += 1;
                bytes += op.heap_bytes();
            } else {
                early += usize::from(is_early);
                arrived[usize::from(!matches!(op, TextOp::Insert { .. }))].insert(op.op_ids());
            }
        }
        let author = ops.first().map(|op| op.op_ids().id.peer.0);
        let open = || self.early.keys().filter(|(_, (by, _))| Some(*by) == author);
        if (waiting > 0
            && (self.waiting_ops + waiting > MAX_WAITING_OPS
                || self.waiting_bytes + bytes > MAX_WAITING_BYTES))
            || (early > 0 && open().count() + early > MAX_EARLY_STATEMENTS)
        {
            return Err(TextError::TooManyWaiting);
        }
        Ok(())
    }

    /// Characters and other operations that wait.
    fn incoming(&self) -> [IdSet; 2] {
        let mut out = [IdSet::default(), IdSet::default()];
        for op in self.waiting() {
            let kind = usize::from(!matches!(op, TextOp::Insert { .. }));
            out[kind].insert(op.op_ids());
        }
        out
    }

    fn next_known(&self, reference: TextReference, id: OpId) -> Option<u64> {
        if let TextReference::Chars(_) = reference {
            return self.store.next_known(id);
        }
        let range = key(id)..(id.peer.0, u64::MAX);
        let first = [
            self.deletes.range(range.clone()).next().map(|(k, _)| k.1),
            self.marks.range(range.clone()).next().map(|(k, _)| k.1),
            self.taken_back.range(range).next().map(|(k, _)| k.1),
        ];
        first.into_iter().flatten().min()
    }
}
