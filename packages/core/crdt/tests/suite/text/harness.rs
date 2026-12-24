//! Random multi-peer editing histories over [`TextSeq`], replayable from one seed.

use std::collections::{BTreeMap, BTreeSet};

use nativeview_crdt::text::{
    IdSpan, MarkExpand, MarkKind, TextBody, TextChange, TextHistory, TextMarkSpan, TextOp, TextSeq,
    TextUndo,
};
use nativeview_crdt::{CrdtValue, HlcClock, OpId, PeerId, SeqRanges, VersionVector};

pub const BOLD: MarkKind = MarkKind::new(1, MarkExpand::After);
pub const LINK: MarkKind = MarkKind::new(2, MarkExpand::None);
pub const COLOR: MarkKind = MarkKind::new(3, MarkExpand::Both);

/// ASCII, precomposed and combining accents, a ZWJ family, a flag, RTL with a mark, CJK, newline.
const PIECES: &[&str] = &[
    "a",
    "b",
    "hello ",
    "ß",
    "e\u{301}",
    "👩‍👩‍👧",
    "🇩🇪",
    "שָׁלוֹם",
    "مرحبا",
    "字",
    "\n",
    "x",
    "🙂",
    "the end",
];

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as usize) % bound.max(1)
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// Prints the seed when the test using it panics.
struct SeedGuard(u64);

impl Drop for SeedGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("replay with NV_TEXT_SEED={}", self.0);
        }
    }
}

/// Runs `test` for `count` seeds, or for `NV_TEXT_SEED`: one seed or a range such as `1000-1999`.
pub fn for_seeds(count: u64, test: impl Fn(u64)) {
    let seeds = std::env::var("NV_TEXT_SEED").unwrap_or_else(|_| format!("1-{count}"));
    let (first, last) = seeds.split_once('-').unwrap_or((&seeds, &seeds));
    let number = |s: &str| {
        s.parse::<u64>()
            .expect("NV_TEXT_SEED is a number or a range")
    };
    let seeds = number(first)..=number(last);
    for seed in seeds {
        let _guard = SeedGuard(seed);
        test(seed);
    }
}

/// Applies `changes` to `text` and returns the result; inserted bytes are taken from `after`.
pub fn replay_changes(before: &str, after: &str, changes: &[TextChange]) -> usize {
    let mut len = before.len();
    for change in changes {
        match *change {
            TextChange::Splice {
                at,
                removed,
                inserted,
            } => {
                assert!(at + removed <= len, "splice outside the text");
                len = len - removed + inserted;
            }
            TextChange::Format { start, end } => assert!(start < end && end <= len),
        }
    }
    assert_eq!(len, after.len(), "splices do not add up to the new length");
    len
}

pub struct Peer {
    pub id: PeerId,
    pub seq: u64,
    pub clock: HlcClock,
    pub text: TextSeq,
    pub history: TextHistory,
    /// Text and formatting after every recorded edit.
    pub states: Vec<(String, Vec<TextMarkSpan>)>,
    /// What reverts each recorded edit.
    pub edits: Vec<TextUndo>,
    pub seen: BTreeMap<PeerId, SeqRanges>,
    /// Number of operations of the shared log this peer has not received yet, by index.
    pub missing: Vec<usize>,
}

impl Peer {
    pub fn new(id: u64) -> Self {
        Self {
            id: PeerId(id),
            seq: 1,
            clock: HlcClock::new(PeerId(id)),
            text: TextSeq::new(),
            history: TextHistory::new(),
            states: vec![(String::new(), Vec::new())],
            edits: Vec::new(),
            seen: BTreeMap::new(),
            missing: Vec::new(),
        }
    }

    pub fn next_id(&self) -> OpId {
        OpId::new(self.id, self.seq)
    }

    fn observe(&mut self, ids: IdSpan) {
        self.seen
            .entry(ids.id.peer)
            .or_default()
            .insert(ids.id.seq, ids.id.seq + u64::from(ids.len));
    }

    /// Contiguous prefix of every author's operations.
    pub fn version(&self) -> VersionVector {
        let mut vv = VersionVector::new();
        for (&peer, seen) in &self.seen {
            if let Some((1, end)) = seen.iter().next() {
                vv.set_max(peer, end - 1);
            }
        }
        vv
    }

    pub fn receive(&mut self, op: &TextOp) {
        if let TextOp::Mark { timestamp, .. } = op {
            self.clock.receive(0, *timestamp);
        }
        let before = self.text.as_str().to_owned();
        let mut changes = Vec::new();
        self.text.apply(op, &mut changes).expect("apply");
        replay_changes(&before, self.text.as_str(), &changes);
        self.observe(op.op_ids());
    }

    pub fn look(&self) -> (String, Vec<TextMarkSpan>) {
        (self.text.as_str().to_owned(), self.text.mark_spans())
    }

    fn record(&mut self, undo: TextUndo) {
        self.edits.push(undo.clone());
        self.history.record((), undo, false);
        self.states.push(self.look());
    }

    fn committed(&mut self, op: TextOp, log: &mut Vec<TextOp>) {
        let ids = op.op_ids();
        assert_eq!(ids.id, self.next_id(), "operation ids are consecutive");
        self.seq += u64::from(ids.len);
        self.observe(ids);
        log.push(op);
    }

    pub fn insert(&mut self, at: usize, text: &str, log: &mut Vec<TextOp>) {
        let insert = self.text.insert(at, text, self.next_id()).expect("insert");
        self.record(insert.undo());
        self.committed(insert.into_op(text), log);
    }

    pub fn delete(&mut self, range: core::ops::Range<usize>, log: &mut Vec<TextOp>) {
        let expected = self.text.as_str()[range.clone()].to_owned();
        let delete = self.text.delete(range, self.next_id()).expect("delete");
        let removed: Option<String> = match &delete.undo {
            TextUndo::Restore(texts) => Some(texts.iter().map(|t| t.text.as_str()).collect()),
            _ => None,
        };
        assert_eq!(removed, Some(expected));
        self.record(delete.undo);
        self.committed(delete.op, log);
    }

    pub fn mark(
        &mut self,
        range: core::ops::Range<usize>,
        kind: MarkKind,
        value: Option<CrdtValue>,
        log: &mut Vec<TextOp>,
    ) {
        let timestamp = self.clock.tick(0);
        let edit = self
            .text
            .mark(range, kind, value, self.next_id(), timestamp)
            .expect("mark");
        self.record(edit.undo);
        self.committed(edit.op, log);
    }

    pub fn undo(&mut self, redo: bool, log: &mut Vec<TextOp>) -> bool {
        let timestamp = self.clock.tick(0);
        let mut ops = Vec::new();
        let (text, mut next) = (&mut self.text, OpId::new(self.id, self.seq));
        let revert = |_: &(), undo: &_| {
            let before = text.as_str().to_owned();
            let mut changes = Vec::new();
            let steps = text.revert(undo, next, timestamp, &mut changes)?;
            replay_changes(&before, text.as_str(), &changes);
            for step in &steps {
                next = OpId::new(next.peer, next.seq + u64::from(step.op.op_ids().len));
                ops.push(step.op.clone());
            }
            Ok::<_, nativeview_crdt::text::TextError>(steps)
        };
        let acted = if redo {
            self.history.redo(revert)
        } else {
            self.history.undo(revert)
        }
        .expect("revert");
        for op in ops {
            self.committed(op, log);
        }
        acted
    }

    pub fn boundary(&self, rng: &mut Rng) -> usize {
        let mut at = rng.below(self.text.len() + 1);
        while !self.text.as_str().is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    pub fn range(&self, rng: &mut Rng) -> Option<core::ops::Range<usize>> {
        let (a, b) = (self.boundary(rng), self.boundary(rng));
        (a != b).then(|| a.min(b)..a.max(b))
    }
}

/// Several peers, the operations they produced, and what has been delivered to whom.
pub struct World {
    pub rng: Rng,
    pub peers: Vec<Peer>,
    pub log: Vec<TextOp>,
    pub undo: bool,
}

impl World {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let count = 2 + rng.below(4);
        Self {
            rng,
            peers: (1..=count as u64).map(Peer::new).collect(),
            log: Vec::new(),
            undo: true,
        }
    }

    pub fn step(&mut self) {
        let who = self.rng.below(self.peers.len());
        let from = self.log.len();
        let (rng, log) = (&mut self.rng, &mut self.log);
        let peer = &mut self.peers[who];
        match rng.below(20) {
            0..=7 => {
                // Type a few pieces forwards, or backwards (every piece in front of the last).
                let mut at = peer.boundary(rng);
                let backwards = rng.below(3) == 0;
                for _ in 0..=rng.below(4) {
                    let piece = PIECES[rng.below(PIECES.len())];
                    peer.insert(at, piece, log);
                    if !backwards {
                        at += piece.len();
                    }
                }
            }
            8..=11 => {
                if let Some(range) = peer.range(rng) {
                    peer.delete(range, log);
                }
            }
            12 | 13 => {
                // Key repeat: one operation per character, in either direction.
                let mut at = peer.boundary(rng);
                let backwards = rng.below(2) == 0;
                for _ in 0..=rng.below(5) {
                    let text = peer.text.as_str();
                    let char_len = if backwards {
                        text[..at].chars().next_back()
                    } else {
                        text[at..].chars().next()
                    }
                    .map(char::len_utf8);
                    let Some(len) = char_len else {
                        break;
                    };
                    if backwards {
                        at -= len;
                    }
                    peer.delete(at..at + len, log);
                }
            }
            14..=16 => {
                if let Some(range) = peer.range(rng) {
                    let kind = [BOLD, LINK, COLOR][rng.below(3)];
                    let value = (rng.below(4) > 0).then(|| CrdtValue::U32(rng.below(3) as u32));
                    peer.mark(range, kind, value, log);
                }
            }
            _ if self.undo => {
                peer.undo(rng.below(3) == 0, log);
            }
            _ => {}
        }
        let new = from..self.log.len();
        for (ix, peer) in self.peers.iter_mut().enumerate() {
            if ix != who {
                peer.missing.extend(new.clone());
            }
        }
    }

    /// Delivers a random part of what `who` is missing, out of order and partly twice.
    pub fn deliver_some(&mut self, who: usize) {
        let peer = &mut self.peers[who];
        self.rng.shuffle(&mut peer.missing);
        let count = self.rng.below(peer.missing.len() + 1);
        for ix in peer.missing.split_off(peer.missing.len() - count) {
            for _ in 0..=usize::from(self.rng.below(5) == 0) {
                peer.receive(&self.log[ix]);
            }
        }
        if !self.log.is_empty() && self.rng.below(3) == 0 {
            let old = self.rng.below(self.log.len());
            if !peer.missing.contains(&old) {
                peer.receive(&self.log[old]);
            }
        }
        peer.text.check_invariants();
    }

    /// Catches `to` up from `from`'s state instead of from single operations.
    pub fn deliver_delta(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let mut delta = self.peers[from].text.delta_since(&self.peers[to].version());
        self.rng.shuffle(&mut delta);
        let peer = &mut self.peers[to];
        for op in &delta {
            peer.receive(op);
        }
        peer.text.check_invariants();
        let seen = &peer.seen;
        peer.missing.retain(|&ix| {
            let ids = self.log[ix].op_ids();
            !(0..ids.len).all(|i| {
                seen.get(&ids.id.peer)
                    .is_some_and(|s| s.contains(ids.id.seq + u64::from(i)))
            })
        });
    }

    pub fn run(&mut self, steps: usize) {
        for _ in 0..steps {
            self.step();
            if self.rng.below(3) == 0 {
                let who = self.rng.below(self.peers.len());
                self.deliver_some(who);
            }
            if self.rng.below(8) == 0 {
                let (a, b) = (
                    self.rng.below(self.peers.len()),
                    self.rng.below(self.peers.len()),
                );
                self.deliver_delta(a, b);
            }
        }
    }

    pub fn deliver_all(&mut self) {
        for who in 0..self.peers.len() {
            while !self.peers[who].missing.is_empty() {
                self.deliver_some(who);
            }
        }
    }

    /// Characters that were inserted and never deleted, straight from the operations.
    pub fn survivors(&self) -> BTreeMap<OpId, char> {
        let mut alive = BTreeMap::new();
        let mut dead = BTreeSet::new();
        let ids = |span: &IdSpan| {
            let IdSpan { id, len } = *span;
            (0..u64::from(len)).map(move |i| OpId::new(id.peer, id.seq + i))
        };
        for op in &self.log {
            match op {
                TextOp::Insert {
                    body: TextBody::Text(text),
                    ..
                } => alive.extend(ids(&op.op_ids()).zip(text.chars())),
                TextOp::Delete { spans, .. } => dead.extend(spans.iter().flat_map(ids)),
                _ => {}
            }
        }
        alive.retain(|id, _| !dead.contains(id));
        alive
    }

    pub fn assert_converged(&self) {
        let first = &self.peers[0].text;
        let survivors = self.survivors();
        for peer in &self.peers {
            let text = &peer.text;
            text.check_invariants();
            assert_eq!(text.waiting_ops(), 0);
            assert_eq!(text.as_str(), first.as_str());
            assert_eq!(text, first);
            let chars: BTreeMap<OpId, char> = text
                .visible_spans()
                .flat_map(|s| {
                    (0..u64::from(s.len)).map(move |i| OpId::new(s.id.peer, s.id.seq + i))
                })
                .zip(text.as_str().chars())
                .collect();
            assert_eq!(text.as_str().chars().count(), survivors.len());
            assert_eq!(chars, survivors, "every surviving character exactly once");
        }
    }
}
