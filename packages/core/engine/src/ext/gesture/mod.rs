//! Core gesture arena (Rank 5 P5b, `docs/design/pluggable-engines.md` §7): the one place that
//! decides whether a contact is a tap, a capture drag, a scroll or a long-press context menu, so
//! no host guesses slop or synthesizes `Press` itself.
//!
//! The rules are Flutter's `GestureArena`, one arena per active pointer:
//!
//! - members join on down, innermost first (the pointer stage walks the hit chain);
//! - a member that accepts while the arena is still open becomes the *eager* winner, applied when
//!   the arena closes; a member that accepts after close wins at once;
//! - after close, the last member standing wins (every other member rejected);
//! - on up, an unresolved arena is swept: its first (innermost) live member wins.
//!
//! The recognizer set is closed ([`CoreRecognizer`], dispatched by `match`, no `Box<dyn>` until a
//! module brings two consumers). Their behavior:
//!
//! - **Tap**: the W3C click of the primary pointer. A touch / pen contact that travels past the
//!   touch slop stops being a tap (also after winning, Flutter's post-accept slop); a mouse never
//!   does (W3C: a release on the press chain clicks).
//! - **CapturePan**: a `capture_on_primary_down` owner (`touch-action: none`). It is the sole
//!   member and wins at close, so nothing ever takes its pointer over.
//! - **ScrollDrag**: touch / pen over a scroll container whose effective `touch-action` allows a
//!   pan. At the slop it asks the scene once whether the scroll chain can consume the dominant
//!   axis (no mid-gesture re-arbitration) and accepts or rejects.
//! - **ContextMenu**: touch / pen under a `ContextMenu` listener. It accepts when its long-press
//!   deadline passes before the slop or the release.
//!
//! [`CoreRecognizer::takes_over`] winners take the pointer from the app (W3C `pointercancel`, the
//! press loses `:active`). Deadlines are armed lazily on the frame clock ([`GestureArenas::arm`])
//! because host event timestamps and the tick clock are different clocks; [`GestureArenas::demand`]
//! reports `AfterMs(min deadline)` and `Idle` without one, so idle arenas cost no frames.
//! Everything is fixed-capacity: zero heap allocations.

mod arena;
#[cfg(test)]
mod tests;

use nativeview_abi::NodeId;

pub use arena::{ArenaDecision, GestureArenas, PointerArena, MAX_ARENA_MEMBERS};

/// The closed core recognizer set (see the module docs).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CoreRecognizer {
    #[default]
    Tap = 0,
    CapturePan = 1,
    ScrollDrag = 2,
    ContextMenu = 3,
}

impl CoreRecognizer {
    /// Winning takes the pointer from the app: W3C `pointercancel` to the pressed targets and the
    /// press loses `:active`.
    #[inline]
    pub const fn takes_over(self) -> bool {
        matches!(self, Self::ScrollDrag | Self::ContextMenu)
    }
}

/// A member's verdict so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberState {
    #[default]
    Pending,
    Accepted,
    Rejected,
}

/// One arena member: a recognizer bound to the node it acts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArenaMember {
    pub kind: CoreRecognizer,
    /// Tap: the hit; CapturePan: the capture owner; ScrollDrag: the hit (the scroll chain
    /// starts there); ContextMenu: the nearest listener.
    pub node: NodeId,
    pub state: MemberState,
}

/// The pan axes a contact's effective `touch-action` allows (`(x, y)`).
pub type PanAxes = (bool, bool);
