//! Run storage of a [`super::TextSeq`]: document order, id lookup and Fugue placement.
//!
//! Runs live in a slab and never move, so an index stays valid while the document changes around
//! it. Document order is a directory of chunks with up to [`CHUNK_RUNS`] run indices each; the
//! directory caches the visible bytes per chunk, so both `byte offset -> run` and
//! `run -> byte offset` touch one number per chunk instead of one entry per run.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;

use super::{TextSide, id_add};
use crate::hlc::{OpId, PeerId};

const CHUNK_RUNS: usize = 64;

/// Slab index of a [`Run`].
pub(super) type RunIx = u32;

/// Peer-major id key: all ids of one peer are adjacent and ascend by sequence number.
pub(crate) type IdKey = (u64, u64);

#[inline]
pub(crate) const fn key(id: OpId) -> IdKey {
    (id.peer.0, id.seq)
}

#[inline]
const fn unkey(k: IdKey) -> OpId {
    OpId::new(PeerId(k.0), k.1)
}

/// What is known about the characters of a run. The order is the merge rule: a higher one wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RunBody {
    /// Their author deleted them before anyone saw them, and kept the text.
    Withheld,
    /// Their text is known.
    Text,
    /// The insert itself was refused; the ids remain because accepted operations point at them.
    Refused,
}

/// What decides whether a run is visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RunState {
    pub(super) body: RunBody,
    /// Number of effective deletes that cover the characters.
    pub(super) covers: u32,
}

impl RunState {
    /// Freshly inserted characters.
    pub(super) const fn new(body: RunBody) -> Self {
        Self { body, covers: 0 }
    }

    #[inline]
    pub(super) const fn visible(self) -> bool {
        matches!(self.body, RunBody::Text) && self.covers == 0
    }
}

/// Consecutive characters of one peer that are adjacent in the document: character `i + 1` is the
/// right child of character `i`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Run {
    pub(super) id: OpId,
    /// Fugue parent of the first character ([`OpId::ZERO`] = document root).
    pub(super) parent: OpId,
    pub(super) len: u32,
    /// Visible UTF-8 bytes (`0` unless [`RunState::visible`]).
    pub(super) bytes: u32,
    chunk: u32,
    pub(super) side: TextSide,
    pub(super) state: RunState,
}

impl Run {
    pub(super) fn new(
        id: OpId,
        parent: OpId,
        side: TextSide,
        len: u32,
        bytes: u32,
        state: RunState,
    ) -> Self {
        Self {
            id,
            parent,
            len,
            bytes,
            chunk: 0,
            side,
            state,
        }
    }

    #[inline]
    pub(super) fn last_id(&self) -> OpId {
        id_add(self.id, self.len - 1)
    }

    #[inline]
    pub(super) fn visible(&self) -> bool {
        self.state.visible()
    }
}

#[derive(Debug, Clone)]
struct Chunk {
    runs: [RunIx; CHUNK_RUNS],
    len: u32,
    /// Position of this chunk in the directory.
    pos: u32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct RunStore {
    pub(super) runs: Vec<Run>,
    free_runs: Vec<RunIx>,
    chunks: Vec<Chunk>,
    free_chunks: Vec<u32>,
    dir: Vec<u32>,
    dir_bytes: Vec<usize>,
    pub(super) by_id: BTreeMap<IdKey, RunIx>,
    /// `(parent, side, child)` for the first character of every run.
    pub(super) kids: BTreeSet<(IdKey, TextSide, OpId)>,
}

impl RunStore {
    #[inline]
    pub(super) fn run(&self, ix: RunIx) -> &Run {
        &self.runs[ix as usize]
    }

    #[inline]
    pub(super) fn run_count(&self) -> usize {
        self.by_id.len()
    }

    /// Upper bound of all run indices, for side tables indexed by [`RunIx`].
    #[inline]
    pub(super) fn slab_len(&self) -> usize {
        self.runs.len()
    }

    /// Finds the run holding `id` and the character offset inside it.
    pub(super) fn find(&self, id: OpId) -> Option<(RunIx, u32)> {
        let (&(peer, seq), &ix) = self.by_id.range(..=key(id)).next_back()?;
        if peer != id.peer.0 {
            return None;
        }
        let off = id.seq - seq;
        (off < u64::from(self.run(ix).len)).then_some((ix, off as u32))
    }

    /// Smallest known sequence number `>= id.seq` of `id.peer`.
    pub(super) fn next_known(&self, id: OpId) -> Option<u64> {
        let (&(peer, seq), _) = self.by_id.range(key(id)..).next()?;
        (peer == id.peer.0).then_some(seq)
    }

    fn slot(&self, ix: RunIx) -> (u32, usize) {
        let chunk = self.run(ix).chunk;
        let c = &self.chunks[chunk as usize];
        let at = c.runs[..c.len as usize]
            .iter()
            .position(|&r| r == ix)
            .unwrap_or(c.len as usize);
        (chunk, at)
    }

    pub(super) fn first(&self) -> Option<RunIx> {
        self.dir.first().map(|&c| self.chunks[c as usize].runs[0])
    }

    pub(super) fn last(&self) -> Option<RunIx> {
        self.dir.last().map(|&c| {
            let c = &self.chunks[c as usize];
            c.runs[c.len as usize - 1]
        })
    }

    pub(super) fn next(&self, ix: RunIx) -> Option<RunIx> {
        let (chunk, at) = self.slot(ix);
        let c = &self.chunks[chunk as usize];
        if at + 1 < c.len as usize {
            return Some(c.runs[at + 1]);
        }
        let next = *self.dir.get(c.pos as usize + 1)?;
        Some(self.chunks[next as usize].runs[0])
    }

    pub(super) fn prev(&self, ix: RunIx) -> Option<RunIx> {
        let (chunk, at) = self.slot(ix);
        let c = &self.chunks[chunk as usize];
        if at > 0 {
            return Some(c.runs[at - 1]);
        }
        let prev = *self.dir.get((c.pos as usize).checked_sub(1)?)?;
        let p = &self.chunks[prev as usize];
        Some(p.runs[p.len as usize - 1])
    }

    /// Run after `ix` in the document, or the first run when `ix` is `None`.
    #[inline]
    pub(super) fn after(&self, ix: Option<RunIx>) -> Option<RunIx> {
        match ix {
            Some(ix) => self.next(ix),
            None => self.first(),
        }
    }

    /// Iterates over all runs in document order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (RunIx, &Run)> + '_ {
        self.dir.iter().flat_map(move |&c| {
            let c = &self.chunks[c as usize];
            c.runs[..c.len as usize]
                .iter()
                .map(move |&ix| (ix, self.run(ix)))
        })
    }

    /// Visible byte offset at which run `ix` starts.
    pub(super) fn start_byte(&self, ix: RunIx) -> usize {
        let (chunk, at) = self.slot(ix);
        let c = &self.chunks[chunk as usize];
        let before: usize = self.dir_bytes[..c.pos as usize].iter().sum();
        before
            + c.runs[..at]
                .iter()
                .map(|&r| self.run(r).bytes as usize)
                .sum::<usize>()
    }

    /// Place of run `ix` in the document order: `(chunk, run in it)`.
    pub(super) fn rank(&self, ix: RunIx) -> (u32, u32) {
        let (chunk, at) = self.slot(ix);
        (self.chunks[chunk as usize].pos, at as u32)
    }

    /// Visible run with `start < offset <= start + bytes`, and its `start`. `None` at offset `0`.
    pub(super) fn run_ending_at_or_over(&self, offset: usize) -> Option<(RunIx, usize)> {
        if offset == 0 {
            return None;
        }
        let mut start = 0usize;
        for (pos, &bytes) in self.dir_bytes.iter().enumerate() {
            if start + bytes < offset {
                start += bytes;
                continue;
            }
            let c = &self.chunks[self.dir[pos] as usize];
            for &ix in &c.runs[..c.len as usize] {
                let bytes = self.run(ix).bytes as usize;
                if start + bytes >= offset {
                    return Some((ix, start));
                }
                start += bytes;
            }
        }
        None
    }

    fn add_bytes(&mut self, chunk: u32, delta: isize) {
        let pos = self.chunks[chunk as usize].pos as usize;
        self.dir_bytes[pos] = self.dir_bytes[pos].wrapping_add_signed(delta);
    }

    fn reindex_dir(&mut self, from: usize) {
        for pos in from..self.dir.len() {
            self.chunks[self.dir[pos] as usize].pos = pos as u32;
        }
    }

    fn new_chunk(&mut self, pos: usize) -> u32 {
        let chunk = Chunk {
            runs: [0; CHUNK_RUNS],
            len: 0,
            pos: pos as u32,
        };
        let c = if let Some(c) = self.free_chunks.pop() {
            self.chunks[c as usize] = chunk;
            c
        } else {
            self.chunks.push(chunk);
            (self.chunks.len() - 1) as u32
        };
        self.dir.insert(pos, c);
        self.dir_bytes.insert(pos, 0);
        self.reindex_dir(pos);
        c
    }

    fn split_chunk(&mut self, chunk: u32) {
        let half = CHUNK_RUNS / 2;
        let pos = self.chunks[chunk as usize].pos as usize;
        let right = self.new_chunk(pos + 1);
        let moved = self.chunks[chunk as usize].runs;
        let mut bytes = 0usize;
        for (to, &ix) in moved[half..].iter().enumerate() {
            self.chunks[right as usize].runs[to] = ix;
            self.runs[ix as usize].chunk = right;
            bytes += self.run(ix).bytes as usize;
        }
        self.chunks[right as usize].len = (CHUNK_RUNS - half) as u32;
        self.chunks[chunk as usize].len = half as u32;
        self.dir_bytes[pos] -= bytes;
        self.dir_bytes[pos + 1] += bytes;
    }

    /// Stores `run` directly after `prev` (`None` = document start) and indexes its id and parent.
    fn link(&mut self, prev: Option<RunIx>, mut run: Run) -> RunIx {
        let (mut chunk, mut at) = match prev {
            Some(prev) => {
                let (chunk, at) = self.slot(prev);
                (chunk, at + 1)
            }
            None if self.dir.is_empty() => (self.new_chunk(0), 0),
            None => (self.dir[0], 0),
        };
        if self.chunks[chunk as usize].len as usize == CHUNK_RUNS {
            self.split_chunk(chunk);
            let len = self.chunks[chunk as usize].len as usize;
            if at > len {
                at -= len;
                chunk = self.dir[self.chunks[chunk as usize].pos as usize + 1];
            }
        }
        run.chunk = chunk;
        self.kids.insert((key(run.parent), run.side, run.id));
        let ix = if let Some(ix) = self.free_runs.pop() {
            self.runs[ix as usize] = run;
            ix
        } else {
            self.runs.push(run);
            (self.runs.len() - 1) as RunIx
        };
        self.by_id.insert(key(run.id), ix);
        let c = &mut self.chunks[chunk as usize];
        let len = c.len as usize;
        c.runs.copy_within(at..len, at + 1);
        c.runs[at] = ix;
        c.len += 1;
        self.add_bytes(chunk, run.bytes as isize);
        ix
    }

    fn unlink(&mut self, ix: RunIx) {
        let run = *self.run(ix);
        let (chunk, at) = self.slot(ix);
        self.add_bytes(chunk, -(run.bytes as isize));
        self.kids.remove(&(key(run.parent), run.side, run.id));
        self.by_id.remove(&key(run.id));
        self.free_runs.push(ix);
        let c = &mut self.chunks[chunk as usize];
        let len = c.len as usize;
        c.runs.copy_within(at + 1..len, at);
        c.len -= 1;
        if c.len == 0 {
            let pos = c.pos as usize;
            self.dir.remove(pos);
            self.dir_bytes.remove(pos);
            self.free_chunks.push(chunk);
            self.reindex_dir(pos);
        }
    }

    /// Splits run `ix` before character `at` (`0 < at < len`), of which `bytes_before` visible
    /// bytes stay in `ix`. Returns the right part.
    pub(super) fn split(&mut self, ix: RunIx, at: u32, bytes_before: u32) -> RunIx {
        let left = *self.run(ix);
        debug_assert!(at > 0 && at < left.len);
        let right = Run::new(
            id_add(left.id, at),
            id_add(left.id, at - 1),
            TextSide::Right,
            left.len - at,
            left.bytes - bytes_before,
            left.state,
        );
        self.runs[ix as usize].len = at;
        self.set_bytes(ix, bytes_before);
        self.link(Some(ix), right)
    }

    fn set_bytes(&mut self, ix: RunIx, bytes: u32) {
        let run = &mut self.runs[ix as usize];
        let (chunk, old) = (run.chunk, run.bytes);
        run.bytes = bytes;
        self.add_bytes(chunk, bytes as isize - old as isize);
    }

    /// Appends `len` characters (`bytes` visible bytes) to run `ix`.
    #[inline]
    pub(super) fn extend(&mut self, ix: RunIx, len: u32, bytes: u32) {
        let run = &mut self.runs[ix as usize];
        run.len += len;
        let bytes = run.bytes + bytes;
        self.set_bytes(ix, bytes);
    }

    /// Changes what is known about run `ix`, which then takes `bytes` visible bytes.
    pub(super) fn set_state(&mut self, ix: RunIx, state: RunState, bytes: u32) {
        self.runs[ix as usize].state = state;
        self.set_bytes(ix, bytes);
    }

    /// Joins `ix` with its successor when both are one run by definition.
    pub(super) fn try_merge(&mut self, ix: RunIx) -> bool {
        let Some(next) = self.next(ix) else {
            return false;
        };
        let (a, b) = (*self.run(ix), *self.run(next));
        let joins = a.id.peer == b.id.peer
            && a.id.seq + u64::from(a.len) == b.id.seq
            && b.parent == a.last_id()
            && b.side == TextSide::Right
            && a.state == b.state
            && a.len.checked_add(b.len).is_some()
            && a.bytes.checked_add(b.bytes).is_some();
        if joins {
            self.unlink(next);
            self.extend(ix, b.len, b.bytes);
        }
        joins
    }

    /// Joins run `ix` with both neighbours where possible.
    pub(super) fn merge_around(&mut self, ix: RunIx) {
        self.try_merge(ix);
        if let Some(prev) = self.prev(ix) {
            self.try_merge(prev);
        }
    }

    /// `true` when a run starts as right child of `id`.
    pub(super) fn has_right_run(&self, id: OpId) -> bool {
        self.next_kid(id, TextSide::Right, None).is_some()
    }

    /// Last character in `id..id + len` that another run hangs below.
    pub(super) fn last_parent_in(&self, id: OpId, len: u32) -> Option<u64> {
        let last = key(id_add(id, len - 1));
        self.kids
            .range((key(id), TextSide::Left, OpId::ZERO)..)
            .take_while(|(parent, _, _)| *parent <= last)
            .last()
            .map(|&((_, seq), _, _)| seq)
    }

    /// Smallest child of `(parent, side)` that sorts after `after` (`None` = the first child).
    fn next_kid(&self, parent: OpId, side: TextSide, after: Option<OpId>) -> Option<RunIx> {
        let k = key(parent);
        let from = match after {
            Some(id) => Bound::Excluded((k, side, id)),
            None => Bound::Included((k, side, OpId::ZERO)),
        };
        let &(p, s, child) = self.kids.range((from, Bound::Unbounded)).next()?;
        (p == k && s == side).then(|| self.by_id[&key(child)])
    }

    /// First run of the subtree rooted at the first character of `ix`.
    fn leftmost(&self, mut ix: RunIx) -> RunIx {
        while let Some(left) = self.next_kid(self.run(ix).id, TextSide::Left, None) {
            ix = left;
        }
        ix
    }

    /// Last run of the subtree rooted at the first character of `ix`.
    ///
    /// A run that starts as right child of a character *inside* another run always sorts after the
    /// rest of that run (otherwise it would sit between two characters and split it), so the first
    /// such character decides.
    fn rightmost(&self, mut ix: RunIx) -> RunIx {
        loop {
            let run = self.run(ix);
            let (from, to) = (key(run.id), key(run.last_id()));
            let parent = self
                .kids
                .range((from, TextSide::Right, OpId::ZERO)..)
                .take_while(|(p, _, _)| *p <= to)
                .find(|(_, side, _)| *side == TextSide::Right)
                .map(|&(p, _, _)| p);
            let Some(parent) = parent else {
                return ix;
            };
            let last = self
                .kids
                .range(
                    (parent, TextSide::Right, OpId::ZERO)
                        ..(parent, TextSide::Right, unkey((u64::MAX, u64::MAX))),
                )
                .next_back();
            match last {
                Some(&(_, _, child)) => ix = self.by_id[&key(child)],
                None => return ix,
            }
        }
    }

    /// Links `run` at the place the Fugue tree gives it. The parent must be the root, the last
    /// character of a run (right child) or the first character of a run (left child).
    pub(super) fn place(&mut self, run: Run) -> RunIx {
        let prev = if let Some(sibling) = self.next_kid(run.parent, run.side, Some(run.id)) {
            self.prev(self.leftmost(sibling))
        } else if run.parent == OpId::ZERO {
            self.last()
        } else {
            let parent = self.by_id_run(run.parent);
            match run.side {
                TextSide::Left => self.prev(parent),
                TextSide::Right => {
                    let greatest = self
                        .kids
                        .range(
                            (key(run.parent), TextSide::Right, OpId::ZERO)
                                ..(key(run.parent), TextSide::Right, run.id),
                        )
                        .next_back()
                        .map(|&(_, _, child)| self.by_id[&key(child)]);
                    Some(greatest.map_or(parent, |g| self.rightmost(g)))
                }
            }
        };
        self.link(prev, run)
    }

    fn by_id_run(&self, id: OpId) -> RunIx {
        self.find(id).map_or(0, |(ix, _)| ix)
    }

    /// Removes run `ix`, which nothing hangs below, as if it had never been there.
    pub(super) fn remove(&mut self, ix: RunIx) {
        let prev = self.prev(ix);
        self.unlink(ix);
        if let Some(prev) = prev {
            self.try_merge(prev);
        }
    }

    pub(super) fn check(&self) {
        let mut seen = 0usize;
        for (pos, &c) in self.dir.iter().enumerate() {
            let chunk = &self.chunks[c as usize];
            assert_eq!(chunk.pos as usize, pos, "directory position");
            assert!(chunk.len > 0, "empty chunk in directory");
            let mut bytes = 0usize;
            for &ix in &chunk.runs[..chunk.len as usize] {
                let run = self.run(ix);
                assert_eq!(run.chunk, c, "chunk back reference");
                assert!(run.len > 0 && (run.visible() || run.bytes == 0));
                assert_eq!(self.by_id.get(&key(run.id)), Some(&ix), "id index");
                assert!(self.kids.contains(&(key(run.parent), run.side, run.id)));
                assert!(run.parent == OpId::ZERO || self.find(run.parent).is_some());
                bytes += run.bytes as usize;
                seen += 1;
            }
            assert_eq!(bytes, self.dir_bytes[pos], "cached chunk bytes");
        }
        assert_eq!(seen, self.by_id.len());
        assert_eq!(seen, self.kids.len());
        assert_eq!(seen + self.free_runs.len(), self.runs.len());
    }
}
