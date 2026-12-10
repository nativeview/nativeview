//! Enter/exit presence motion (`AnimatePresence`).
//!
//! - [`PresenceMotion`] (`nv.res.presence` on [`crate::Motion`]) carries a node's enter spec, exit
//!   preset, and the [`ExitToken`] of a running exit. Every motion backend reads it: the native
//!   [`crate::DeclarativeMotionTickHook`], `nativeview-motion-skia`'s `MotionDriver`, and
//!   `nativeview-motion-web`'s `MotionWebSystem` (Web Animations API).
//! - Backends report a finished exit with [`settle_exit`]; [`on_exit_settled`] registers the
//!   listener. A hook loaded from `libnv_motion` reports it as a Direct-FFI push event instead
//!   ([`EXIT_SETTLED_SERVICE`]), which [`Presence`] forwards to [`settle_exit_event`].
//! - [`EnterExitPreset`] and the named presets ([`FadeIn`], [`SlideOutDown`], [`ScaleIn`], ...).
//! - With `feature = "view"`: [`Presence`] (`show`, `match_key`, `for_keyed`) keeps removed
//!   children mounted until their `.exiting(...)` animations settle, in [`PresenceMode::Sync`],
//!   [`PresenceMode::Wait`], or [`PresenceMode::PopLayout`], and returns an exiting child to its
//!   entered state when it comes back mid-exit.

mod presets;
mod resource;
mod settle;
#[cfg(feature = "view")]
mod state;
#[cfg(test)]
mod tests;
#[cfg(feature = "view")]
mod view;

pub use presets::{
    EnterExitPreset, FadeIn, FadeOut, PresetMotion, ScaleIn, ScaleOut, SlideInDown, SlideInLeft,
    SlideInRight, SlideInUp, SlideOutDown, SlideOutLeft, SlideOutRight, SlideOutUp, ZoomIn,
    ZoomOut, DEFAULT_ENTER_MS, DEFAULT_EXIT_MS, DEFAULT_SCALE, DEFAULT_SLIDE_PX,
};
pub use resource::{
    read_presence_motion, update_presence_motion, write_presence_motion, ExitToken,
    PresenceMotion, PresenceMotionView,
};
pub use settle::{
    encode_exit_settled, forget_exit, is_exit_pending, on_exit_settled, settle_exit,
    settle_exit_event, EXIT_SETTLED_EVENT, EXIT_SETTLED_SERVICE,
};
#[cfg(feature = "view")]
pub use view::{entering_modifier, exiting_modifier, Presence, PresenceMode};
