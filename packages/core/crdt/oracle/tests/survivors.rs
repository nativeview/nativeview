//! The same random edits in `TextSeq` and in `loro`: every character that survives in one survives
//! exactly once in the other.
//!
//! Both may order concurrent text differently, so edits are addressed by character, not by offset,
//! and every inserted character is unique.

use std::collections::BTreeSet;

use loro::{ExportMode, LoroDoc};
use nativeview_crdt::text::{TextOp, TextSeq};
use nativeview_crdt::{OpId, PeerId, VersionVector};

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as usize) % bound.max(1)
    }
}

struct Peer {
    ours: TextSeq,
    seq: u64,
    seen: VersionVector,
    theirs: LoroDoc,
}

impl Peer {
    fn new(id: u64) -> Self {
        let theirs = LoroDoc::new();
        theirs.set_peer_id(id).expect("peer id");
        Self {
            ours: TextSeq::new(),
            seq: 1,
            seen: VersionVector::new(),
            theirs,
        }
    }

    fn id(&mut self, id: u64, n: usize) -> OpId {
        let op = OpId::new(PeerId(id), self.seq);
        self.seq += n as u64;
        self.seen.set_max(op.peer, self.seq - 1);
        op
    }

    /// Offset behind `after` in `loro`'s text, in characters.
    fn loro_index(&self, after: Option<char>) -> usize {
        after.map_or(0, |c| {
            let text = self.theirs.get_text("t").to_string();
            text.chars().position(|x| x == c).expect("same survivors") + 1
        })
    }

    fn insert(&mut self, me: u64, rng: &mut Rng, text: &str) {
        let ours = self.ours.as_str();
        let at = rng.below(ours.chars().count() + 1);
        let byte = ours.char_indices().nth(at).map_or(ours.len(), |(i, _)| i);
        let after = ours[..byte].chars().next_back();
        let index = self.loro_index(after);
        let id = self.id(me, text.chars().count());
        self.ours.insert(byte, text, id).expect("insert");
        self.theirs
            .get_text("t")
            .insert(index, text)
            .expect("insert");
        self.theirs.commit();
    }

    fn delete(&mut self, me: u64, rng: &mut Rng) {
        let bounds: Vec<usize> = self
            .ours
            .as_str()
            .char_indices()
            .map(|(i, _)| i)
            .chain([self.ours.len()])
            .collect();
        let (a, b) = (rng.below(bounds.len()), rng.below(bounds.len()));
        let (a, b) = (a.min(b), a.max(b).min(a.min(b) + 12));
        if a == b {
            return;
        }
        let id = self.id(me, 1);
        let range = bounds[a]..bounds[b];
        let removed = self.ours.as_str()[range.clone()].to_owned();
        self.ours.delete(range, id).expect("delete");
        for c in removed.chars() {
            let index = self.loro_index(Some(c)) - 1;
            self.theirs.get_text("t").delete(index, 1).expect("delete");
        }
        self.theirs.commit();
    }
}

fn pull(peers: &mut [Peer], from: usize, to: usize) {
    if from == to {
        return;
    }
    let delta: Vec<TextOp> = peers[from].ours.full_delta_since(&peers[to].seen);
    let seen = peers[from].seen.clone();
    let updates = peers[from]
        .theirs
        .export(ExportMode::updates(&peers[to].theirs.oplog_vv()))
        .expect("export");
    let peer = &mut peers[to];
    for op in &delta {
        peer.ours.apply(op, &mut Vec::new()).expect("apply");
    }
    peer.seen.merge(&seen);
    peer.theirs.import(&updates).expect("import");
    peer.assert_same_survivors();
}

impl Peer {
    fn assert_same_survivors(&self) {
        let ours: Vec<char> = self.ours.as_str().chars().collect();
        let theirs: Vec<char> = self.theirs.get_text("t").to_string().chars().collect();
        let (a, b): (BTreeSet<_>, BTreeSet<_>) = (
            ours.iter().copied().collect(),
            theirs.iter().copied().collect(),
        );
        assert_eq!(a.len(), ours.len(), "duplicated here");
        assert_eq!(b.len(), theirs.len(), "duplicated in loro");
        assert_eq!(a, b);
    }
}

fn run(seed: u64) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let count = 2 + rng.below(4);
    let mut peers: Vec<Peer> = (1..=count as u64).map(Peer::new).collect();
    // Two, three, and four byte characters, never the same one twice.
    let mut fresh = (0x0100u32..0x0300)
        .chain(0x4E00..0x9000)
        .chain(0x1_F300..0x1_F5FF)
        .filter_map(char::from_u32);
    for _ in 0..80 {
        let who = rng.below(count);
        let me = who as u64 + 1;
        if rng.below(3) > 0 {
            let len = 1 + rng.below(6);
            let text: String = fresh.by_ref().take(len).collect();
            peers[who].insert(me, &mut rng, &text);
        } else {
            peers[who].delete(me, &mut rng);
        }
        if rng.below(4) == 0 {
            let (from, to) = (rng.below(count), rng.below(count));
            pull(&mut peers, from, to);
        }
    }
    for _ in 0..2 {
        for from in 0..count {
            for to in 0..count {
                pull(&mut peers, from, to);
            }
        }
    }
    let text = peers[0].ours.as_str().to_owned();
    assert!(peers.iter().all(|p| p.ours.as_str() == text));
}

#[test]
fn survivors_are_the_same_as_in_loro() {
    let seeds = match std::env::var("NV_TEXT_SEED") {
        Ok(seed) => {
            let seed: u64 = seed.parse().expect("NV_TEXT_SEED must be a number");
            seed..seed + 1
        }
        Err(_) => 1..301,
    };
    for seed in seeds {
        if std::panic::catch_unwind(|| run(seed)).is_err() {
            panic!("replay with NV_TEXT_SEED={seed}");
        }
    }
}
