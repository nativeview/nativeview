//! Undo stacks when a room refuses edits, undos, and redos, in every order.

use nativeview_crdt::says::{About, Slot};
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{
    CrdtRecord, CrdtValue, History, OpId, PeerId, Say, Says, Step, UndoTarget, Unsay,
};

const ME: PeerId = PeerId(1);
const PANEL: Slot = Slot {
    namespace: 0,
    entity: 1,
};

fn ids(seq: u64, len: u32) -> IdSpan {
    IdSpan::new(OpId::new(ME, seq), len)
}

/// A list where each entry is a lamp that shines while the entry is in effect. Each step switches
/// new lamps on. The room may refuse every step, undo, and redo.
#[derive(Clone, Default)]
struct Panel {
    history: History,
    says: Says,
    /// Entries by lamp, `None` when refused.
    lamps: Vec<Option<OpId>>,
    /// Operations that stand or fall together, with the statements in them.
    units: Vec<(IdSpan, Vec<CrdtRecord>)>,
    next: u64,
    /// Fails when it is used up.
    left: Option<u32>,
}

impl UndoTarget for Panel {
    type Error = &'static str;

    fn peer(&self) -> PeerId {
        ME
    }

    fn says(&self) -> &Says {
        &self.says
    }

    fn holds(&self, about: &About, on: bool) -> bool {
        let stands = |ops: &IdSpan| {
            (0..u64::from(ops.len)).all(|n| {
                let op = OpId::new(ops.id.peer, ops.id.seq + n);
                self.says.stand(PANEL, op).is_on() == on
            })
        };
        about.ops.iter().all(stands)
    }

    fn delete(&mut self, _: Slot, _: &[IdSpan]) -> Result<Option<OpId>, Self::Error> {
        unreachable!("there is no text")
    }

    fn say(
        &mut self,
        on: bool,
        about: Vec<About>,
        answers: Vec<IdSpan>,
    ) -> Result<OpId, Self::Error> {
        let op = self.op()?;
        let say = Say {
            op,
            on,
            about,
            answers,
        };
        say.validate().expect("valid");
        self.says.insert(say.clone());
        self.note(CrdtRecord::Say(say));
        Ok(op)
    }

    fn unsay(&mut self, say: OpId, taken: bool) -> Result<OpId, Self::Error> {
        let op = self.op()?;
        let unsay = Unsay { op, say, taken };
        self.says.unsay(unsay);
        self.note(CrdtRecord::Unsay(unsay));
        Ok(op)
    }
}

impl Panel {
    fn new() -> Self {
        Self {
            next: 1,
            ..Self::default()
        }
    }

    fn is_on(&self, lamp: usize) -> bool {
        self.lamps[lamp].is_some_and(|entry| self.says.stand(PANEL, entry).is_on())
    }

    fn op(&mut self) -> Result<OpId, &'static str> {
        if let Some(left) = &mut self.left {
            *left = left.checked_sub(1).ok_or("full")?;
        }
        self.next += 1;
        Ok(OpId::new(ME, self.next - 1))
    }

    fn note(&mut self, record: CrdtRecord) {
        let (ids, records) = self.units.last_mut().expect("a unit");
        ids.len += 1;
        records.push(record);
    }

    /// Runs `act` as one unit. If it fails, nothing of it stays.
    fn unit(&mut self, act: impl FnOnce(&mut Self) -> Result<bool, &'static str>) -> bool {
        self.units.push((ids(self.next, 0), Vec::new()));
        let done = act(self);
        if done.is_err() && self.units.last().is_some_and(|(ids, _)| ids.len > 0) {
            self.refuse(self.next - 1);
        }
        if self.units.last().is_some_and(|(ids, _)| ids.len == 0) {
            self.units.pop();
        }
        done == Ok(true)
    }

    fn edit(&mut self, lamps: usize, join: bool) {
        self.unit(|panel| {
            let mut step = Step::default();
            for _ in 0..lamps {
                let id = panel.op()?;
                let record = CrdtRecord::RgaInsert {
                    namespace: PANEL.namespace,
                    list_id: PANEL.entity,
                    id,
                    after_id: None,
                    value: CrdtValue::Unit,
                };
                step.add(&record);
                panel.note(record);
                panel.lamps.push(Some(id));
            }
            panel.history.record(step, join);
            Ok(true)
        });
    }

    fn shift(&mut self, redo: bool) -> bool {
        self.unit(|panel| {
            let mut history = core::mem::take(&mut panel.history);
            let acted = if redo {
                history.redo(panel)
            } else {
                history.undo(panel)
            };
            panel.history = history;
            acted
        })
    }

    /// Refuses the unit the operation `id` is in.
    fn refuse(&mut self, id: u64) {
        let is_it = |(ids, _): &(IdSpan, _)| ids.contains(OpId::new(ME, id));
        let Some(at) = self.units.iter().position(is_it) else {
            return;
        };
        let (refused, records) = self.units.remove(at);
        for record in records {
            match record {
                CrdtRecord::Say(say) => {
                    self.says.remove(say.op);
                }
                CrdtRecord::Unsay(unsay) => self.says.remove_unsay(unsay),
                _ => {}
            }
        }
        for lamp in &mut self.lamps {
            *lamp = lamp.filter(|entry| !refused.contains(*entry));
        }
        self.history.forget(refused);
    }

    /// Every lamp that is on can be undone, once, and the undo switches it off.
    fn check(&self) {
        let mut rest = self.clone();
        let look = |p: &Self| -> Vec<bool> { (0..p.lamps.len()).map(|l| p.is_on(l)).collect() };
        while rest.history.can_undo() {
            let before = look(&rest);
            assert!(rest.shift(false));
            assert_ne!(before, look(&rest), "an undo without effect");
        }
        assert!(look(&rest).iter().all(|on| !on));
    }
}

#[test]
fn a_refused_edit_is_no_step_and_ends_the_running_one() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.edit(1, false);
    p.refuse(2);
    p.edit(1, true);
    p.check();
    assert!(p.shift(false));
    assert_eq!((p.is_on(0), p.is_on(2)), (true, false));
}

#[test]
fn typing_after_an_undo_begins_a_step() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.edit(1, false);
    p.shift(false);
    p.edit(1, true);
    p.shift(false);
    assert!(p.is_on(0));
}

#[test]
fn a_refused_undo_can_be_tried_again() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.edit(2, false);
    p.shift(false); // 4
    p.refuse(4);
    assert!(p.is_on(1) && p.is_on(2));
    assert!(!p.history.can_redo());
    p.check();
    assert!(p.shift(false));
    assert_eq!([0, 1, 2].map(|l| p.is_on(l)), [true, false, false]);
}

#[test]
fn a_refused_redo_does_not_come_back_after_an_edit() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.shift(false);
    p.shift(true); // 3
    p.edit(1, false);
    p.refuse(3);
    assert!(!p.is_on(0));
    assert!(!p.history.can_redo());
    p.check();
}

#[test]
fn a_refused_undo_goes_below_what_was_done_since() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.edit(1, false);
    p.shift(false); // 3
    p.edit(1, false); // 4
    p.refuse(3);
    p.check();
    for off in [2, 1, 0] {
        assert!(p.shift(false));
        assert!(!p.is_on(off));
    }
}

/// All ways to edit, undo, and redo in six moves, each with every operation refused in turn, in
/// either order, before or after the later moves.
#[test]
fn whatever_is_refused_what_is_in_effect_can_be_undone_once() {
    fn walk(p: &Panel, moves: u32, open: &[u64]) {
        p.check();
        for (ix, &id) in open.iter().enumerate() {
            let mut refused = p.clone();
            refused.refuse(id);
            let mut left = open.to_vec();
            left.remove(ix);
            refused.check();
            if moves > 0 && left.len() < 3 {
                walk(&refused, moves - 1, &left);
            }
        }
        if moves == 0 {
            return;
        }
        for action in 0..3 {
            let mut next = p.clone();
            let first = next.next;
            match action {
                0 => next.edit(1, false),
                1 if next.history.can_undo() => assert!(next.shift(false)),
                2 if next.history.can_redo() => assert!(next.shift(true)),
                _ => continue,
            }
            let mut open = open.to_vec();
            if next.next > first {
                open.push(first);
            }
            // The room has answered the oldest ones by then.
            let old = open.len().saturating_sub(3);
            walk(&next, moves - 1, &open[old..]);
        }
    }
    walk(&Panel::new(), 6, &[]);
}

#[test]
fn a_step_of_several_edits_loses_only_what_was_refused() {
    let mut p = Panel::new();
    p.edit(1, false);
    p.edit(2, true);
    p.edit(1, true);
    p.refuse(2);
    p.check();
    assert!(p.shift(false));
    assert!(!p.is_on(0) && !p.is_on(3));
    assert!(!p.history.can_undo() && p.history.can_redo());
}

/// A failed undo or redo did not happen.
#[test]
fn an_error_loses_nothing() {
    let mut p = Panel::new();
    p.edit(3, false);
    for redo in [false, true] {
        let before = [0, 1, 2].map(|l| p.is_on(l));
        p.left = Some(0);
        assert!(!p.shift(redo));
        p.left = None;
        assert_eq!([0, 1, 2].map(|l| p.is_on(l)), before);
        assert!(p.shift(redo));
        assert_ne!([0, 1, 2].map(|l| p.is_on(l)), before);
    }
    p.check();
}

/// What everybody has to keep does not grow with every undo and redo.
#[test]
fn undoing_and_redoing_a_thousand_times_leaves_one_statement() {
    let mut p = Panel::new();
    p.edit(1, false);
    for round in 0..1_000 {
        assert!(p.shift(round % 2 == 1));
        p.says.settle(OpId::new(ME, 2), u64::MAX);
    }
    assert!(p.is_on(0));
    let (said, unsaid) = p.says.since(&nativeview_crdt::VersionVector::new());
    assert_eq!((said.len(), unsaid.len()), (1, 1));
    p.check();
}
