//! [`OwedClick`]: the `click` a browser derives from a contact after its release, which a gesture
//! that claimed the contact swallows so that a finished drag never presses anything.

use nativeview_abi::TimestampUs;
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::Deadline;
use nativeview_engine::tracker::PointerKey;

/// How long after the release its click can still come. A mouse clicks with the release; after a
/// touch, browsers that zoom on a double tap first wait up to 350 ms for the second one. Many
/// releases make no click at all: of a touch that moved, or over another node than the press.
pub(crate) const DERIVED_CLICK_MS: u32 = 400;

/// See the module docs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum OwedClick {
    /// No gesture claimed a contact.
    #[default]
    None,
    /// The claimed contact is down.
    Held(PointerKey),
    /// It lifted: its click comes before the deadline or never.
    Lifted(Deadline),
}

impl OwedClick {
    /// The claimed contact lifted at `timestamp`.
    pub fn lifted(timestamp: TimestampUs) -> Self {
        let mut deadline = Deadline::after(DERIVED_CLICK_MS);
        deadline.arm(timestamp.0 / 1_000);
        Self::Lifted(deadline)
    }

    /// Contact `key` lifted at `timestamp`.
    pub fn lift(&mut self, key: PointerKey, timestamp: TimestampUs) {
        if self.is_held_by(key) {
            *self = Self::lifted(timestamp);
        }
    }

    /// `key` is claimed and down.
    pub fn is_held_by(&self, key: PointerKey) -> bool {
        *self == Self::Held(key)
    }

    /// A click may still come.
    pub fn is_owed(&self) -> bool {
        *self != Self::None
    }

    /// Stops waiting; returns whether a click was still owed.
    pub fn take(&mut self) -> bool {
        std::mem::take(self).is_owed()
    }

    /// Stops waiting once the deadline has passed.
    pub fn tick(&mut self, now_ms: u64) {
        if matches!(self, Self::Lifted(deadline) if deadline.is_due(now_ms)) {
            *self = Self::None;
        }
    }

    /// The tick the deadline needs.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        match self {
            Self::Lifted(deadline) => deadline.demand(now_ms),
            Self::None | Self::Held(_) => TickDemand::Idle,
        }
    }
}
