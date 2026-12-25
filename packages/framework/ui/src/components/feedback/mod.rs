//! User feedback components: error boundaries, toasts, and tooltips.

#[cfg(feature = "button")]
pub mod error_boundary;
#[cfg(feature = "overlays")]
pub mod island_toast;
#[cfg(feature = "overlays")]
pub mod toast;
pub mod tooltip;
pub mod tooltip_trigger;
