//! Lazily armed frame-clock deadlines ([`Deadline`], [`MultiDeadline`]) shared by the core arenas
//! (long press) and installed gesture engines (long press, multi-tap windows, activation delays).
//!
//! Host event timestamps and the frame tick clock are different clocks, so a deadline is requested
//! as a delay and armed on the next frame ([`Deadline::arm`]); until then it demands
//! [`TickDemand::NextFrame`], afterwards [`TickDemand::AfterMs`] until it fires, and nothing
//! ([`TickDemand::Idle`]) once fired or cancelled. Fixed capacity, zero heap allocations.

use crate::ext::frame::TickDemand;

/// One lazily armed frame-clock deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Deadline {
    /// No deadline.
    #[default]
    None,
    /// Requested: fires `delay_ms` after the next [`Self::arm`].
    Unarmed {
        /// Delay from arming to firing, in milliseconds.
        delay_ms: u32,
    },
    /// Armed at frame-clock `arm_ms`; fires at `fire_ms`.
    At {
        /// Frame-clock time the deadline was armed at.
        arm_ms: u64,
        /// Frame-clock time the deadline fires at.
        fire_ms: u64,
    },
}

impl Deadline {
    /// A deadline firing `delay_ms` after it is armed.
    #[inline]
    pub const fn after(delay_ms: u32) -> Self {
        Self::Unarmed { delay_ms }
    }

    /// Requested or armed (not fired, not cancelled).
    #[inline]
    pub const fn is_pending(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Arms a requested deadline on the frame clock (`now_ms`); armed deadlines keep their time.
    #[inline]
    pub fn arm(&mut self, now_ms: u64) {
        if let Self::Unarmed { delay_ms } = *self {
            *self = Self::At { arm_ms: now_ms, fire_ms: now_ms.saturating_add(u64::from(delay_ms)) };
        }
    }

    /// The frame this deadline needs next: `NextFrame` to arm, `AfterMs` until it fires.
    #[inline]
    pub const fn demand(self, now_ms: u64) -> TickDemand {
        match self {
            Self::None => TickDemand::Idle,
            Self::Unarmed { .. } => TickDemand::NextFrame,
            Self::At { fire_ms, .. } => {
                let left = fire_ms.saturating_sub(now_ms);
                TickDemand::AfterMs(if left > u32::MAX as u64 { u32::MAX } else { left as u32 }).normalize()
            }
        }
    }

    /// Armed and due at `now_ms`.
    #[inline]
    pub const fn is_due(self, now_ms: u64) -> bool {
        matches!(self, Self::At { fire_ms, .. } if now_ms >= fire_ms)
    }

    /// Clears a due deadline, returning the frame-clock milliseconds since it was armed (to
    /// advance the event clock by the wait).
    #[inline]
    pub fn take_due(&mut self, now_ms: u64) -> Option<u64> {
        match *self {
            Self::At { arm_ms, fire_ms } if now_ms >= fire_ms => {
                *self = Self::None;
                Some(now_ms.saturating_sub(arm_ms))
            }
            _ => None,
        }
    }
}

/// A fixed table of up to `N` [`Deadline`]s keyed by caller ids (recognizer slots, pointer ids).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MultiDeadline<const N: usize> {
    ids: [u32; N],
    slots: [Deadline; N],
}

impl<const N: usize> Default for MultiDeadline<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> MultiDeadline<N> {
    /// An empty table.
    #[inline]
    pub const fn new() -> Self {
        Self { ids: [0; N], slots: [Deadline::None; N] }
    }

    #[inline]
    fn index_of(&self, id: u32) -> Option<usize> {
        (0..N).find(|&i| self.slots[i].is_pending() && self.ids[i] == id)
    }

    /// Requests deadline `id` `delay_ms` after the next arm, replacing a pending one with the same
    /// id; `false` when all `N` slots are taken by other ids.
    pub fn set(&mut self, id: u32, delay_ms: u32) -> bool {
        let Some(i) = self.index_of(id).or_else(|| (0..N).find(|&i| !self.slots[i].is_pending())) else {
            return false;
        };
        self.ids[i] = id;
        self.slots[i] = Deadline::after(delay_ms);
        true
    }

    /// Cancels deadline `id`; `true` when it was pending.
    pub fn cancel(&mut self, id: u32) -> bool {
        self.index_of(id).map(|i| self.slots[i] = Deadline::None).is_some()
    }

    /// Cancels every deadline.
    #[inline]
    pub fn clear(&mut self) {
        self.slots = [Deadline::None; N];
    }

    /// No deadline is pending.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(|d| !d.is_pending())
    }

    /// Number of pending deadlines.
    #[inline]
    pub fn len(&self) -> usize {
        self.slots.iter().filter(|d| d.is_pending()).count()
    }

    /// The pending deadline `id`.
    #[inline]
    pub fn get(&self, id: u32) -> Option<Deadline> {
        self.index_of(id).map(|i| self.slots[i])
    }

    /// Arms every requested deadline on the frame clock (`now_ms`).
    #[inline]
    pub fn arm(&mut self, now_ms: u64) {
        for d in &mut self.slots {
            d.arm(now_ms);
        }
    }

    /// The frame the table needs next (the merge of every pending deadline's demand).
    #[inline]
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        self.slots.iter().fold(TickDemand::Idle, |acc, d| acc.merge(d.demand(now_ms)))
    }

    /// Removes the earliest deadline due at `now_ms` (ties: lowest slot), returning its id and the
    /// frame-clock milliseconds since it was armed. Call until `None`.
    pub fn pop_due(&mut self, now_ms: u64) -> Option<(u32, u64)> {
        let mut best: Option<(usize, u64)> = None;
        for (i, d) in self.slots.iter().enumerate() {
            if let Deadline::At { fire_ms, .. } = *d
                && now_ms >= fire_ms
                && best.is_none_or(|(_, f)| fire_ms < f)
            {
                best = Some((i, fire_ms));
            }
        }
        let (i, _) = best?;
        self.slots[i].take_due(now_ms).map(|elapsed| (self.ids[i], elapsed))
    }
}
