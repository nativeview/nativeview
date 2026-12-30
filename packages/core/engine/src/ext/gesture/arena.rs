//! [`PointerArena`] (one pointer's arena and its recognizers) and [`GestureArenas`] (the
//! fixed-capacity table of them, the long-press deadlines and the click counter).

use nativeview_abi::{NodeId, TimestampUs};
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};

use super::{ArenaMember, CoreRecognizer, Deadline, MemberState, PanAxes, PinchTransformRecognizer};
use crate::ext::frame::TickDemand;
use crate::tracker::{PointerKey, MAX_ACTIVE_POINTERS};

#[inline]
const fn to_ms(ts: TimestampUs) -> u64 {
    ts.0 / 1_000
}

/// Members per arena: one per [`CoreRecognizer`] kind.
pub const MAX_ARENA_MEMBERS: usize = 4;

/// What one arena step decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[must_use]
pub struct ArenaDecision {
    /// The member that won on this step.
    pub won: Option<ArenaMember>,
    /// The tap was rejected on this step: the press must not click (drop `:active`).
    pub tap_rejected: bool,
}

/// One active pointer's arena (see the module docs for the rules).
#[derive(Debug, Clone, Copy, Default)]
pub struct PointerArena {
    key: PointerKey,
    members: [ArenaMember; MAX_ARENA_MEMBERS],
    /// Each member's hit-chain index (innermost first).
    ranks: [u16; MAX_ARENA_MEMBERS],
    len: u8,
    open: bool,
    winner: Option<u8>,
    down: [f32; 2],
    last: [f32; 2],
    last_ts: TimestampUs,
    slop: f32,
    pan: PanAxes,
    /// The drag keeps both axes after the slop (a two-axis scroller); otherwise it locks to the
    /// dominant axis of the slop decision.
    free_pan: bool,
    beyond_slop: bool,
    received_move: bool,
    claim_after_down: bool,
    long_press: Deadline,
    velocity: [VelocityTracker; 2],
}

impl PointerArena {
    fn new(key: PointerKey, at: [f32; 2], ts: TimestampUs, slop: f32, pan: PanAxes) -> Self {
        let mut velocity = [VelocityTracker::new(VelocityTrackerConfig::DRAG); 2];
        let ts_ms = to_ms(ts);
        for v in &mut velocity {
            v.start(ts_ms);
        }
        Self {
            key,
            open: true,
            down: at,
            last: at,
            last_ts: ts,
            slop: slop.max(0.0),
            pan,
            velocity,
            ..Self::default()
        }
    }

    /// Returns the pointer key that owns this arena.
    #[inline]
    pub const fn key(&self) -> PointerKey {
        self.key
    }

    /// Returns the active slice of competing [`ArenaMember`]s.
    #[inline]
    pub fn members(&self) -> &[ArenaMember] {
        &self.members[..self.len as usize]
    }

    /// The winner, once resolved.
    #[inline]
    pub fn winner(&self) -> Option<ArenaMember> {
        self.winner.map(|i| self.members[i as usize])
    }

    /// A [`CoreRecognizer::takes_over`] member won: the app no longer sees this pointer.
    #[inline]
    pub fn taken_over(&self) -> bool {
        self.winner().is_some_and(|m| m.kind.takes_over())
    }

    /// The scroll drag won: this pointer's moves scroll.
    #[inline]
    pub fn scrolling(&self) -> bool {
        self.winner().is_some_and(|m| m.kind == CoreRecognizer::ScrollDrag)
    }

    /// The pointer position at the previous sample.
    #[inline]
    pub const fn last(&self) -> [f32; 2] {
        self.last
    }

    /// The down position.
    #[inline]
    pub const fn down(&self) -> [f32; 2] {
        self.down
    }

    /// The travel (logical px) before the contact stops being a tap.
    #[inline]
    pub const fn slop(&self) -> f32 {
        self.slop
    }

    /// The pan axes the contact's effective `touch-action` allows.
    #[inline]
    pub const fn pan(&self) -> PanAxes {
        self.pan
    }

    /// Release velocity of the contact in logical px/s at `ts_ms` (finger direction).
    #[inline]
    pub fn velocity_at(&self, ts_ms: u64) -> (f32, f32) {
        (self.velocity[0].velocity_at(ts_ms), self.velocity[1].velocity_at(ts_ms))
    }

    /// Adds a member keeping innermost-first order: `rank` is the member node's index in the hit
    /// chain (`0` = the hit). Ignored once closed or full, or for a kind already present.
    pub fn add(&mut self, kind: CoreRecognizer, node: NodeId, rank: usize) {
        let n = self.len as usize;
        if !self.open || n == MAX_ARENA_MEMBERS || self.members().iter().any(|m| m.kind == kind) {
            return;
        }
        let rank = u16::try_from(rank).unwrap_or(u16::MAX);
        let at = self.ranks[..n].iter().position(|&r| r > rank).unwrap_or(n);
        self.members.copy_within(at..n, at + 1);
        self.ranks.copy_within(at..n, at + 1);
        self.members[at] = ArenaMember { kind, node, state: MemberState::Pending };
        self.ranks[at] = rank;
        self.len += 1;
    }

    /// Keeps both pan axes after the slop (the innermost scroller pans in two dimensions).
    #[inline]
    pub fn allow_free_pan(&mut self) {
        self.free_pan = true;
    }

    /// Starts the ContextMenu member's long-press countdown (armed on the next frame).
    #[inline]
    pub fn start_long_press(&mut self, delay_ms: u32) {
        self.long_press = Deadline::after(delay_ms);
    }

    /// Capture requested while dispatching the initial press is compatible with a menu.
    /// After a move or the first frame, a new claim competes with the pending hold.
    pub fn note_capture_request(&mut self) {
        self.claim_after_down = self.received_move || matches!(self.long_press, Deadline::At { .. });
    }

    /// Last event-clock sample of a hold that needs its app claim settled before the timer.
    pub fn pending_hold_claim(&self) -> Option<([f32; 2], TimestampUs)> {
        (self.claim_after_down && self.long_press.is_pending()).then_some((self.last, self.last_ts))
    }

    /// Closes the arena after the down: a sole non-takeover member wins immediately.
    pub fn close(&mut self) -> ArenaDecision {
        let mut d = ArenaDecision::default();
        self.open = false;
        if self.winner.is_none()
            && let Some(i) = self.sole_live()
        {
            self.win(i, &mut d);
        }
        d
    }

    /// One move to `at` (event clock `ts`). Past the slop, the tap and the long press reject
    /// and the scroll drag asks `can_scroll(dx, dy)` (the *scroll* delta: opposite to the finger,
    /// restricted to the allowed dominant axis) once.
    pub fn on_move(&mut self, at: [f32; 2], ts: TimestampUs, can_scroll: impl FnOnce(f32, f32) -> bool) -> ArenaDecision {
        let mut d = ArenaDecision::default();
        let ts_ms = to_ms(ts);
        self.velocity[0].record_at(at[0] - self.last[0], ts_ms);
        self.velocity[1].record_at(at[1] - self.last[1], ts_ms);
        self.last = at;
        self.last_ts = ts;
        self.received_move = true;
        let (dx, dy) = (at[0] - self.down[0], at[1] - self.down[1]);
        if self.beyond_slop || dx * dx + dy * dy <= self.slop * self.slop {
            return d;
        }
        self.beyond_slop = true;
        self.long_press = Deadline::None;
        // The scroll decides first so a default win never pre-empts it; then the long press, then
        // the tap (a tap that won by default still stops being a tap).
        if let Some(i) = self.pending(CoreRecognizer::ScrollDrag) {
            let horizontal = dx.abs() > dy.abs();
            let (sx, sy) = if horizontal { (-dx, 0.0) } else { (0.0, -dy) };
            let allowed = if horizontal { self.pan.0 } else { self.pan.1 };
            if allowed && can_scroll(sx, sy) {
                if !self.free_pan {
                    self.pan = (horizontal, !horizontal);
                }
                self.accept(i, &mut d);
            } else {
                self.reject(i, &mut d);
            }
        }
        for kind in [CoreRecognizer::ContextMenu, CoreRecognizer::Tap] {
            if let Some(i) = (0..self.len as usize)
                .find(|&i| self.members[i].kind == kind && self.members[i].state != MemberState::Rejected)
            {
                self.reject(i, &mut d);
            }
        }
        d
    }

    /// An installed gesture engine claims the contact over `kind`: a pending `kind` member
    /// rejects (a rejected long press also drops its deadline), so the last member standing may
    /// win by default.
    pub fn reject_kind(&mut self, kind: CoreRecognizer) -> ArenaDecision {
        let mut d = ArenaDecision::default();
        if let Some(i) = self.pending(kind) {
            if kind == CoreRecognizer::ContextMenu {
                self.long_press = Deadline::None;
            }
            self.reject(i, &mut d);
        }
        d
    }

    fn pending(&self, kind: CoreRecognizer) -> Option<usize> {
        (0..self.len as usize).find(|&i| self.members[i].kind == kind && self.members[i].state == MemberState::Pending)
    }

    /// The release: pending scroll drag / long press reject and a pending tap accepts.
    pub fn on_up(&mut self, at: [f32; 2], ts: TimestampUs) -> ArenaDecision {
        let mut d = ArenaDecision::default();
        let ts_ms = to_ms(ts);
        self.velocity[0].record_at(at[0] - self.last[0], ts_ms);
        self.velocity[1].record_at(at[1] - self.last[1], ts_ms);
        self.last = at;
        self.last_ts = ts;
        self.long_press = Deadline::None;
        for i in 0..self.len as usize {
            if self.members[i].state != MemberState::Pending {
                continue;
            }
            if self.members[i].kind == CoreRecognizer::Tap {
                self.accept(i, &mut d);
            } else {
                self.reject(i, &mut d);
            }
        }
        d
    }

    /// The contact was cancelled: every live member rejects, nobody new wins.
    pub fn on_cancel(&mut self) -> ArenaDecision {
        let mut d = ArenaDecision::default();
        self.long_press = Deadline::None;
        self.open = false;
        for i in 0..self.len as usize {
            if self.members[i].state != MemberState::Rejected {
                self.members[i].state = MemberState::Rejected;
                d.tap_rejected |= self.members[i].kind == CoreRecognizer::Tap;
            }
        }
        d
    }

    /// The long-press deadline passed (frame clock `now_ms`): the ContextMenu member accepts,
    /// returning its decision and event-clock timestamp (the pointer's latest event timestamp
    /// advanced by the elapsed frame-clock wait).
    fn on_deadline(&mut self, now_ms: u64) -> (ArenaDecision, TimestampUs) {
        let mut d = ArenaDecision::default();
        let Some(elapsed_ms) = self.long_press.take_due(now_ms) else {
            return (d, self.last_ts);
        };
        let elapsed_us = elapsed_ms.saturating_mul(1_000);
        let ts = TimestampUs(self.last_ts.0.saturating_add(elapsed_us));
        self.last_ts = ts;
        if let Some(i) = self.pending(CoreRecognizer::ContextMenu) {
            self.accept(i, &mut d);
        }
        (d, ts)
    }

    /// Re-keys a live arena onto replacement pointer `new_key` at position `at` (multi-finger
    /// touch-scroll handoff), preserving pan axes and winner without introducing a position jump.
    fn rekey(&mut self, new_key: PointerKey, at: [f32; 2], ts: TimestampUs) {
        self.key = new_key;
        self.down = at;
        self.last = at;
        self.last_ts = ts;
        let ts_ms = to_ms(ts);
        for v in &mut self.velocity {
            v.start(ts_ms);
        }
    }

    /// The last member standing, when it may win by default: a takeover member (scroll, long
    /// press) only wins by accepting its own condition, so it stays pending instead.
    fn sole_live(&self) -> Option<usize> {
        let mut live = (0..self.len as usize).filter(|&i| self.members[i].state != MemberState::Rejected);
        let first = live.next()?;
        let m = self.members[first];
        (live.next().is_none() && (!m.kind.takes_over() || m.state == MemberState::Accepted)).then_some(first)
    }

    fn accept(&mut self, i: usize, d: &mut ArenaDecision) {
        if self.winner.is_some() || self.members[i].state == MemberState::Rejected {
            return;
        }
        self.win(i, d);
    }

    fn reject(&mut self, i: usize, d: &mut ArenaDecision) {
        let m = &mut self.members[i];
        if m.state == MemberState::Rejected {
            return;
        }
        m.state = MemberState::Rejected;
        d.tap_rejected |= m.kind == CoreRecognizer::Tap;
        if !self.open
            && self.winner.is_none()
            && let Some(last) = self.sole_live()
        {
            self.win(last, d);
        }
    }

    fn win(&mut self, i: usize, d: &mut ArenaDecision) {
        self.winner = Some(i as u8);
        self.members[i].state = MemberState::Accepted;
        for j in 0..self.len as usize {
            if j != i && self.members[j].state != MemberState::Rejected {
                self.members[j].state = MemberState::Rejected;
                d.tap_rejected |= self.members[j].kind == CoreRecognizer::Tap;
            }
        }
        d.won = Some(self.members[i]);
    }
}

/// Every active pointer's arena (one slot per `PointerTable` slot) and their long-press
/// deadlines. Fixed capacity, zero heap allocations.
#[derive(Debug, Clone, Default)]
pub struct GestureArenas {
    arenas: [PointerArena; MAX_ACTIVE_POINTERS],
    live: u16,
    pinch: PinchTransformRecognizer,
}

const _: () = assert!(MAX_ACTIVE_POINTERS <= u16::BITS as usize);

impl GestureArenas {
    /// Returns `true` when no pointer arenas are currently active.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.live == 0
    }

    #[inline]
    fn index_of(&self, key: PointerKey) -> Option<usize> {
        (0..MAX_ACTIVE_POINTERS).find(|&i| self.live & (1 << i) != 0 && self.arenas[i].key == key)
    }

    /// Borrows the active arena for `key`, if present.
    #[inline]
    pub fn get(&self, key: PointerKey) -> Option<&PointerArena> {
        self.index_of(key).map(|i| &self.arenas[i])
    }

    /// Mutably borrows the active arena for `key`, if present.
    #[inline]
    pub fn get_mut(&mut self, key: PointerKey) -> Option<&mut PointerArena> {
        self.index_of(key).map(|i| &mut self.arenas[i])
    }

    /// Opens `key`'s arena at down position `at` (replacing a stale one); `None` when full.
    pub fn begin(&mut self, key: PointerKey, at: [f32; 2], ts: TimestampUs, slop: f32, pan: PanAxes) -> Option<&mut PointerArena> {
        let i = self
            .index_of(key)
            .or_else(|| (0..MAX_ACTIVE_POINTERS).find(|&i| self.live & (1 << i) == 0))?;
        self.live |= 1 << i;
        self.arenas[i] = PointerArena::new(key, at, ts, slop, pan);
        Some(&mut self.arenas[i])
    }

    /// Re-keys an already-removed arena `arena` onto `to` (replacing any stale arena on `to`) so
    /// a running gesture hands off seamlessly to another active contact; `false` when full.
    pub fn insert_rekeyed(&mut self, mut arena: PointerArena, to: PointerKey, at: [f32; 2], ts: TimestampUs) -> bool {
        let Some(i) = self
            .index_of(to)
            .or_else(|| (0..MAX_ACTIVE_POINTERS).find(|&i| self.live & (1 << i) == 0))
        else {
            return false;
        };
        arena.rekey(to, at, ts);
        self.live |= 1 << i;
        self.arenas[i] = arena;
        true
    }

    /// Drops `key`'s arena, returning it.
    pub fn end(&mut self, key: PointerKey) -> Option<PointerArena> {
        let i = self.index_of(key)?;
        self.live &= !(1 << i);
        Some(self.arenas[i])
    }

    /// The pointers with an open arena (the first `n` keys).
    pub fn keys(&self) -> ([PointerKey; MAX_ACTIVE_POINTERS], usize) {
        let mut keys = [PointerKey::default(); MAX_ACTIVE_POINTERS];
        let mut n = 0;
        for i in self.live() {
            keys[n] = self.arenas[i].key;
            n += 1;
        }
        (keys, n)
    }

    /// Borrows the shared multi-touch [`PinchTransformRecognizer`].
    #[inline]
    pub const fn pinch(&self) -> &PinchTransformRecognizer {
        &self.pinch
    }

    /// Mutably borrows the shared multi-touch [`PinchTransformRecognizer`].
    #[inline]
    pub fn pinch_mut(&mut self) -> &mut PinchTransformRecognizer {
        &mut self.pinch
    }

    /// Drops every arena and resets the multi-touch pinch recognizer.
    #[inline]
    pub fn clear(&mut self) {
        self.live = 0;
        self.pinch.reset();
    }

    fn live(&self) -> impl Iterator<Item = usize> + '_ {
        (0..MAX_ACTIVE_POINTERS).filter(|&i| self.live & (1 << i) != 0)
    }

    /// Arms pending long-press countdowns on the frame clock (`now_ms`).
    pub fn arm(&mut self, now_ms: u64) {
        for i in 0..MAX_ACTIVE_POINTERS {
            if self.live & (1 << i) != 0 {
                self.arenas[i].long_press.arm(now_ms);
            }
        }
    }

    /// The frame the arenas need next: `NextFrame` to arm a countdown, `AfterMs` until the
    /// earliest deadline, `Idle` without one.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        self.live().fold(TickDemand::Idle, |acc, i| acc.merge(self.arenas[i].long_press.demand(now_ms)))
    }

    /// Fires the first deadline due at `now_ms`, returning its pointer, decision, and event-clock
    /// timestamp (call until `None`).
    pub fn fire_due(&mut self, now_ms: u64) -> Option<(PointerKey, ArenaDecision, TimestampUs)> {
        for i in 0..MAX_ACTIVE_POINTERS {
            if self.live & (1 << i) != 0 && self.arenas[i].long_press.is_due(now_ms) {
                let (d, ts) = self.arenas[i].on_deadline(now_ms);
                return Some((self.arenas[i].key, d, ts));
            }
        }
        None
    }
}
