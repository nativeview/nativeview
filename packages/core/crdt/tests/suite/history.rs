//! Undo stacks when a room refuses edits, undos, and redos, in every order.

use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{History, OpId, OpIdShift, PeerId, Undoable};

fn ids(seq: u64, len: u32) -> IdSpan {
    IdSpan::new(OpId::new(PeerId(1), seq), len)
}

/// Switches one lamp to a state. A step is right to undo exactly if the lamps are as it left them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lamp {
    lamp: usize,
    on: bool,
}

impl Undoable for Lamp {
    fn try_append(&mut self, _: &Self) -> bool {
        false
    }
    fn forget(&mut self, _: IdSpan) -> bool {
        true
    }
    fn renumber(&mut self, _: &OpIdShift) {}
}

/// Each step switches one lamp of its own on. The room may refuse every operation.
#[derive(Clone, Default)]
struct Panel {
    history: History<Lamp>,
    /// Operations about each lamp that were not refused: `(id, state)`.
    ops: Vec<Vec<(u64, bool)>>,
    next: u64,
}

impl Panel {
    fn new() -> Self {
        Self {
            next: 1,
            ..Self::default()
        }
    }

    fn is_on(&self, lamp: usize) -> bool {
        self.ops[lamp].last().is_some_and(|&(_, on)| on)
    }

    fn switch(&mut self, lamp: usize, on: bool) -> IdSpan {
        let id = self.next;
        self.next += 1;
        self.ops[lamp].push((id, on));
        ids(id, 1)
    }

    fn edit(&mut self, lamps: usize, join: bool) {
        let mut parts = Vec::new();
        for _ in 0..lamps {
            self.ops.push(Vec::new());
            let lamp = self.ops.len() - 1;
            let made = self.switch(lamp, true);
            parts.push((Lamp { lamp, on: false }, made));
        }
        self.history.record(parts, join);
    }

    fn shift(&mut self, redo: bool) -> bool {
        let mut history = core::mem::take(&mut self.history);
        let revert = |undo: &Lamp| {
            let made = self.switch(undo.lamp, undo.on);
            let back = Lamp {
                on: !undo.on,
                ..*undo
            };
            Ok::<_, ()>([(back, made)])
        };
        let acted = if redo {
            history.redo(revert)
        } else {
            history.undo(revert)
        };
        self.history = history;
        acted == Ok(true)
    }

    fn refuse(&mut self, id: u64) {
        for ops in &mut self.ops {
            ops.retain(|&(op, _)| op != id);
        }
        self.history.forget(ids(id, 1));
    }

    /// Every lamp that is on can be undone, once, and the undo switches it off.
    fn check(&self) {
        let mut rest = self.clone();
        while rest.history.can_undo() {
            let before: Vec<bool> = (0..rest.ops.len()).map(|l| rest.is_on(l)).collect();
            assert!(rest.shift(false));
            let after: Vec<bool> = (0..rest.ops.len()).map(|l| rest.is_on(l)).collect();
            assert_ne!(before, after, "an undo without effect");
        }
        assert!((0..rest.ops.len()).all(|l| !rest.is_on(l)));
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
    p.shift(false); // 4, 5
    p.refuse(5);
    p.refuse(4);
    assert!(p.is_on(1) && p.is_on(2));
    assert!(!p.history.can_redo());
    p.check();
    assert!(p.shift(false));
    assert_eq!([0, 1, 2].map(|l| p.is_on(l)), [true, false, false]);
}

#[test]
fn parts_of_a_refused_undo_come_back_in_their_order() {
    let mut p = Panel::new();
    p.edit(3, false);
    p.shift(false); // 4, 5, 6
    for id in [4, 5, 6] {
        p.refuse(id);
    }
    p.shift(false);
    let last = [0, 1, 2].map(|lamp| p.ops[lamp].last().map(|&(id, _)| id));
    assert_eq!(last, [Some(9), Some(8), Some(7)]);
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
            open.extend(first..next.next);
            // The room has answered the oldest ones by then.
            let old = open.len().saturating_sub(3);
            walk(&next, moves - 1, &open[old..]);
        }
    }
    walk(&Panel::new(), 6, &[]);
}

#[test]
fn a_step_of_several_edits_loses_only_what_was_refused() {
    use nativeview_crdt::text::{TextError, TextHistory, TextUndo};
    let mut history = TextHistory::<&str>::new();
    history.record(
        [(("a", TextUndo::Remove(vec![ids(1, 4)])), ids(1, 4))],
        false,
    );
    history.record(
        [(("a", TextUndo::Remove(vec![ids(5, 1)])), ids(5, 1))],
        true,
    );
    history.forget(ids(1, 2));
    let mut undone = Vec::new();
    let acted = history.undo(|(_, undo)| {
        undone.push(undo.clone());
        Ok::<_, TextError>(None)
    });
    assert_eq!(acted, Ok(true));
    assert_eq!(undone, [TextUndo::Remove(vec![ids(3, 3)])]);
    assert!(!history.can_undo() && !history.can_redo());
}

/// A failed undo leaves what it did not get to.
#[test]
fn an_error_loses_nothing() {
    let mut p = Panel::new();
    p.edit(3, false);
    let mut left = 1;
    let mut history = p.history.clone();
    let acted = history.undo(|undo| {
        if left == 0 {
            return Err("full");
        }
        left -= 1;
        let made = p.switch(undo.lamp, undo.on);
        let back = Lamp {
            on: !undo.on,
            ..*undo
        };
        Ok([(back, made)])
    });
    assert_eq!(acted, Err("full"));
    p.history = history;
    p.check();
    assert!(p.shift(false));
    assert!((0..3).all(|l| !p.is_on(l)));
}
