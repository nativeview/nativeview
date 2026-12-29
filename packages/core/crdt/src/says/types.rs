//! Value types for statements about operations.

use crate::hlc::OpId;
use crate::text::{IdSpan, TextError, validate_spans};

/// A slot of a document: one text or one list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot {
    /// Logical namespace ID.
    pub namespace: u16,
    /// Text or list identifier.
    pub entity: u64,
}

/// Operations in one slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct About {
    /// The slot.
    pub slot: Slot,
    /// Deletes and formatting of a text, or entries of a list.
    pub ops: Vec<IdSpan>,
    /// Limits this to some of the characters the deletes name. Empty = all of them.
    pub chars: Vec<IdSpan>,
}

/// Says whether operations are in effect. See the [module docs](super).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Say {
    /// Operation id. Its peer is who says it.
    pub op: OpId,
    /// In effect or not.
    pub on: bool,
    /// What it is about. Every slot once.
    pub about: Vec<About>,
    /// Statements about the same operations that this one replaces.
    pub answers: Vec<IdSpan>,
}

/// Takes an own [`Say`] back, or lets it count again. The latest one about a statement counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsay {
    /// Operation id.
    pub op: OpId,
    /// The statement, by the same author.
    pub say: OpId,
    /// `false` lets it count again.
    pub taken: bool,
}

impl Say {
    /// Checks everything that does not depend on the state of a replica.
    pub fn validate(&self) -> Result<(), TextError> {
        let own = IdSpan::new(self.op, 1);
        own.validate()?;
        validate_spans(own, &self.answers)?;
        let later = |s: &IdSpan| s.id.peer == self.op.peer && s.last().seq > self.op.seq;
        if self.answers.iter().any(later) {
            return Err(TextError::InvalidOp("a statement answers a later one"));
        }
        if self.about.is_empty() || self.about.iter().any(|a| a.ops.is_empty()) {
            return Err(TextError::InvalidOp("a statement about nothing"));
        }
        if !self.about.is_sorted_by(|a, b| a.slot < b.slot) {
            return Err(TextError::InvalidOp("a statement lists a slot twice"));
        }
        for about in &self.about {
            validate_spans(own, &about.ops)?;
            validate_spans(own, &about.chars)?;
            if about.ops.iter().any(later) {
                return Err(TextError::InvalidOp("a statement about a later operation"));
            }
        }
        Ok(())
    }

    /// Bytes held by its lists.
    pub fn heap_bytes(&self) -> usize {
        let spans = |spans: &[IdSpan]| core::mem::size_of_val(spans);
        let about = self.about.iter();
        let about = about.map(|a| size_of::<About>() + spans(&a.ops) + spans(&a.chars));
        spans(&self.answers) + about.sum::<usize>()
    }

    /// Whether it is about the operation `op` in `slot`, for the characters around `char` if given.
    pub(super) fn covers(&self, slot: Slot, char: Option<OpId>) -> bool {
        let Some(char) = char else {
            return true;
        };
        let about = self.about.iter().find(|a| a.slot == slot);
        about.is_some_and(|a| a.chars.is_empty() || a.chars.iter().any(|c| c.contains(char)))
    }
}

impl Unsay {
    /// Checks everything that does not depend on the state of a replica.
    pub fn validate(&self) -> Result<(), TextError> {
        IdSpan::new(self.op, 1).validate()?;
        IdSpan::new(self.say, 1).validate()?;
        if self.say.peer != self.op.peer || self.say.seq >= self.op.seq {
            return Err(TextError::InvalidOp("only an own statement can be taken back"));
        }
        Ok(())
    }
}

/// What holds for an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stand {
    /// Nobody has said anything.
    #[default]
    Unsaid,
    /// Everybody whose statement stands says that it is in effect.
    On,
    /// Everybody whose statement stands says that it is not.
    Off,
    /// They disagree.
    Contested,
}

impl Stand {
    /// Whether the operation has an effect when it is not in a proposed unit.
    #[inline]
    pub const fn is_on(self) -> bool {
        matches!(self, Self::Unsaid | Self::On)
    }

    /// Whether the operation has an effect, given whether it belongs to a proposed unit.
    #[inline]
    pub const fn is_on_when(self, proposed: bool) -> bool {
        match self {
            Self::On => true,
            Self::Unsaid => !proposed,
            Self::Off | Self::Contested => false,
        }
    }

    /// Whether this is exactly what somebody wants who says `on`.
    #[inline]
    pub(super) const fn is_when(self, on: bool, proposed: bool) -> bool {
        match self {
            Self::On => on,
            Self::Off => !on,
            Self::Unsaid => on != proposed,
            Self::Contested => false,
        }
    }
}
