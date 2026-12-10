//! [`GestureState`]: the one recognizer state machine every gesture recognizer follows (React
//! Native Gesture Handler's model).
//!
//! ```text
//! Undetermined ──► Began ──► Active ──► End ─────────┐
//!      │             │  │        └────► Cancelled ───┤ (reset to Undetermined)
//!      │             │  └────────────► Cancelled ────┤
//!      └─────────────┴──────────────► Failed ────────┘
//! ```
//!
//! Leaving `Began` or `Active` always finalizes ([`GestureTransition::finalize`]): `true` on
//! `End`, `false` on `Failed` / `Cancelled`, so visual press / drag states never leak.

use nativeview_abi::NvGesturePhase;

/// Recognizer state; discriminants equal the matching [`NvGesturePhase`] values.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GestureState {
    /// No qualifying contact yet (also the state after a reset).
    #[default]
    Undetermined = 0,
    /// A qualifying contact went down; the activation threshold is not met yet.
    Began = 1,
    /// The activation threshold was met: the gesture runs.
    Active = 2,
    /// The gesture completed.
    End = 4,
    /// The recognizer gave up before activating.
    Failed = 5,
    /// The gesture was interrupted (another gesture, a scroll, the OS, a detach).
    Cancelled = 6,
}

const _: () = {
    assert!(GestureState::Undetermined as u8 == NvGesturePhase::Undetermined as u8);
    assert!(GestureState::Began as u8 == NvGesturePhase::Began as u8);
    assert!(GestureState::Active as u8 == NvGesturePhase::Active as u8);
    assert!(GestureState::End as u8 == NvGesturePhase::End as u8);
    assert!(GestureState::Failed as u8 == NvGesturePhase::Failed as u8);
    assert!(GestureState::Cancelled as u8 == NvGesturePhase::Cancelled as u8);
};

/// One accepted state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureTransition {
    /// The state before.
    pub from: GestureState,
    /// The state after.
    pub to: GestureState,
}

impl GestureTransition {
    /// `Some(success)` when the transition leaves `Began` / `Active` (`on_finalize(success)`).
    #[inline]
    pub const fn finalize(self) -> Option<bool> {
        if self.from.is_live() && self.to.is_terminal() {
            Some(matches!(self.to, GestureState::End))
        } else {
            None
        }
    }

    /// The transition activates the gesture (`on_start` / `on_activate`).
    #[inline]
    pub const fn activates(self) -> bool {
        matches!(self.to, GestureState::Active)
    }
}

impl GestureState {
    /// `Began` or `Active`: the recognizer holds a contact.
    #[inline]
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Began | Self::Active)
    }

    /// `End`, `Failed` or `Cancelled`: only a reset follows.
    #[inline]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::End | Self::Failed | Self::Cancelled)
    }

    /// The event phase reporting this state.
    #[inline]
    pub const fn phase(self) -> NvGesturePhase {
        // Discriminants are shared (checked above): every state is a phase.
        match NvGesturePhase::try_from_u8(self as u8) {
            Some(phase) => phase,
            None => NvGesturePhase::Undetermined,
        }
    }

    /// Whether the state machine allows `self → to`.
    #[inline]
    pub const fn can_transition(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Undetermined, Self::Began | Self::Failed)
                | (Self::Began, Self::Active | Self::Failed | Self::Cancelled)
                | (Self::Active, Self::End | Self::Cancelled)
                | (Self::End | Self::Failed | Self::Cancelled, Self::Undetermined)
        )
    }

    /// Moves to `to` when allowed, returning the transition; an illegal move leaves the state
    /// unchanged and returns `None`.
    #[inline]
    pub fn transition(&mut self, to: Self) -> Option<GestureTransition> {
        if !self.can_transition(to) {
            return None;
        }
        let t = GestureTransition { from: *self, to };
        *self = to;
        Some(t)
    }

    /// Interrupts a live recognizer: `Began` / `Active` → `Cancelled` (window blur, detach,
    /// takeover); any other state is left alone.
    #[inline]
    pub fn cancel(&mut self) -> Option<GestureTransition> {
        if self.is_live() { self.transition(Self::Cancelled) } else { None }
    }

    /// Returns a terminal recognizer to `Undetermined`.
    #[inline]
    pub fn reset(&mut self) -> Option<GestureTransition> {
        if self.is_terminal() { self.transition(Self::Undetermined) } else { None }
    }
}
