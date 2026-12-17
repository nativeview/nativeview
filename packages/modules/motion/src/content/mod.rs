//! Content transitions: how a text animates when its content changes (SwiftUI
//! `.contentTransition`, NumberFlow).
//!
//! - [`ContentTransition`]: what animates ([`ContentTransitionKind::Numeric`] rolls changed
//!   digits, [`ContentTransitionKind::Interpolate`] fades changed characters in place,
//!   [`ContentTransitionKind::Opacity`] cross-fades the whole text) and its spring or curve
//!   timing and stagger.
//! - [`GlyphDiff`]: aligns the grapheme clusters of successive texts into stable slots (kept,
//!   replaced, inserted, removed); numbers align by place value.
//! - With `feature = "view"`: [`TransitionText`], the text view that animates each change from
//!   the diff with `Presence`, enter/exit poses, and FLIP layout, on every host.

mod diff;
mod spec;
#[cfg(test)]
mod tests;
#[cfg(feature = "view")]
mod view;

pub use diff::{counts_up, needs_whole_slot, GlyphDiff, GlyphSlot, SlotAlignment, SlotChange, SlotId, MAX_ALIGNED_GRAPHEMES};
pub use spec::{
    ContentTransition, ContentTransitionKind, NumericDirection, DEFAULT_CONTENT_DURATION_MS,
    DEFAULT_CONTENT_STAGGER_MS,
};
#[cfg(feature = "view")]
pub use view::TransitionText;
