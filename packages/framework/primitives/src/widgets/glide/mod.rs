//! Universal geometry-agnostic gliding indicator primitive (`glide::{Scope, Target, Indicator}`).
//!
//! Provides a single shared factorization for sliding selection pills, magnetic hover highlights,
//! tab underlines, vertical accent bars, nested tree-row glides, and 2D grid spotlights built
//! directly on the engine's cross-platform `anchor-fill` pipeline (`Responsive::anchor_name` /
//! `anchor_target` / `anchor_scope_all` + declarative spring transitions).
//!
//! Every subtle interaction edge case is handled once in [`GlideTrackState`]:
//! - Cold appear snaps directly to the target and fades in (zero fly-in from `(0, 0)` or stale
//!   prior positions).
//! - Warm sibling moves (including across narrow layout gaps and within `warm_window_ms`) glide
//!   smoothly with velocity-preserving spring physics.
//! - Pointer exit retains the last anchor while fading out in place (zero teleport mid-fade),
//!   and hides cleanly if that target unmounts.
//! - Touch contacts never trigger sticky hover highlights; `prefers-reduced-motion` snaps cleanly.

pub(crate) mod context;
mod state;
mod view;

pub use context::{GlideGroupContext, glide_target_mod, glide_target_mod_visible, use_glide_group};
pub use state::{
    DEFAULT_GLIDE_FADE_MS, DEFAULT_GLIDE_LEAVE_GRACE_MS, DEFAULT_GLIDE_WARM_WINDOW_MS, GlideFit,
    GlideMotion, GlidePhase, GlideSnapshot, GlideSource, GlideTrackState, GlideTransitionKind,
    glide_anchor_name, is_glide_hover_pointer, resolve_glide_source, write_glide_anchor_name,
};
pub use view::{Indicator, Scope, Target};
