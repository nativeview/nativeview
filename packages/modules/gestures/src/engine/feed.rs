//! Routing samples to recognizer instances and applying the steps they return.

use nativeview_abi::{NV_POINTER_ID_ALL, NvTrackpadPhase, TimestampUs};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{
    GestureState, PointerSample, TrackpadGestureKind, TrackpadSample,
};
use nativeview_engine::tracker::{MAX_ACTIVE_POINTERS, PointerType};

use super::command::{CommandAction, MAX_PENDING_COMMANDS};
use super::host::{Cx, GestureHost};
use super::nodes::Pending;
use super::nodes::hit_chain;
use super::notice::Grabber;
use super::pointers::{POINTER_BITS, TRACKPAD_BITS, TRACKPAD_MAGNIFY, TRACKPAD_ROTATE, count};
use super::recognize::{Rec, Step, StepCx};
use super::{GestureEngineState, Input, MAX_INSTANCES, NODE_DEADLINE};
use crate::custom::{GestureAction, RecognizerCx};

impl GestureEngineState {
    /// Runs one input through recognizer `i` and applies the resulting step.
    /// A discrete gesture that completed and waits for arbitration (`Pending::Finish`) takes no
    /// more input: only arbitration, removal or a blur resolves it.
    pub(crate) fn feed<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize, input: Input<'_>) {
        let Some(inst) = self.pool[i]
            .as_mut()
            .filter(|x| x.pending != Pending::Finish)
        else {
            return;
        };
        let ts = match input {
            Input::Down(s) | Input::Move(s) | Input::Up(s) => {
                inst.modifiers = s.modifiers;
                s.timestamp
            }
            Input::Trackpad(t) => {
                inst.modifiers = t.modifiers;
                t.timestamp
            }
            Input::Cancel(_) => inst.ts,
            Input::Deadline(ts, _) => ts,
        };
        inst.ts = ts;
        let params = match inst.rec {
            Rec::Custom(c) => c.cfg.params,
            _ => [0; 4],
        };
        // A releasing contact still counts for the events of this step, not for the recognizer.
        let lifting = match input {
            Input::Up(&PointerSample { key, .. }) | Input::Cancel(key) => {
                self.pointers.index_of(key).map_or(0, |k| 1u16 << k)
            }
            _ => 0,
        };
        let ptrs = inst.ptrs & !lifting;
        let rc = RecognizerCx::new(
            self.settings,
            self.viewport,
            params,
            count(ptrs),
            inst.state,
        );
        let mut sc = StepCx {
            rc,
            ptrs,
            pointers: &self.pointers,
            ts,
        };
        let step = match &mut inst.rec {
            Rec::Custom(c) => {
                let Some(obj) = c.object.and_then(|o| self.registry.get_mut(o)) else {
                    return;
                };
                let rc = &mut sc.rc;
                let action = match input {
                    Input::Down(s) => obj.on_pointer_down(rc, s),
                    Input::Move(s) => obj.on_pointer_move(rc, s),
                    Input::Up(s) => obj.on_pointer_up(rc, s),
                    Input::Cancel(key) => obj.on_pointer_cancel(rc, key),
                    Input::Trackpad(t) => obj.on_trackpad(rc, t),
                    Input::Deadline(_, now_ms) => obj.on_deadline(rc, now_ms),
                };
                match action {
                    GestureAction::None => Step::None,
                    GestureAction::Begin => Step::Begin,
                    GestureAction::Activate(p)
                    | GestureAction::Update(p)
                    | GestureAction::End(p) => {
                        c.payload = p;
                        match (action, sc.rc.state) {
                            (GestureAction::Activate(_), _) => Step::Activate,
                            (GestureAction::Update(_), _) => Step::Update,
                            (_, GestureState::Active) => Step::End,
                            _ => Step::Finish,
                        }
                    }
                    GestureAction::Fail => Step::Fail,
                    GestureAction::Cancel => Step::Cancel,
                }
            }
            rec => match input {
                Input::Down(s) => rec.down(&mut sc, s),
                Input::Move(s) => rec.moved(&mut sc, s),
                Input::Up(s) => rec.up(&mut sc, s),
                Input::Cancel(_) => Step::Cancel,
                Input::Trackpad(t) => rec.trackpad(&mut sc, t),
                Input::Deadline(..) => rec.deadline(&mut sc),
            },
        };
        match sc.rc.deadline {
            Some(Some(ms)) => {
                inst.deadline_ts = ts;
                let _ = self.deadlines.set(i as u32, ms);
            }
            Some(None) => {
                self.deadlines.cancel(i as u32);
            }
            None => {}
        }
        self.apply(cx, i, step);
    }

    /// Applies a recognizer's step through the state machine and arbitration.
    pub(crate) fn apply<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, i: usize, step: Step) {
        let Some(state) = self.pool[i].map(|x| x.state) else {
            return;
        };
        let starting = matches!(step, Step::Begin | Step::Activate | Step::Finish)
            && state == GestureState::Undetermined;
        if starting && !(self.can_begin(i) && self.begin(cx, i)) {
            self.reset_rec(i);
            return;
        }
        let state = if starting { GestureState::Began } else { state };
        match (step, state) {
            (Step::Activate, GestureState::Began) => {
                self.try_activate(cx, i, false);
            }
            (Step::Finish | Step::End, GestureState::Began) => {
                self.try_activate(cx, i, true);
            }
            (Step::Finish | Step::End, GestureState::Active) => {
                self.terminate(cx, i, GestureState::End)
            }
            (Step::Update, GestureState::Active) => {
                self.emit(cx, i, nativeview_abi::NvGesturePhase::Update, state)
            }
            (Step::Touch, s) if s.is_live() => {
                self.emit(cx, i, nativeview_abi::NvGesturePhase::Update, state)
            }
            (Step::Fail, GestureState::Began) => self.terminate(cx, i, GestureState::Failed),
            (Step::Fail | Step::Cancel, s) if s.is_live() => {
                self.terminate(cx, i, GestureState::Cancelled)
            }
            (Step::Fail | Step::Cancel, GestureState::Undetermined) => self.reset_rec(i),
            _ => {}
        }
    }

    pub(crate) fn pointer_down<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, s: &PointerSample) {
        if let Some(k) = self.pointers.index_of(s.key) {
            if s.key.kind == PointerType::Mouse {
                return; // another button of a pressed mouse (a chord), not a new contact
            }
            self.drop_contact(cx, k, true); // the host lost this contact's end
        }
        // A device has one primary contact at a time, so a new one ends the others. A control that kept a contact to
        // itself also kept its end.
        for k in 0..MAX_ACTIVE_POINTERS {
            if s.primary && self.pointers.get(k).is_some_and(|contact| contact.key.kind == s.key.kind) {
                self.drop_contact(cx, k, true);
            }
        }
        let Some(k) = self.pointers.insert(s) else {
            return;
        };
        let bit = 1u16 << k;
        let (chain, len) = hit_chain(cx.host.store(), cx.host.hit());
        for node in self.nodes.iter_mut().flatten() {
            node.in_chain = false;
        }
        for &(id, depth) in &chain[..len] {
            if let Some(n) = self.attach(cx.host.store(), id, depth)
                && let Some(node) = self.nodes[n].as_mut()
            {
                node.in_chain = true;
                node.mask |= bit;
            }
        }
        self.refresh_order();
        // A contact elsewhere ends multi-tap waits of nodes it missed.
        for k in 0..self.order_len.as_usize() {
            let i = self.order[k] as usize;
            let Some(x) = self.pool[i] else { continue };
            if !self.nodes[x.node as usize].is_some_and(|n| n.in_chain) {
                let step = x.rec.foreign_down(x.state);
                self.apply(cx, i, step);
            }
        }
        // Live recognizers first (a second tap, a joining finger), then the idle ones may begin
        // (including those that just finished on this very contact, but not those still holding
        // earlier contacts).
        let grabber = Grabber::under(cx.host.store(), cx.host.hit());
        self.fresh = bit;
        for pass_live in [true, false] {
            for k in 0..self.order_len.as_usize() {
                let i = self.order[k] as usize;
                let Some(x) = self.pool[i] else { continue };
                let in_chain = self.nodes[x.node as usize].is_some_and(|n| n.in_chain);
                let undetermined = x.state == GestureState::Undetermined;
                let blocked = undetermined && (x.spent || !self.can_begin(i));
                // A completed tap awaiting arbitration and a trackpad-driven transform take no
                // new contact.
                let busy = x.pending == Pending::Finish || x.ptrs & TRACKPAD_BITS != 0;
                if !in_chain
                    || x.state.is_live() != pass_live
                    || blocked
                    || busy
                    || !x.filter.accepts(s.key.kind, s.button)
                    || self.nodes[x.node as usize]
                        .is_some_and(|node| grabber.keeps_from(cx.host.store(), node.id, &x.rec))
                    || (x.ptrs != 0 && self.app_drag_grip(cx.host.store(), i).is_some())
                {
                    continue;
                }
                if let Some(inst) = self.pool[i].as_mut() {
                    inst.ptrs |= bit;
                }
                self.feed(cx, i, Input::Down(s));
            }
            self.settle(cx);
        }
        self.fresh = 0;
    }

    pub(crate) fn pointer_move<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, s: &PointerSample) {
        let Some(k) = self.pointers.index_of(s.key) else {
            return;
        };
        let Some(c) = self.pointers.get_mut(k) else {
            return;
        };
        c.pos = [s.x, s.y];
        if c.stolen {
            return;
        }
        self.feed_bit(cx, 1 << k, Input::Move(s));
    }

    pub(crate) fn pointer_up<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, s: &PointerSample) {
        let Some(k) = self.pointers.index_of(s.key) else {
            return;
        };
        let bit = 1u16 << k;
        if let Some(c) = self.pointers.get_mut(k) {
            c.pos = [s.x, s.y];
        }
        // The contact is gone before recognizers react: a step unlocked by this release (a
        // completed tap) must not begin on it.
        for node in self.nodes.iter_mut().flatten() {
            node.mask &= !bit;
        }
        for k2 in 0..self.order_len.as_usize() {
            let i = self.order[k2] as usize;
            if self.pool[i].is_some_and(|x| x.ptrs & bit != 0) {
                self.feed(cx, i, Input::Up(s));
            }
        }
        self.release_bit(bit);
        // Whoever had the first say about it made nothing of it.
        self.retry |= self.pointers.get(k).is_some_and(|contact| !contact.deciders.is_empty());
        self.pointers.remove(k);
    }

    /// Cancels the recognizers using contact `k` and forgets it (`remove`: the contact ended).
    pub(crate) fn drop_contact<H: GestureHost>(
        &mut self,
        cx: &mut Cx<'_, H>,
        k: usize,
        remove: bool,
    ) {
        let bit = 1u16 << k;
        let key = self.pointers.get(k).map(|c| c.key);
        for i in 0..MAX_INSTANCES {
            let Some(x) = self.pool[i].filter(|x| x.ptrs & bit != 0) else {
                continue;
            };
            // A custom recognizer may carry on without the contact; the others are cancelled.
            if let Some(key) = key.filter(|_| x.state.is_live()) {
                self.feed(cx, i, Input::Cancel(key));
            }
            if let (Some(Rec::Transform(t)), Some(key)) =
                (self.pool[i].as_mut().map(|x| &mut x.rec), key)
            {
                t.forget(key);
            }
        }
        self.release_bit(bit);
        for node in self.nodes.iter_mut().flatten() {
            node.mask &= !bit;
        }
        if remove {
            self.pointers.remove(k);
        } else if let Some(c) = self.pointers.get_mut(k) {
            c.stolen = true;
        }
    }

    /// Contact `bit` is gone for every recognizer; one with no contact left may begin again.
    fn release_bit(&mut self, bit: u16) {
        for x in self.pool.iter_mut().flatten() {
            x.ptrs &= !bit;
            if x.ptrs & POINTER_BITS == 0 {
                x.spent = false;
            }
        }
    }

    pub(crate) fn pointer_cancel<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, s: &PointerSample) {
        if s.key.id == NV_POINTER_ID_ALL {
            self.cancel_all(cx);
        } else if let Some(k) = self.pointers.index_of(s.key) {
            self.drop_contact(cx, k, true);
        }
    }

    /// Window blur: every live recognizer is cancelled and everything resets.
    pub(crate) fn cancel_all<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        for i in 0..MAX_INSTANCES {
            if self.pool[i].is_some_and(|x| x.state.is_live()) {
                self.terminate(cx, i, GestureState::Cancelled);
            }
        }
        self.clear();
    }

    /// Feeds every instance tracking any contact of `mask`.
    fn feed_bit<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, mask: u16, input: Input<'_>) {
        for k in 0..self.order_len.as_usize() {
            let i = self.order[k] as usize;
            if self.pool[i].is_some_and(|x| x.ptrs & mask != 0) {
                self.feed(cx, i, input);
            }
        }
    }

    pub(crate) fn trackpad<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, t: &TrackpadSample) {
        let rotate = t.kind == TrackpadGestureKind::Rotate;
        let bit = if rotate {
            TRACKPAD_ROTATE
        } else {
            TRACKPAD_MAGNIFY
        };
        if t.phase == NvTrackpadPhase::Began {
            // The previous stream's end was lost: it is cancelled before the new one starts.
            self.end_trackpad_stream(cx, bit);
        }
        if !self.nodes.iter().flatten().any(|n| n.mask & bit != 0) {
            // A new stream: attach the nodes under the focal point.
            let (chain, len) = hit_chain(cx.host.store(), cx.host.hit());
            for &(id, depth) in &chain[..len] {
                if let Some(n) = self.attach(cx.host.store(), id, depth)
                    && let Some(node) = self.nodes[n].as_mut()
                {
                    node.mask |= bit;
                }
            }
            self.refresh_order();
            for k in 0..self.order_len.as_usize() {
                let i = self.order[k] as usize;
                let Some(x) = self.pool[i] else { continue };
                let over = self.nodes[x.node as usize].is_some_and(|n| n.mask & bit != 0);
                if over
                    && x.state == GestureState::Undetermined
                    && x.rec.accepts_trackpad(rotate)
                    && self.can_begin(i)
                    && let Some(inst) = self.pool[i].as_mut()
                {
                    inst.ptrs |= bit;
                }
            }
        }
        self.feed_bit(cx, bit, Input::Trackpad(t));
        if t.phase.is_terminal() {
            self.release_stream(bit);
        }
        self.settle(cx);
    }

    /// Cancels the live recognizers of trackpad stream `bit` and forgets the stream.
    fn end_trackpad_stream<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, bit: u16) {
        for i in 0..MAX_INSTANCES {
            if self.pool[i].is_some_and(|x| x.ptrs & bit != 0 && x.state.is_live()) {
                self.terminate(cx, i, GestureState::Cancelled);
            }
        }
        self.release_stream(bit);
    }

    fn release_stream(&mut self, bit: u16) {
        for x in self.pool.iter_mut().flatten() {
            x.ptrs &= !bit;
        }
        for node in self.nodes.iter_mut().flatten() {
            node.mask &= !bit;
        }
    }

    /// Fires due deadlines (frame clock `now_ms`) and custom recognizers' demanded frames.
    pub(crate) fn run_deadlines<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>, now_ms: u64) {
        self.deadlines.arm(now_ms);
        let mut fired = 0u32;
        while let Some((id, elapsed)) = self.deadlines.pop_due(now_ms) {
            if id >= NODE_DEADLINE {
                if let Some(node) = self
                    .nodes
                    .get_mut((id - NODE_DEADLINE) as usize)
                    .and_then(Option::as_mut)
                {
                    node.seq_done = Default::default();
                    node.seq_sticky = Default::default();
                }
                continue;
            }
            let Some(x) = self.pool.get(id as usize).copied().flatten() else {
                continue;
            };
            let ts = TimestampUs(
                x.deadline_ts
                    .0
                    .saturating_add(elapsed.saturating_mul(1_000)),
            );
            fired |= 1 << id;
            self.feed(cx, id as usize, Input::Deadline(ts, now_ms));
        }
        // Custom recognizers whose own demand is due this frame (not merely scheduled).
        let now = self.event_time(now_ms);
        for i in 0..MAX_INSTANCES {
            let Some(x) = self.pool[i].filter(|x| fired & (1 << i) == 0 && x.state.is_live())
            else {
                continue;
            };
            let Rec::Custom(c) = x.rec else { continue };
            let due = c
                .object
                .and_then(|o| self.registry.get(o))
                .is_some_and(|o| o.demand(now_ms).normalize() == TickDemand::NextFrame);
            if due {
                self.feed(
                    cx,
                    i,
                    Input::Deadline(TimestampUs(now.0.max(x.ts.0)), now_ms),
                );
            }
        }
    }

    /// The event-clock time of frame `now_ms`: the last sample's time plus the frame-clock time
    /// since the first frame after it.
    fn event_time(&mut self, now_ms: u64) -> TimestampUs {
        let (ts, frame) = &mut self.clock;
        let base = *frame.get_or_insert(now_ms);
        TimestampUs(ts.0.saturating_add(now_ms.saturating_sub(base).saturating_mul(1_000)))
    }

    /// Applies the app's queued `GestureCommand`s.
    pub(crate) fn run_commands<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        let mut buf = [None; MAX_PENDING_COMMANDS];
        let n = self.commands.drain(&mut buf);
        for cmd in buf[..n].iter().flatten() {
            let Some(node) = self.node_index(cmd.node) else {
                continue;
            };
            let found = (0..MAX_INSTANCES).find(|&i| {
                self.pool[i]
                    .is_some_and(|x| x.node as usize == node && u16::from(x.slot) == cmd.slot)
            });
            let Some(i) = found else { continue };
            let Some(x) = self.pool[i] else { continue };
            // Every recognizer can be failed; only manual ones (and manually activated pans) are
            // driven forward by the app.
            let manual = match x.rec {
                Rec::Manual => true,
                Rec::Pan(p) => p.cfg.manual_activation,
                _ => false,
            };
            let step = match (cmd.action, x.state) {
                (CommandAction::Fail, _) => Step::Fail,
                _ if !manual || x.pending == Pending::Finish => Step::None,
                (CommandAction::Begin, GestureState::Undetermined) if count(x.ptrs) > 0 => {
                    let centroid = self.pointers.centroid(x.ptrs);
                    if let Some(Rec::Pan(p)) = self.pool[i].as_mut().map(|x| &mut x.rec) {
                        p.restart(centroid, self.pointers.kind_of(x.ptrs), x.ts);
                    }
                    Step::Begin
                }
                (CommandAction::Activate, GestureState::Began) => Step::Activate,
                (CommandAction::End, s) if s.is_live() => Step::End,
                _ => Step::None,
            };
            self.apply(cx, i, step);
        }
    }

    /// Cancels recognizers using contacts the host took over (reported between callbacks).
    pub(crate) fn run_takeovers<H: GestureHost>(&mut self, cx: &mut Cx<'_, H>) {
        let stolen = core::mem::take(&mut self.stolen);
        for k in 0..nativeview_engine::tracker::MAX_ACTIVE_POINTERS {
            if stolen & (1 << k) != 0 && self.pointers.get(k).is_some() {
                self.drop_contact(cx, k, false);
            }
        }
    }
}
