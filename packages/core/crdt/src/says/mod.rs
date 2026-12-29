//! What people say about operations: that they are in effect, or that they are not.
//!
//! An operation is in effect until somebody says otherwise. Undoing a delete, choosing one of two
//! versions, and accepting a suggestion are all the same thing: a [`Say`] about operations, whatever
//! slots of a document they are in.
//!
//! # Who wins
//!
//! Nobody by a clock. A statement names the earlier ones it **answers**. Those that nobody answers
//! stand, and if they agree, that is what holds. If they do not, two people decided differently
//! without knowing of each other, and the operation is [`Stand::Contested`] until somebody who knows
//! both says something. A contested operation has no effect: a delete in doubt hides nothing.
//!
//! # Taking a statement back
//!
//! Its author can take a statement back ([`Unsay`]), and nobody else can. It then neither stands nor
//! answers anything, so exactly what held before holds again, with the names of those who said it.
//! Saying the opposite instead would not do that: if two people disagreed before, no single value
//! brings their disagreement back.

mod effects;
mod types;

use std::collections::BTreeMap;

use crate::hlc::{OpId, PeerId, VersionVector};
use crate::ranges::IdSet;
use crate::text::order::{IdKey, key};
use crate::text::{IdSpan, push_span};

pub use effects::Effects;
pub use types::{About, Say, Slot, Stand, Unsay};

/// Neighboring operations with the statements about them.
#[derive(Debug, Clone)]
struct Part {
    len: u32,
    says: Vec<IdKey>,
}

/// All statements about the operations of a document.
#[derive(Debug, Clone, Default)]
pub struct Says {
    said: BTreeMap<IdKey, Say>,
    /// By statement: when its author took it back or let it count again. The last one counts. The
    /// others stay only while the room may still refuse the last one.
    taken: BTreeMap<IdKey, Vec<(u64, bool)>>,
    /// Statements by what they are about. Parts of one slot never overlap.
    parts: BTreeMap<(Slot, IdKey), Part>,
    /// Operation ids belonging to proposed units (inactive until a statement says `On`).
    proposed: IdSet,
    /// Open local proposed unit `(peer, first_seq)` while it is being written.
    open_proposed: Option<(PeerId, u64)>,
    /// Monotonic counter incremented on every mutation for O(1) cache invalidation.
    revision: u64,
}

impl Says {
    /// Forgets everything.
    pub fn clear(&mut self) {
        let next = self.revision.wrapping_add(1);
        *self = Self {
            revision: next,
            ..Self::default()
        };
    }

    /// Monotonic mutation revision of all statements in this table.
    #[inline]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether nobody has said anything and no unit is proposed.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.said.is_empty() && self.proposed.is_empty() && self.open_proposed.is_none()
    }

    /// Whether any [`Say`] statement has been recorded (O(1) fast path for `stand`/`standing`).
    #[inline]
    pub fn has_says(&self) -> bool {
        !self.said.is_empty()
    }

    /// Marks `ids` as belonging to a proposed unit (no effect until a statement says `On`).
    pub fn propose(&mut self, ids: IdSpan) {
        self.proposed.insert(ids);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Removes `ids` from the set of proposed operations (e.g. after a refusal).
    pub fn unpropose(&mut self, ids: IdSpan) {
        self.proposed.remove(ids);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Sets or clears an open local proposed unit `(peer, first_seq)`.
    pub fn set_open_proposed(&mut self, open: Option<(PeerId, u64)>) {
        self.open_proposed = open;
    }

    /// Whether `op` belongs to a proposed unit.
    #[inline]
    pub fn is_proposed(&self, op: OpId) -> bool {
        self.open_proposed
            .is_some_and(|(peer, seq)| peer == op.peer && op.seq >= seq)
            || self.proposed.within(IdSpan::new(op, 1)).next().is_some()
    }

    /// Whether an entry of a list or a formatting of a text is currently in effect.
    #[inline]
    pub fn is_on(&self, slot: Slot, op: OpId) -> bool {
        self.stand(slot, op).is_on_when(self.is_proposed(op))
    }

    /// A statement by its id, whether or not it stands.
    #[inline]
    pub fn get(&self, op: OpId) -> Option<&Say> {
        self.said.get(&key(op))
    }

    /// Whether every one of `ids` is a statement.
    pub fn has_all(&self, ids: IdSpan) -> bool {
        self.said.range(key(ids.id)..=key(ids.last())).count() as u64 == u64::from(ids.len)
    }

    /// Whether the author has taken the statement back.
    pub fn is_taken_back(&self, say: OpId) -> bool {
        self.is_void(key(say))
    }

    fn is_void(&self, say: IdKey) -> bool {
        let last = self.taken.get(&say).and_then(|all| all.last());
        last.is_some_and(|(_, taken)| *taken)
    }

    /// Adds a statement. Returns `false` when it was known.
    pub fn insert(&mut self, say: Say) -> bool {
        let at = key(say.op);
        if self.said.contains_key(&at) {
            return false;
        }
        for about in &say.about {
            for ops in &about.ops {
                self.note(about.slot, *ops, at);
            }
        }
        self.said.insert(at, say);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    fn note(&mut self, slot: Slot, ops: IdSpan, say: IdKey) {
        let peer = ops.id.peer.0;
        let end = ops.id.seq + u64::from(ops.len);
        self.cut(slot, ops.id);
        self.cut(slot, OpId::new(ops.id.peer, end));
        let mut at = ops.id.seq;
        while at < end {
            let next = self.parts.range_mut((slot, (peer, at))..(slot, (peer, end)));
            let next = next.map(|(&(_, (_, seq)), part)| (seq, part)).next();
            let stop = match next {
                Some((seq, part)) if seq == at => {
                    part.says.push(say);
                    at += u64::from(part.len);
                    continue;
                }
                Some((seq, _)) => seq,
                None => end,
            };
            let part = Part {
                len: (stop - at) as u32,
                says: vec![say],
            };
            self.parts.insert((slot, (peer, at)), part);
            at = stop;
        }
    }

    /// Splits the part that spans `at`, so that one begins there.
    fn cut(&mut self, slot: Slot, at: OpId) {
        let before = self.parts.range_mut(..(slot, key(at))).next_back();
        let Some((&(s, (peer, seq)), part)) = before else {
            return;
        };
        if s != slot || peer != at.peer.0 || seq + u64::from(part.len) <= at.seq {
            return;
        }
        let keep = (at.seq - seq) as u32;
        let rest = Part {
            len: part.len - keep,
            says: part.says.clone(),
        };
        part.len = keep;
        self.parts.insert((slot, key(at)), rest);
    }

    /// Notes that a statement was taken back or counts again. Returns `false` when that was known.
    pub fn unsay(&mut self, unsay: Unsay) -> bool {
        let all = self.taken.entry(key(unsay.say)).or_default();
        if all.last().is_some_and(|(seq, _)| *seq >= unsay.op.seq) {
            return false;
        }
        all.push((unsay.op.seq, unsay.taken));
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Forgets the statement `op`, which was refused.
    pub fn remove(&mut self, op: OpId) -> Option<Say> {
        let at = key(op);
        let say = self.said.remove(&at)?;
        self.revision = self.revision.wrapping_add(1);
        for (slot, ops) in say.about.iter().flat_map(|a| a.ops.iter().map(|o| (a.slot, *o))) {
            let (from, to) = (key(ops.id), key(ops.last()));
            for (_, part) in self.parts.range_mut((slot, from)..=(slot, to)) {
                part.says.retain(|s| *s != at);
            }
        }
        self.parts.retain(|_, part| !part.says.is_empty());
        Some(say)
    }

    /// Forgets `unsay`, which was refused.
    pub fn remove_unsay(&mut self, unsay: Unsay) {
        if let Some(all) = self.taken.get_mut(&key(unsay.say)) {
            all.retain(|(seq, _)| *seq != unsay.op.seq);
            if all.is_empty() {
                self.taken.remove(&key(unsay.say));
            }
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// The room has judged everything of the author of `say` up to the number `through`: of what
    /// they said about it up to then, only the last counts from now on, whatever it refuses later.
    /// Undoing and redoing one edit again and again leaves one of them.
    pub fn settle(&mut self, say: OpId, through: u64) {
        if let Some(all) = self.taken.get_mut(&key(say)) {
            let judged = all.partition_point(|(seq, _)| *seq <= through);
            all.drain(..judged.saturating_sub(1));
        }
    }

    /// The parts of `ops` somebody has said something about.
    fn parts_in(&self, slot: Slot, ops: IdSpan) -> impl Iterator<Item = (IdSpan, &[IdKey])> {
        let (peer, start) = key(ops.id);
        let end = start + u64::from(ops.len);
        let first = self
            .parts
            .range(..=(slot, (peer, start)))
            .next_back()
            .filter(|((s, (p, seq)), part)| {
                *s == slot && *p == peer && seq + u64::from(part.len) > start
            })
            .map_or(start, |((_, (_, seq)), _)| *seq);
        let parts = self.parts.range((slot, (peer, first))..(slot, (peer, end)));
        parts.map(move |(&(_, (_, seq)), part)| {
            let from = seq.max(start);
            let to = (seq + u64::from(part.len)).min(end);
            let ids = IdSpan::new(OpId::new(ops.id.peer, from), (to - from) as u32);
            (ids, part.says.as_slice())
        })
    }

    /// Those of `says` that stand, for the characters around `char` if given.
    fn standing_of<'a>(&'a self, slot: Slot, says: &[IdKey], char: Option<OpId>) -> Vec<&'a Say> {
        let count = |at: &IdKey| {
            let say = self.said.get(at).filter(|_| !self.is_void(*at));
            say.filter(|say| say.covers(slot, char))
        };
        let mut all: Vec<&Say> = says.iter().filter_map(count).collect();
        if all.len() > 1 {
            let answered: IdSet = all.iter().flat_map(|say| &say.answers).collect();
            all.retain(|say| answered.within(IdSpan::new(say.op, 1)).next().is_none());
        }
        all
    }

    pub(super) fn stand_of(&self, slot: Slot, says: &[IdKey], char: Option<OpId>) -> Stand {
        let mut out = Stand::Unsaid;
        for say in self.standing_of(slot, says, char) {
            out = match (out, say.on) {
                (Stand::Unsaid | Stand::On, true) => Stand::On,
                (Stand::Unsaid | Stand::Off, false) => Stand::Off,
                _ => Stand::Contested,
            };
        }
        out
    }

    /// What holds for an entry of a list or a formatting of a text.
    pub fn stand(&self, slot: Slot, op: OpId) -> Stand {
        if self.said.is_empty() {
            return Stand::Unsaid;
        }
        let part = self.parts_in(slot, IdSpan::new(op, 1)).next();
        part.map_or(Stand::Unsaid, |(_, says)| self.stand_of(slot, says, None))
    }

    /// The statements that stand about an entry of a list or a formatting of a text.
    pub fn standing(&self, slot: Slot, op: OpId) -> impl Iterator<Item = &Say> {
        let parts = self.parts_in(slot, IdSpan::new(op, 1));
        parts.flat_map(move |(_, says)| self.standing_of(slot, says, None))
    }

    /// What holds for every part of `chars`, which one operation with the statements `says` deletes.
    pub(super) fn stands_on(&self, slot: Slot, says: &[IdKey], chars: IdSpan) -> Vec<(IdSpan, Stand)> {
        let end = chars.id.seq + u64::from(chars.len);
        let limits = says.iter().filter_map(|at| self.said.get(at));
        let limits = limits.flat_map(|say| say.about.iter().filter(|a| a.slot == slot));
        let limits = limits.flat_map(|a| &a.chars).filter(|c| c.id.peer == chars.id.peer);
        let edges = limits.flat_map(|c| [c.id.seq, c.id.seq + u64::from(c.len)]);
        let mut cuts: Vec<u64> = edges.filter(|at| *at > chars.id.seq && *at < end).collect();
        cuts.push(end);
        cuts.sort_unstable();
        cuts.dedup();
        let mut at = chars.id;
        let mut out = Vec::with_capacity(cuts.len());
        for cut in cuts {
            let part = IdSpan::new(at, (cut - at.seq) as u32);
            out.push((part, self.stand_of(slot, says, Some(at))));
            at.seq = cut;
        }
        out
    }

    /// Splits `ops` into consecutive sub-spans uniform in `(is_proposed, says_list)`.
    pub(super) fn segments_of(
        &self,
        slot: Slot,
        ops: IdSpan,
    ) -> Vec<(IdSpan, bool, &[IdKey])> {
        let peer = ops.id.peer;
        let start = ops.id.seq;
        let end = start + u64::from(ops.len);
        let mut cuts: Vec<u64> = vec![start, end];
        let parts: Vec<(IdSpan, &[IdKey])> = self.parts_in(slot, ops).collect();
        for (p, _) in &parts {
            cuts.push(p.id.seq);
            cuts.push(p.id.seq + u64::from(p.len));
        }
        for p in self.proposed.within(ops) {
            cuts.push(p.id.seq);
            cuts.push(p.id.seq + u64::from(p.len));
        }
        if let Some((op_peer, op_seq)) = self.open_proposed
            && op_peer == peer
            && op_seq > start
            && op_seq < end
        {
            cuts.push(op_seq);
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut out = Vec::with_capacity(cuts.len().saturating_sub(1));
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            if a >= b {
                continue;
            }
            let first = OpId::new(peer, a);
            let span = IdSpan::new(first, (b - a) as u32);
            let proposed = self.is_proposed(first);
            let list = parts
                .iter()
                .find(|(p, _)| p.id.seq <= a && a < p.id.seq + u64::from(p.len))
                .map_or(&[][..], |(_, list)| *list);
            out.push((span, proposed, list));
        }
        out
    }

    /// Statements by one author, or by anybody, that count about `about`, answered or not.
    pub fn counting(&self, about: &[About], by: Option<PeerId>) -> Vec<IdSpan> {
        let mut out: Vec<IdKey> = Vec::new();
        for (slot, ops) in about.iter().flat_map(|a| a.ops.iter().map(|o| (a.slot, *o))) {
            out.extend(self.parts_in(slot, ops).flat_map(|(_, says)| says));
        }
        out.retain(|at| by.is_none_or(|by| by.0 == at.0) && !self.is_void(*at));
        out.sort_unstable();
        out.dedup();
        let mut spans = Vec::new();
        for (peer, seq) in out {
            push_span(&mut spans, IdSpan::new(OpId::new(PeerId(peer), seq), 1));
        }
        spans
    }

    /// Statements that `version` does not cover, and those taken back or counting again since.
    pub fn since(&self, version: &VersionVector) -> (Vec<&Say>, Vec<Unsay>) {
        let said = self.said.values().filter(|say| !version.contains(say.op));
        let taken = self.taken.iter().filter_map(|(&(peer, seq), all)| {
            let &(at, taken) = all.last()?;
            Some(Unsay {
                op: OpId::new(PeerId(peer), at),
                say: OpId::new(PeerId(peer), seq),
                taken,
            })
        });
        let taken = taken.filter(|unsay| !version.contains(unsay.op));
        (said.collect(), taken.collect())
    }
}
