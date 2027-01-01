//! Core gesture arena (Rank 5 P5b, `docs/design/archive/pluggable-engines.md` §7): the one place that
//! decides whether a contact is a tap, a capture drag, a scroll or a long-press context menu, so
//! no host guesses slop or synthesizes `Press` itself.
//!
//! The rules are Flutter's `GestureArena`, one arena per active pointer:
//!
//! - members join on down, innermost first (the pointer stage walks the hit chain);
//! - at close, a sole non-takeover member wins;
//! - after close, the first member to accept wins at once, or the last non-takeover member
//!   standing wins once every other member rejects.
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
//! press loses `:active`). Deadlines are armed lazily on the frame clock (`GestureArenas::arm`,
//! enabled by the `physics` feature) because host event timestamps and the tick clock are different
//! clocks; `GestureArenas::demand` reports `AfterMs(min deadline)` and `Idle` without one, so idle
//! arenas cost no frames. Everything is fixed-capacity: zero heap allocations.
//!
//! Installed gesture engines (`nativeview_layout::GestureEngine`, a module recognizing taps, pans,
//! pinches and custom gestures over the same samples) share the vocabulary here: the recognizer
//! state machine ([`GestureState`]), typed input samples ([`PointerSample`], [`TrackpadSample`])
//! and lazily armed frame-clock deadlines ([`Deadline`], [`MultiDeadline`]).

#[cfg(feature = "physics")]
mod arena;
mod deadline;
mod pinch;
mod sample;
mod state;
#[cfg(all(test, feature = "physics"))]
mod tests;
#[cfg(test)]
mod tests_vocabulary;

use nativeview_abi::NodeId;

#[cfg(feature = "physics")]
pub use arena::{ArenaDecision, GestureArenas, PointerArena, MAX_ARENA_MEMBERS};
pub use deadline::{Deadline, MultiDeadline};
pub use pinch::{PinchConfig, PinchPhase, PinchSample, PinchTransformRecognizer, PinchUpdate};
pub use sample::{ContactNotice, PointerPhase, PointerSample, TrackpadGestureKind, TrackpadSample};
pub use state::{GestureState, GestureTransition};

/// The closed core recognizer set (see the module docs).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CoreRecognizer {
    /// Short press-and-release tap / click recognizer.
    #[default]
    Tap = 0,
    /// Pointer-captured drag/pan recognizer owned by an app control.
    CapturePan = 1,
    /// Native scroll-container drag recognizer.
    ScrollDrag = 2,
    /// Long-press / secondary-button context menu recognizer.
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
    /// Recognizer has neither claimed nor rejected the pointer yet.
    #[default]
    Pending,
    /// Recognizer claimed the pointer.
    Accepted,
    /// Recognizer disqualified itself from winning the arena.
    Rejected,
}

/// One arena member: a recognizer bound to the node it acts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArenaMember {
    /// Core recognizer kind competing in this arena.
    pub kind: CoreRecognizer,
    /// Tap: the hit; CapturePan: the capture owner; ScrollDrag: the hit (the scroll chain
    /// starts there); ContextMenu: the nearest listener.
    pub node: NodeId,
    /// Current arena verdict for this member.
    pub state: MemberState,
}

/// The pan axes a contact's effective `touch-action` allows (`(x, y)`).
pub type PanAxes = (bool, bool);
