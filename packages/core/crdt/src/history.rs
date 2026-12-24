//! Undo and redo of one person's edits while others edit the same document and a room may refuse
//! any of them.
//!
//! What an entry reverts is up to its type ([`Undoable`]): one text, several, or a structure on
//! top of them. The history knows which operations made an entry. If the room refuses an edit, the
//! edit leaves the history. If it refuses an undo, the edit is still in effect, so it is the
//! user's to undo again.

use std::collections::VecDeque;

use crate::ranges::{IdSet, OpIdShift};
use crate::text::IdSpan;

/// Steps a [`History`] keeps.
const MAX_STEPS: usize = 1_000;
/// Undone and redone entries a [`History`] can still put back when the room refuses that.
const MAX_REPLACED: usize = 1_000;

/// Reverts one edit.
pub trait Undoable {
    /// Joins `next`, a later edit that is always undone together with this one. Returns `false`
    /// and changes nothing when both stay separate.
    fn try_append(&mut self, next: &Self) -> bool;
    /// Drops everything about the refused operations `ids`. Returns `false` when nothing is left to
    /// revert.
    fn forget(&mut self, ids: IdSpan) -> bool;
    /// Follows operations that got other ids before anyone else saw them.
    fn renumber(&mut self, shift: &OpIdShift);
}

#[derive(Debug, Clone)]
struct Part<E> {
    entry: E,
    /// The operations that made what `entry` reverts.
    by: Vec<IdSpan>,
}

/// What the user did in one go. It keeps its number while it is undone and redone.
#[derive(Debug, Clone)]
struct Step<E> {
    number: u64,
    /// First to last.
    parts: Vec<Part<E>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Undo,
    Redo,
}

/// A part that was undone or redone, for the case that the room refuses that.
#[derive(Debug, Clone)]
struct Replaced<E> {
    number: u64,
    /// Where it was.
    side: Side,
    part: Part<E>,
    /// The operations that reverted it.
    by: Vec<IdSpan>,
}

/// Undo and redo stacks. Ids of operations are unique in everything one history covers.
#[derive(Debug, Clone)]
pub struct History<E> {
    /// Ascending by number.
    undo: Vec<Step<E>>,
    /// Descending by number.
    redo: Vec<Step<E>>,
    replaced: VecDeque<Replaced<E>>,
    /// Number of the next step.
    next: u64,
    /// Steps before this one cannot be redone any more.
    redo_from: u64,
    /// The last thing that happened was an edit, so the next one may join it.
    open: bool,
}

impl<E> Default for History<E> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            replaced: VecDeque::new(),
            next: 0,
            redo_from: 0,
            open: false,
        }
    }
}

fn touches(a: &[IdSpan], b: IdSpan) -> bool {
    let own: IdSet = a.iter().collect();
    own.within(b).next().is_some()
}

impl<E: Undoable> Part<E> {
    fn forget(&mut self, ids: IdSpan) -> bool {
        if touches(&self.by, ids) {
            let refused: IdSet = [ids].iter().collect();
            self.by = self.by.iter().flat_map(|&s| refused.outside(s)).collect();
            if self.by.is_empty() {
                return false;
            }
        }
        self.entry.forget(ids)
    }

    fn renumber(&mut self, shift: &OpIdShift) {
        self.entry.renumber(shift);
        shift.spans(&mut self.by);
    }
}

impl<E: Undoable> History<E> {
    /// Creates an empty history.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a local edit: what reverts its parts, first to last, and the operations that made
    /// them. With `join`, one undo reverts it together with the edit right before; an undo or a
    /// refusal in between begins a new step.
    pub fn record(&mut self, parts: impl IntoIterator<Item = (E, IdSpan)>, join: bool) {
        let mut parts = parts.into_iter().peekable();
        if parts.peek().is_none() {
            return;
        }
        self.redo.clear();
        self.redo_from = self.next;
        if !(join && self.open) || self.undo.is_empty() {
            if self.undo.len() == MAX_STEPS {
                self.undo.remove(0);
            }
            self.undo.push(Step {
                number: self.next,
                parts: Vec::new(),
            });
            self.next += 1;
        }
        self.open = true;
        let Some(step) = self.undo.last_mut() else {
            return;
        };
        for (entry, ids) in parts {
            // Typing on: keep one entry per run instead of one per keystroke.
            if let Some(last) = step.parts.last_mut()
                && last.entry.try_append(&entry)
            {
                match last.by.last_mut() {
                    Some(by) if by.last().seq + 1 == ids.id.seq && by.id.peer == ids.id.peer => {
                        by.len += ids.len;
                    }
                    _ => last.by.push(ids),
                }
                continue;
            }
            let by = vec![ids];
            step.parts.push(Part { entry, by });
        }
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
    /// redo made by them did not happen: what it reverted is back where it was.
    pub fn forget(&mut self, ids: IdSpan) {
        while let Some(at) = self.replaced.iter().position(|r| touches(&r.by, ids)) {
            let Some(refused) = self.replaced.remove(at) else {
                break;
            };
            self.put_back(refused);
        }
        self.replaced.retain_mut(|r| r.part.forget(ids));
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain_mut(|step| {
                let before = step.parts.len();
                step.parts.retain_mut(|part| part.forget(ids));
                self.open &= step.parts.len() == before;
                !step.parts.is_empty()
            });
        }
    }

    fn put_back(&mut self, refused: Replaced<E>) {
        let Replaced {
            number,
            side,
            part,
            by,
        } = refused;
        self.open = false;
        // What reverts the refused operation may itself have been undone or redone since.
        let later = self.replaced.iter_mut();
        let mut later = later.filter(|r| by.iter().any(|&ids| touches(&r.part.by, ids)));
        if let Some(later) = later.next() {
            later.part = part;
            later.side = side;
            return;
        }
        let stack = match side {
            Side::Undo => &mut self.undo,
            Side::Redo if number < self.redo_from => return,
            Side::Redo => &mut self.redo,
        };
        let at = stack.partition_point(|step| match side {
            Side::Undo => step.number < number,
            Side::Redo => step.number > number,
        });
        // Parts are reverted from the last to the first, so they come back in that order.
        match stack.get_mut(at) {
            Some(step) if step.number == number => step.parts.insert(0, part),
            _ => stack.insert(
                at,
                Step {
                    number,
                    parts: vec![part],
                },
            ),
        }
    }

    /// Follows operations that got other ids before anyone else saw them.
    pub fn renumber(&mut self, shift: &OpIdShift) {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        steps
            .flat_map(|step| &mut step.parts)
            .for_each(|part| part.renumber(shift));
        for replaced in &mut self.replaced {
            replaced.part.renumber(shift);
            shift.spans(&mut replaced.by);
        }
    }

    /// Reverts the latest step. `revert` applies one entry and returns what reverts that again, with
    /// the operations it made.
    ///
    /// One call is one step, also when nothing visible comes of it (someone else may have deleted
    /// the text as well): going on to an older edit would undo something the user did not mean.
    /// Returns `false` when there was nothing to undo. After an error, what was not reverted can
    /// still be undone.
    pub fn undo<Made, Error>(
        &mut self,
        revert: impl FnMut(&E) -> Result<Made, Error>,
    ) -> Result<bool, Error>
    where
        Made: IntoIterator<Item = (E, IdSpan)>,
    {
        self.shift(Side::Undo, revert)
    }

    /// Reverts the latest undo. See [`Self::undo`].
    pub fn redo<Made, Error>(
        &mut self,
        revert: impl FnMut(&E) -> Result<Made, Error>,
    ) -> Result<bool, Error>
    where
        Made: IntoIterator<Item = (E, IdSpan)>,
    {
        self.shift(Side::Redo, revert)
    }

    fn shift<Made, Error>(
        &mut self,
        side: Side,
        mut revert: impl FnMut(&E) -> Result<Made, Error>,
    ) -> Result<bool, Error>
    where
        Made: IntoIterator<Item = (E, IdSpan)>,
    {
        let (from, to) = match side {
            Side::Undo => (&mut self.undo, &mut self.redo),
            Side::Redo => (&mut self.redo, &mut self.undo),
        };
        let Some(Step { number, mut parts }) = from.pop() else {
            return Ok(false);
        };
        self.open = false;
        let mut inverse: Vec<Part<E>> = Vec::with_capacity(parts.len());
        let mut outcome = Ok(true);
        while let Some(part) = parts.pop() {
            let made = match revert(&part.entry) {
                Ok(made) => made,
                Err(error) => {
                    parts.push(part);
                    outcome = Err(error);
                    break;
                }
            };
            let first = inverse.len();
            inverse.extend(made.into_iter().map(|(entry, ids)| Part {
                entry,
                by: vec![ids],
            }));
            let by: Vec<IdSpan> = inverse[first..].iter().flat_map(|p| p.by.clone()).collect();
            if by.is_empty() {
                continue;
            }
            if self.replaced.len() == MAX_REPLACED {
                self.replaced.pop_front();
            }
            self.replaced.push_back(Replaced {
                number,
                side,
                part,
                by,
            });
        }
        if !parts.is_empty() {
            from.push(Step { number, parts });
        }
        if !inverse.is_empty() {
            to.push(Step {
                number,
                parts: inverse,
            });
        }
        outcome
    }
}
