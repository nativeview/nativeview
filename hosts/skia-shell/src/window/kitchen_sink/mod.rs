//! Skia `DesktopSession` end-to-end tests on the real `KitchenSinkApp`: shared click/scroll
//! helpers and the core walkthrough ([`e2e`]), inspector/forms/theme dogfooding ([`dogfood`]),
//! the Markdown editor section ([`markdown`]), the Motion section's animation card
//! ([`motion`]), the docking workspace ([`dock`]), and a hover card reached across the gap over an open popover
//! ([`hover_card`]).

mod angular_drag;
mod dock;
mod dogfood;
pub(super) mod e2e;
mod edge_sheets;
mod fluid_slider;
mod hover_card;
mod lottie;
mod markdown;
mod motion;
mod particles;
