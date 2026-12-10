//! Arbitration and transitions: how two recognizers relate ([`Rel`]), the shared state machine
//! (`begin` / `try_activate` / `terminate`), what an activation claims from the host, and
//! `Sequenced` gating.
//!
//! A recognizer that wants to activate first checks every live recognizer it relates to: it
//! waits while one it yields to is still `Began` (`Exclusive` later children, `require_to_fail`,
//! descendants of a high-priority gesture) and fails when that one, or a competitor, is already
//! `Active`. Once active it fails / cancels every competitor and every recognizer that yields to
//! it. Whenever a recognizer leaves `Began`, waiting recognizers retry ([`GestureEngineState::settle`]).

use nativeview_abi::{EventFlags, NvGesturePhase};
use nativeview_engine::ext::gesture::{GestureState, PointerPhase, PointerSample};

use super::host::{Cx, GestureHost};
use super::nodes::Pending;
use super::pointers::{POINTER_BITS, TRACKPAD_BITS, count};
use super::recognize::{Claim, Rec};
use super::{GestureEngineState, Input, MAX_INSTANCES};
use crate::compose::{Composition, RelationKind, TreePriority};
use crate::events::{GestureCommon, GestureEvent, GestureTarget};

/// How recognizer `a` relates to recognizer `b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rel {
    /// Both may be active.
    Coexist,
    /// The first to activate wins.
    Compete,
    /// `a` waits while `b` is `Began` and fails when `b` activates.
    Waits,
    /// `b` waits for `a` (`a` activating fails / cancels `b`).
    Blocks,
}

impl GestureEngineState {
    pub(crate) fn relation(&self, a: usize, b: usize) -> Rel {
        let (Some(ia), Some(ib)) = (self.pool[a], self.pool[b]) else {
            return Rel::Coexist;
        };
        if let Some(r) = self.explicit(&ia, &ib) {
            return r;
        }
        if ia.node == ib.node {
            return self.same_node(&ia, &ib);
        }
        if ia.ptrs & ib.ptrs == 0
            || ia.priority == TreePriority::Simultaneous
            || ib.priority == TreePriority::Simultaneous
        {
            return Rel::Coexist;
        }
        let depth = |n: u8| self.nodes[n as usize].map_or(0, |n| n.depth);
        // Sharing a contact puts both nodes on one hit chain: the shallower is the ancestor.
        match (
            ia.priority,
            ib.priority,
            depth(ia.node).cmp(&depth(ib.node)),
        ) {
            (TreePriority::High, _, core::cmp::Ordering::Less) => Rel::Blocks,
            (_, TreePriority::High, core::cmp::Ordering::Greater) => Rel::Waits,
            _ => Rel::Compete,
        }
    }

    /// `GestureHandle` relations, in either direction.
    fn explicit(&self, a: &super::Instance, b: &super::Instance) -> Option<Rel> {
        let find = |x: &super::Instance, y: &super::Instance| {
            let node = self.nodes[x.node as usize]?;
            (!y.handle.is_none()).then(|| {
                node.relations()
                    .iter()
                    .find(|r| r.source == x.slot && r.target == y.handle)
                    .map(|r| r.kind)
            })?
        };
        match (find(a, b), find(b, a)) {
            (Some(RelationKind::SimultaneousWith), _)
            | (_, Some(RelationKind::SimultaneousWith)) => Some(Rel::Coexist),
            (Some(RelationKind::RequireToFail), _) | (_, Some(RelationKind::Blocks)) => {
                Some(Rel::Waits)
            }
            (Some(RelationKind::Blocks), _) | (_, Some(RelationKind::RequireToFail)) => {
                Some(Rel::Blocks)
            }
            (None, None) => None,
        }
    }

    /// The operator of the lowest group holding both leaves decides.
    fn same_node(&self, a: &super::Instance, b: &super::Instance) -> Rel {
        let Some(node) = self.nodes[a.node as usize] else {
            return Rel::Compete;
        };
        for (ga, pa) in node.ancestors(a.parent, a.position) {
            let Some((_, pb)) = node
                .ancestors(b.parent, b.position)
                .find(|&(gb, _)| gb == ga)
            else {
                continue;
            };
            let group = node.groups()[ga as usize];
            return match group.op {
                Composition::Simultaneous | Composition::Sequenced => Rel::Coexist,
                Composition::Race
                    if group.implicit
                        && (a.priority == TreePriority::Simultaneous
                            || b.priority == TreePriority::Simultaneous) =>
                {
                    Rel::Coexist
                }
                Composition::Race => Rel::Compete,
                Composition::Exclusive if pa < pb => Rel::Blocks,
                Composition::Exclusive => Rel::Waits,
            };
        }
        Rel::Compete
    }

    pub(crate) fn emit<H: GestureHost>(
        &mut self,
        cx: &mut Cx<'_, H>,
        i: usize,
        phase: NvGesturePhase,
        from: GestureState,
    ) {
        let Some(inst) = self.pool[i].as_mut() else {
            return;
        };
        let Some(node) = self.nodes[inst.node as usize] else {
            return;
        };
        let ptrs = inst.ptrs;
        let [x, y] = self.pointers.centroid(ptrs).unwrap_or_default();
        let common = GestureCommon {
            phase,
            x,
            y,
            pointer_count: count(inst.ptrs),
            modifiers: inst.modifiers,
            timestamp: inst.ts,
        };
        let mut event = inst.rec.event(common, from, inst.handle);
        if let GestureEvent::StateChange(e) = &mut event {
            e.touch = self.touch;
            e.touches = self.pointers.snapshot(ptrs);
        }
        let target = GestureTarget {
            surface: cx.host.surface(),
            node: node.id,
            slot: u16::from(inst.slot),
        };
        // A full or invalid batch drops the event; recognition state stays consistent.
        let _ = event.push(target, cx.out);
    }

    /// Resets the recognizer (and its custom object) to `Undetermined` without events.
    pub(crate) fn reset_rec(&mut self, i: usize) {
        let Some(inst) = self.pool[i].as_mut() else {
            return;
        };
        inst.rec.reset();
        if let Rec::Custom(c) = inst.rec
            && let Some(obj) = c.object.and_then(|o| self.registry.get_mut(o))
        {
            obj.reset();
        }
        inst.state = GestureState::Undetermined;
        inst.pending = Pending::None;
        let _ = self.deadlines.cancel(i as u32);
    }

    pub(crate) fn begin<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize) -> bool {
        let Some(inst) = self.pool[i].as_mut() else {
            return false;
        };
        if inst.state.transition(GestureState::Began).is_none() {
            return false;
        }
        self.emit(cx, i, NvGesturePhase::Began, GestureState::Undetermined);
        true
    }

    /// Leaves `Began` / `Active` for `to` (`End`, `Failed`, `Cancelled`), reports it, and resets.
    pub(crate) fn terminate<H: GestureHost>(
        &mut self,
        cx: &mut Cx<'_, H>,
        i: usize,
        to: GestureState,
    ) {
        let Some(inst) = self.pool[i].as_mut() else {
            return;
        };
        let from = inst.state;
        inst.spent = inst.ptrs & POINTER_BITS & !self.fresh != 0;
        if from.is_live() && inst.state.transition(to).is_some() {
            self.emit(cx, i, to.phase(), from);
            self.retry = true;
            self.sequence_finished(i, to);
        }
        self.reset_rec(i);
    }

    /// Loses to a winner: `Began → Failed`, `Active → Cancelled`.
    pub(crate) fn lose<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize) {
        match self.pool[i].map(|x| x.state) {
            Some(GestureState::Began) => self.terminate(cx, i, GestureState::Failed),
            Some(GestureState::Active) => self.terminate(cx, i, GestureState::Cancelled),
            _ => {}
        }
    }

    /// `Began → Active` unless a recognizer it yields to is still deciding (then it waits) or
    /// already won (then it fails). `finish`: a discrete gesture also ends at once.
    pub(crate) fn try_activate<H: GestureHost>(
        &mut self,
        cx: &mut Cx<'_, H>,
        i: usize,
        finish: bool,
    ) -> bool {
        if self.pool[i].is_none_or(|x| x.state != GestureState::Began) {
            return false;
        }
        let mut blocked = false;
        for j in 0..MAX_INSTANCES {
            let Some(other) = self.pool[j].filter(|x| j != i && x.state.is_live()) else {
                continue;
            };
            match (self.relation(i, j), other.state) {
                (Rel::Waits, GestureState::Began) => blocked = true,
                (Rel::Waits | Rel::Compete, GestureState::Active) => {
                    self.terminate(cx, i, GestureState::Failed);
                    return false;
                }
                _ => {}
            }
        }
        let Some(inst) = self.pool[i].as_mut() else {
            return false;
        };
        if blocked {
            inst.pending = if finish {
                Pending::Finish
            } else {
                Pending::Activate
            };
            return false;
        }
        inst.pending = Pending::None;
        let _ = inst.state.transition(GestureState::Active);
        self.emit(cx, i, NvGesturePhase::Active, GestureState::Began);
        if !finish {
            self.claim(cx, i);
        }
        for j in 0..MAX_INSTANCES {
            if self.pool[j].is_some_and(|x| j != i && x.state.is_live())
                && matches!(self.relation(i, j), Rel::Compete | Rel::Blocks)
            {
                self.lose(cx, j);
            }
        }
        self.sequence_succeeded(cx, i, finish);
        if finish {
            self.terminate(cx, i, GestureState::End);
        }
        true
    }

    /// Takes the activated recognizer's contacts from the host (and the scroll / menu it needs).
    fn claim<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize) {
        let Some(inst) = self.pool[i] else { return };
        if inst.ptrs & TRACKPAD_BITS != 0 {
            cx.host.cancel_scroll();
            return;
        }
        let claim = inst.rec.claim();
        let scroll = claim == Claim::PointersAndScroll
            || self
                .pointers
                .iter(inst.ptrs)
                .any(|(_, c)| cx.host.scroll_pending(c.key));
        if scroll {
            cx.host.cancel_scroll();
        }
        for (_, c) in self.pointers.iter(inst.ptrs) {
            if claim == Claim::PointersAndMenu {
                cx.host.cancel_context_menu(c.key);
            }
            cx.host.take_over(c.key, inst.ts);
        }
    }

    /// Retries waiting recognizers until nothing changes.
    pub(crate) fn settle<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        for _ in 0..MAX_INSTANCES {
            if !core::mem::take(&mut self.retry) {
                return;
            }
            self.refresh_order();
            for k in 0..self.order_len as usize {
                let i = self.order[k] as usize;
                match self.pool[i].map(|x| (x.state, x.pending)) {
                    Some((GestureState::Began, Pending::Activate)) => {
                        self.try_activate(cx, i, false);
                    }
                    Some((GestureState::Began, Pending::Finish)) => {
                        self.try_activate(cx, i, true);
                    }
                    _ => {}
                }
            }
        }
    }

    /// `Sequenced` steps before this leaf's succeeded.
    pub(crate) fn can_begin(&self, i: usize) -> bool {
        let Some(inst) = self.pool[i] else {
            return false;
        };
        let Some(node) = self.nodes[inst.node as usize] else {
            return false;
        };
        node.ancestors(inst.parent, inst.position).all(|(g, pos)| {
            node.groups()[g as usize].op != Composition::Sequenced
                || pos == 0
                || node.seq_done[g as usize] & (1 << (pos - 1)) != 0
        })
    }

    /// A step of a `Sequenced` group succeeded: unlock the next step and begin it on the contacts
    /// already down (no lift needed).
    fn sequence_succeeded<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize, finished: bool) {
        let Some(inst) = self.pool[i] else { return };
        let n = inst.node as usize;
        let Some(node) = self.nodes[n].as_mut() else {
            return;
        };
        let mut unlocked = [(0u8, 0u8); 8];
        let mut len = 0;
        let groups = node.groups;
        for (g, pos) in node
            .ancestors(inst.parent, inst.position)
            .collect_fixed::<8>()
            .into_iter()
            .flatten()
        {
            if groups[g as usize].op != Composition::Sequenced || pos >= 15 {
                continue;
            }
            node.seq_done[g as usize] |= 1 << pos;
            if finished {
                node.seq_sticky[g as usize] |= 1 << pos;
            }
            if len < unlocked.len() {
                unlocked[len] = (g, pos + 1);
                len += 1;
            }
        }
        for &(g, next) in &unlocked[..len] {
            for j in 0..MAX_INSTANCES {
                let Some(x) = self.pool[j].filter(|x| {
                    x.node as usize == n && x.state == GestureState::Undetermined && !x.spent
                }) else {
                    continue;
                };
                let node = self.nodes[n].expect("attached");
                if node.ancestors(x.parent, x.position).any(|a| a == (g, next)) && self.can_begin(j)
                {
                    self.begin_on_contacts(cx, j, inst.ts, inst.modifiers);
                }
            }
        }
    }

    /// Feeds the node's current contacts to a newly unlocked step as downs.
    fn begin_on_contacts<H: GestureHost>(
        &mut self,
        cx: &mut Cx<'_, H>,
        j: usize,
        ts: nativeview_abi::TimestampUs,
        modifiers: EventFlags,
    ) {
        let Some(x) = self.pool[j] else { return };
        let Some(node) = self.nodes[x.node as usize] else {
            return;
        };
        for k in 0..nativeview_engine::tracker::MAX_ACTIVE_POINTERS {
            let Some(c) = self
                .pointers
                .get(k)
                .copied()
                .filter(|c| node.mask & (1 << k) != 0 && !c.stolen)
            else {
                continue;
            };
            if !x.filter.kinds.accepts(c.key.kind) {
                continue;
            }
            let s = PointerSample {
                key: c.key,
                phase: PointerPhase::Down,
                button: 0,
                buttons: 1,
                x: c.pos[0],
                y: c.pos[1],
                primary: false,
                modifiers,
                timestamp: ts,
                ext: None,
            };
            if let Some(inst) = self.pool[j].as_mut() {
                inst.ptrs |= 1 << k;
            }
            self.feed(cx, j, Input::Down(&s));
        }
    }

    /// A sequence resets when its last step ends or any step fails.
    fn sequence_finished(&mut self, i: usize, to: GestureState) {
        let Some(inst) = self.pool[i] else { return };
        let n = inst.node as usize;
        let leaves = self.leaf_positions(n);
        let Some(node) = self.nodes[n].as_mut() else {
            return;
        };
        let groups = node.groups;
        for (g, pos) in node
            .ancestors(inst.parent, inst.position)
            .collect_fixed::<8>()
            .into_iter()
            .flatten()
        {
            if groups[g as usize].op != Composition::Sequenced {
                continue;
            }
            let last = node.last_position(g, leaves.iter().flatten().copied());
            if to != GestureState::End || pos == last {
                node.seq_done[g as usize] = 0;
                node.seq_sticky[g as usize] = 0;
            }
        }
    }

    fn leaf_positions(&self, n: usize) -> [Option<(u8, u8)>; MAX_INSTANCES] {
        let mut out = [None; MAX_INSTANCES];
        for (o, x) in out.iter_mut().zip(&self.pool) {
            *o = x
                .filter(|x| x.node as usize == n)
                .map(|x| (x.parent, x.position));
        }
        out
    }
}

/// Collects up to `N` items into a fixed array (no allocation).
trait CollectFixed: Iterator + Sized {
    fn collect_fixed<const N: usize>(self) -> [Option<Self::Item>; N] {
        let mut out = [const { None }; N];
        for (o, v) in out.iter_mut().zip(self) {
            *o = Some(v);
        }
        out
    }
}

impl<I: Iterator> CollectFixed for I {}
