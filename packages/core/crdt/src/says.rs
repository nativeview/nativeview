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

use std::collections::BTreeMap;

use crate::hlc::{OpId, PeerId, VersionVector};
use crate::ranges::IdSet;
use crate::text::order::{IdKey, key};
use crate::text::{IdSpan, TextError, push_span, validate_spans};

/// A slot of a document: one text or one list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot {
    /// Logical namespace ID.
    pub namespace: u16,
    /// Text or list identifier.
    pub entity: u64,
}

/// Operations in one slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The slot.
    pub slot: Slot,
    /// Deletes and formatting of a text, or entries of a list.
    pub ops: Vec<IdSpan>,
    /// Limits this to some of the characters the deletes name. Empty = all of them.
    pub chars: Vec<IdSpan>,
}

/// Says whether operations are in effect. See the [module docs](self).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    /// Operation id. Its peer is who says it.
    pub op: OpId,
    /// In effect or not.
    pub on: bool,
    /// What it is about. Every slot once.
    pub about: Vec<About>,
    /// Statements about the same operations that this one replaces.
    pub answers: Vec<IdSpan>,
}

/// Takes an own [`Say`] back, or lets it count again. The latest one about a statement counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsay {
    /// Operation id.
    pub op: OpId,
    /// The statement, by the same author.
    pub say: OpId,
    /// `false` lets it count again.
    pub taken: bool,
}

impl Say {
    /// Checks everything that does not depend on the state of a replica.
    pub fn validate(&self) -> Result<(), TextError> {
        let own = IdSpan::new(self.op, 1);
        own.validate()?;
        validate_spans(own, &self.answers)?;
        let later = |s: &IdSpan| s.id.peer == self.op.peer && s.last().seq > self.op.seq;
        if self.answers.iter().any(later) {
            return Err(TextError::InvalidOp("a statement answers a later one"));
        }
        if self.about.is_empty() || self.about.iter().any(|a| a.ops.is_empty()) {
            return Err(TextError::InvalidOp("a statement about nothing"));
        }
        if !self.about.is_sorted_by(|a, b| a.slot < b.slot) {
            return Err(TextError::InvalidOp("a statement lists a slot twice"));
        }
        for about in &self.about {
            validate_spans(own, &about.ops)?;
            validate_spans(own, &about.chars)?;
            if about.ops.iter().any(later) {
                return Err(TextError::InvalidOp("a statement about a later operation"));
            }
        }
        Ok(())
    }

    /// Bytes held by its lists.
    pub fn heap_bytes(&self) -> usize {
        let spans = |spans: &[IdSpan]| core::mem::size_of_val(spans);
        let about = self.about.iter();
        let about = about.map(|a| size_of::<About>() + spans(&a.ops) + spans(&a.chars));
        spans(&self.answers) + about.sum::<usize>()
    }

    /// Whether it is about the operation `op` in `slot`, for the characters around `char` if given.
    fn covers(&self, slot: Slot, char: Option<OpId>) -> bool {
        let Some(char) = char else {
            return true;
        };
        let about = self.about.iter().find(|a| a.slot == slot);
        about.is_some_and(|a| a.chars.is_empty() || a.chars.iter().any(|c| c.contains(char)))
    }
}

impl Unsay {
    /// Checks everything that does not depend on the state of a replica.
    pub fn validate(&self) -> Result<(), TextError> {
        IdSpan::new(self.op, 1).validate()?;
        IdSpan::new(self.say, 1).validate()?;
        if self.say.peer != self.op.peer || self.say.seq >= self.op.seq {
            return Err(TextError::InvalidOp("only an own statement can be taken back"));
        }
        Ok(())
    }
}

/// What holds for an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stand {
    /// Nobody has said anything.
    #[default]
    Unsaid,
    /// Everybody whose statement stands says that it is in effect.
    On,
    /// Everybody whose statement stands says that it is not.
    Off,
    /// They disagree.
    Contested,
}

impl Stand {
    /// Whether the operation has an effect.
    #[inline]
    pub const fn is_on(self) -> bool {
        matches!(self, Self::Unsaid | Self::On)
    }

    /// Whether this is exactly what somebody wants who says `on`.
    #[inline]
    const fn is(self, on: bool) -> bool {
        match self {
            Self::Unsaid | Self::On => on,
            Self::Off => !on,
            Self::Contested => false,
        }
    }
}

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

    /// Whether nobody has said anything.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.said.is_empty()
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

    fn stand_of(&self, slot: Slot, says: &[IdKey], char: Option<OpId>) -> Stand {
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
        let part = self.parts_in(slot, IdSpan::new(op, 1)).next();
        part.map_or(Stand::Unsaid, |(_, says)| self.stand_of(slot, says, None))
    }

    /// The statements that stand about an entry of a list or a formatting of a text.
    pub fn standing(&self, slot: Slot, op: OpId) -> impl Iterator<Item = &Say> {
        let parts = self.parts_in(slot, IdSpan::new(op, 1));
        parts.flat_map(move |(_, says)| self.standing_of(slot, says, None))
    }

    /// What holds for every part of `chars`, which one operation with the statements `says` deletes.
    fn stands_on(&self, slot: Slot, says: &[IdKey], chars: IdSpan) -> Vec<(IdSpan, Stand)> {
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

/// What holds for the operations of one text. A text looks there whenever it applies a delete or a
/// formatting, so a statement counts also when it arrived first.
#[derive(Debug, Clone, Copy, Default)]
pub struct Effects<'a>(Option<(&'a Says, Slot)>);

impl<'a> Effects<'a> {
    /// The statements about the text in `slot`.
    #[inline]
    pub const fn new(says: &'a Says, slot: Slot) -> Self {
        Self(Some((says, slot)))
    }

    /// Whether a formatting is in effect.
    pub(crate) fn is_on(self, op: OpId) -> bool {
        self.0.is_none_or(|(says, slot)| says.stand(slot, op).is_on())
    }

    /// Calls `each` with every part of `ops` somebody has said something about, and with a function
    /// that lists the characters for which a delete in it has no effect.
    pub(crate) fn each_part(
        self,
        ops: IdSpan,
        mut each: impl FnMut(IdSpan, &dyn Fn(IdSpan) -> Vec<IdSpan>),
    ) {
        let Some((says, slot)) = self.0 else {
            return;
        };
        for (part, about) in says.parts_in(slot, ops) {
            each(part, &|chars| {
                let stands = says.stands_on(slot, about, chars).into_iter();
                let off = stands.filter(|(_, stand)| !stand.is_on());
                off.map(|(chars, _)| chars).collect()
            });
        }
    }

    /// Whether everything `about` in this text is exactly as somebody wants it who says `on`.
    /// `deleted` lists the characters some of the deletes name.
    pub(crate) fn holds(
        self,
        about: &About,
        on: bool,
        deleted: impl Fn(IdSpan) -> Vec<IdSpan>,
    ) -> bool {
        let Some((says, slot)) = self.0 else {
            return on;
        };
        let scope: IdSet = about.chars.iter().collect();
        about.ops.iter().all(|&ops| {
            let mut said = 0;
            let holds = says.parts_in(slot, ops).all(|(part, list)| {
                said += part.len;
                let chars = deleted(part);
                if chars.is_empty() {
                    return says.stand_of(slot, list, None).is(on);
                }
                let stands = chars.iter().flat_map(|&c| says.stands_on(slot, list, c));
                let mut stands =
                    stands.filter(|(c, _)| about.chars.is_empty() || scope.within(*c).next().is_some());
                stands.all(|(_, stand)| stand.is(on))
            });
            holds && (on || said == ops.len)
        })
    }
}
