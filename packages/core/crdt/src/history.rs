//! Undo and redo of one person's edits while others edit the same document and a room may refuse
//! any of them.
//!
//! Undoing a step deletes the characters it inserted and says that everything else it did is not in
//! effect ([`Say`]). From then on, undo and redo only take these statements back and let them count
//! again, so doing that a thousand times leaves no trace. An undo does not decide for others: what
//! somebody else said about the same operations stands.
//!
//! A redo means it: if somebody else has restored the text in the meantime and this person sees
//! that, it says anew that the step is in effect, and answers them. Undoing the redo takes that
//! back, so what the other one said holds again.

use std::collections::VecDeque;

use crate::hlc::{OpId, PeerId};
use crate::ranges::IdSet;
use crate::records::CrdtRecord;
use crate::says::{About, Says, Slot};
use crate::text::{IdSpan, TextOp, push_span};

/// Steps a [`History`] keeps.
const MAX_STEPS: usize = 1_000;
/// Undos and redos of one step a [`History`] can still put back when the room refuses them.
const MAX_SHIFTS: usize = 1_000;

/// What a [`History`] acts on: a document of one peer.
pub trait UndoTarget {
    /// Why an operation could not be made.
    type Error;
    /// Whose edits the history holds.
    fn peer(&self) -> PeerId;
    /// All statements of the document.
    fn says(&self) -> &Says;
    /// Whether everything in `about` is exactly as somebody wants it who says `on`, and nobody
    /// disagrees.
    fn holds(&self, about: &About, on: bool) -> bool;
    /// Deletes the characters of the text `slot` among `chars` that exist, whether or not somebody
    /// else has deleted them. Returns the operation, or `None` when there are none.
    fn delete(&mut self, slot: Slot, chars: &[IdSpan]) -> Result<Option<OpId>, Self::Error>;
    /// Makes a statement.
    fn say(
        &mut self,
        on: bool,
        about: Vec<About>,
        answers: Vec<IdSpan>,
    ) -> Result<OpId, Self::Error>;
    /// Takes an own statement back, or lets it count again.
    fn unsay(&mut self, say: OpId, taken: bool) -> Result<OpId, Self::Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    /// In effect; it can be undone.
    Done,
    Undone,
}

/// Why an own statement was made, and so on which side of the step it counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    /// It was the edit, for example the choice of a version.
    Edit,
    /// It says that the operations of the step are not in effect.
    Undo,
    /// It repeats the edit against somebody who has said otherwise since.
    Redo,
}

/// What a user did in one go. Fill it with [`Self::add`].
#[derive(Debug, Clone, Default)]
pub struct Step {
    inserted: Vec<(Slot, IdSpan)>,
    /// Deletes, formatting, and entries of lists.
    made: Vec<(Slot, IdSpan)>,
    said: Vec<(OpId, Reason)>,
    /// Deletes of what was inserted, made by the first undo.
    removed: Vec<(Slot, IdSpan)>,
}

fn add_ops(list: &mut Vec<(Slot, IdSpan)>, slot: Slot, ops: IdSpan) {
    if let Some((last, span)) = list.last_mut()
        && *last == slot
        && span.id.peer == ops.id.peer
        && span.id.seq + u64::from(span.len) == ops.id.seq
        && let Some(len) = span.len.checked_add(ops.len)
    {
        span.len = len;
        return;
    }
    list.push((slot, ops));
}

/// The same operations by slot.
fn about(list: &[(Slot, IdSpan)]) -> Vec<About> {
    let mut list = list.to_vec();
    list.sort_by_key(|(slot, ops)| (*slot, ops.id.peer.0, ops.id.seq));
    let mut out: Vec<About> = Vec::new();
    for (slot, span) in list {
        match out.last_mut() {
            Some(about) if about.slot == slot => push_span(&mut about.ops, span),
            _ => out.push(About {
                slot,
                ops: vec![span],
                chars: Vec::new(),
            }),
        }
    }
    out
}

impl Step {
    /// Adds an operation of this user. Those that cannot be undone, like writing a register, are
    /// left out.
    pub fn add(&mut self, record: &CrdtRecord) {
        match record {
            CrdtRecord::Text {
                namespace,
                text_id,
                op,
            } => {
                let slot = Slot {
                    namespace: *namespace,
                    entity: *text_id,
                };
                match op {
                    TextOp::Insert { .. } => add_ops(&mut self.inserted, slot, op.op_ids()),
                    TextOp::Delete { .. } | TextOp::Mark { .. } => {
                        add_ops(&mut self.made, slot, op.op_ids());
                    }
                    TextOp::Fill { .. } => {}
                }
            }
            CrdtRecord::RgaInsert {
                namespace, list_id, ..
            } => {
                let slot = Slot {
                    namespace: *namespace,
                    entity: *list_id,
                };
                self.add_entries(slot, record.op_ids());
            }
            CrdtRecord::Say(say) => self.said.push((say.op, Reason::Edit)),
            _ => {}
        }
    }

    /// Adds entries this user put into the list `slot`.
    pub fn add_entries(&mut self, slot: Slot, entries: IdSpan) {
        add_ops(&mut self.made, slot, entries);
    }

    /// Whether a statement was part of the edit.
    fn has_said(&self) -> bool {
        self.said.iter().any(|(_, reason)| *reason == Reason::Edit)
    }

    /// Whether there is nothing to undo.
    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty() && self.made.is_empty() && !self.has_said()
    }

    /// Combines another step's operations into this step so both undo and redo together.
    pub fn append(&mut self, next: Self) {
        for (slot, ops) in next.inserted {
            add_ops(&mut self.inserted, slot, ops);
        }
        for (slot, ops) in next.made {
            add_ops(&mut self.made, slot, ops);
        }
        self.said.extend(next.said);
    }

    fn forget(&mut self, refused: &IdSet) {
        for list in [&mut self.inserted, &mut self.made, &mut self.removed] {
            let left = core::mem::take(list).into_iter();
            *list = left
                .flat_map(|(slot, ops)| refused.outside(ops).into_iter().map(move |o| (slot, o)))
                .collect();
        }
        self.said
            .retain(|(say, _)| refused.within(IdSpan::new(*say, 1)).next().is_none());
    }

    /// Lets every own statement count that belongs to `side`, and takes the others back.
    fn turn<T: UndoTarget>(
        &self,
        side: Side,
        doc: &mut T,
        by: &mut Vec<IdSpan>,
    ) -> Result<(), T::Error> {
        for &(say, reason) in &self.said {
            let counts = (reason == Reason::Undo) == (side == Side::Undone);
            if doc.says().is_taken_back(say) == counts {
                push_span(by, IdSpan::new(doc.unsay(say, !counts)?, 1));
            }
        }
        Ok(())
    }

    fn undo<T: UndoTarget>(&mut self, doc: &mut T, by: &mut Vec<IdSpan>) -> Result<(), T::Error> {
        self.turn(Side::Undone, doc, by)?;
        if self.removed.is_empty() {
            for About { slot, ops, .. } in about(&self.inserted) {
                if let Some(op) = doc.delete(slot, &ops)? {
                    push_span(by, IdSpan::new(op, 1));
                    self.removed.push((slot, IdSpan::new(op, 1)));
                }
            }
        }
        let is_said = self.said.iter().any(|(_, reason)| *reason == Reason::Undo);
        if !is_said && !self.made.is_empty() {
            let about = about(&self.made);
            let own = doc.says().counting(&about, Some(doc.peer()));
            let op = doc.say(false, about, own)?;
            push_span(by, IdSpan::new(op, 1));
            self.said.push((op, Reason::Undo));
        }
        Ok(())
    }

    fn redo<T: UndoTarget>(&mut self, doc: &mut T, by: &mut Vec<IdSpan>) -> Result<(), T::Error> {
        self.turn(Side::Done, doc, by)?;
        // Proposed operations stay inactive when redone (returning to `Open` via `turn` above);
        // only non-proposed operations need a `Say(On)` if somebody turned them off since.
        let non_proposed: Vec<(Slot, IdSpan)> = self
            .made
            .iter()
            .copied()
            .filter(|(_, ops)| !doc.says().is_proposed(ops.id))
            .collect();
        let mut goals = vec![(true, about(&non_proposed)), (false, about(&self.removed))];
        for (say, reason) in &self.said {
            if *reason == Reason::Edit
                && let Some(say) = doc.says().get(*say)
            {
                goals.push((say.on, say.about.clone()));
            }
        }
        for (on, mut about) in goals {
            about.retain(|about| !doc.holds(about, on));
            if about.is_empty() {
                continue;
            }
            let known = doc.says().counting(&about, None);
            let op = doc.say(on, about, known)?;
            push_span(by, IdSpan::new(op, 1));
            self.said.push((op, Reason::Redo));
        }
        Ok(())
    }
}

/// A step with the undos and redos of it.
#[derive(Debug, Clone)]
struct Past {
    /// Grows from step to step. It stays while the step is undone and redone.
    number: u64,
    step: Step,
    /// Where the step stood before `shifts`.
    first: Side,
    /// The latest undos and redos with the operations that made them. The room may refuse any.
    shifts: VecDeque<(Side, Vec<IdSpan>)>,
}

impl Past {
    fn side(&self) -> Side {
        self.shifts.back().map_or(self.first, |(side, _)| *side)
    }

    fn forget(&mut self, refused: &IdSet) {
        let is_refused = |ops: IdSpan| refused.within(ops).next().is_some();
        let undone = self.step.said.iter().filter(|(_, reason)| *reason == Reason::Undo);
        let undone = undone.map(|(say, _)| IdSpan::new(*say, 1));
        let mut undone = undone.chain(self.step.removed.iter().map(|(_, ops)| *ops));
        if undone.any(is_refused) {
            // All later undos and redos only took this one back or let it count again.
            self.step.said.retain(|(_, reason)| *reason == Reason::Edit);
            self.step.removed.clear();
            self.shifts.clear();
            self.first = Side::Done;
        }
        self.step.forget(refused);
        // One undo is one unit, so all of it was refused or nothing.
        self.shifts.retain(|(_, by)| {
            let mut ids = by.iter().flat_map(|ids| refused.within(*ids));
            ids.next().is_none()
        });
    }
}

/// Undo and redo stacks over all texts and lists of one document.
#[derive(Debug, Clone, Default)]
pub struct History {
    /// Ascending by number.
    undo: Vec<Past>,
    /// Descending by number.
    redo: Vec<Past>,
    /// Undone steps that cannot be redone any more, because the user has done something else since.
    /// They count again if the room refuses the undo.
    left: VecDeque<Past>,
    /// Number of the next step.
    next: u64,
    /// Steps before this one cannot be redone any more.
    redo_from: u64,
    /// The last thing that happened was an edit, so the next one may join it.
    open: bool,
}

impl History {
    /// Creates an empty history.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records what the user did. With `join`, one undo reverts it together with the edit right
    /// before; an undo or a refusal in between begins a new step.
    pub fn record(&mut self, step: Step, join: bool) {
        if step.is_empty() {
            return;
        }
        for past in self.redo.drain(..) {
            if self.left.len() == MAX_STEPS {
                self.left.pop_front();
            }
            self.left.push_back(past);
        }
        self.redo_from = self.next;
        if join
            && self.open
            && let Some(last) = self.undo.last_mut()
        {
            last.step.append(step);
            return;
        }
        if self.undo.len() == MAX_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(Past {
            number: self.next,
            step,
            first: Side::Done,
            shifts: VecDeque::new(),
        });
        self.next += 1;
        self.open = true;
    }

    /// Records a single [`CrdtRecord`] without allocating a temporary [`Step`] when joining onto
    /// the current open typing step.
    pub fn record_op(&mut self, record: &CrdtRecord, join: bool) {
        if join
            && self.open
            && let Some(last) = self.undo.last_mut()
        {
            for past in self.redo.drain(..) {
                if self.left.len() == MAX_STEPS {
                    self.left.pop_front();
                }
                self.left.push_back(past);
            }
            self.redo_from = self.next;
            last.step.add(record);
            return;
        }
        let mut step = Step::default();
        step.add(record);
        self.record(step, join);
    }

    /// Returns `true` when there is something to undo.
    #[inline]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Returns `true` when there is something to redo.
    #[inline]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The room refused the operations `ids`. An edit made by them leaves the history. An undo or
    /// redo made by them did not happen: the step is back where it was.
    pub fn forget(&mut self, ids: IdSpan) {
        let refused: IdSet = [ids].iter().collect();
        let touches = |past: &Past| {
            let step = &past.step;
            let lists = [&step.inserted, &step.made, &step.removed].into_iter();
            let ops = lists.flatten().map(|(_, ops)| *ops);
            let ops = ops.chain(step.said.iter().map(|(say, _)| IdSpan::new(*say, 1)));
            let ops = ops.chain(past.shifts.iter().flat_map(|(_, by)| by.iter().copied()));
            ops.into_iter()
                .any(|ops| refused.within(ops).next().is_some())
        };
        if self.undo.last().is_some_and(touches) {
            self.open = false;
        }
        let mut all = core::mem::take(&mut self.undo);
        all.append(&mut self.redo);
        all.extend(core::mem::take(&mut self.left));
        for mut past in all {
            if touches(&past) {
                past.forget(&refused);
                if past.step.is_empty() {
                    continue;
                }
            }
            match past.side() {
                Side::Done => self.undo.push(past),
                Side::Undone if past.number < self.redo_from => self.left.push_back(past),
                Side::Undone => self.redo.push(past),
            }
        }
        self.undo.sort_by_key(|past| past.number);
        self.redo
            .sort_by_key(|past| core::cmp::Reverse(past.number));
    }

    /// Reverts the latest step in `doc`.
    ///
    /// One call is one step, also when nothing visible comes of it (someone else may have deleted
    /// the text as well): going on to an older edit would undo something the user did not mean.
    /// Returns `false` when there was nothing to undo. All it does has to count as a whole: after an
    /// error, the caller takes back what was done, and the step is where it was.
    pub fn undo<T: UndoTarget>(&mut self, doc: &mut T) -> Result<bool, T::Error> {
        self.shift(Side::Undone, doc)
    }

    /// Reverts the latest undo. See [`Self::undo`].
    pub fn redo<T: UndoTarget>(&mut self, doc: &mut T) -> Result<bool, T::Error> {
        self.shift(Side::Done, doc)
    }

    fn shift<T: UndoTarget>(&mut self, to: Side, doc: &mut T) -> Result<bool, T::Error> {
        let (from, onto) = match to {
            Side::Undone => (&mut self.undo, &mut self.redo),
            Side::Done => (&mut self.redo, &mut self.undo),
        };
        let Some(past) = from.last() else {
            return Ok(false);
        };
        let mut past = past.clone();
        let mut by = Vec::new();
        match to {
            Side::Undone => past.step.undo(doc, &mut by)?,
            Side::Done => past.step.redo(doc, &mut by)?,
        }
        self.open = false;
        if past.shifts.len() == MAX_SHIFTS
            && let Some((side, _)) = past.shifts.pop_front()
        {
            past.first = side;
        }
        past.shifts.push_back((to, by));
        from.pop();
        onto.push(past);
        Ok(true)
    }
}
