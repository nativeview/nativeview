//! Skia `DesktopSession` end-to-end tests on the real `KitchenSinkApp`: shared click/scroll
//! helpers and the core walkthrough ([`e2e`]), inspector/forms/theme dogfooding ([`dogfood`]),
//! the Markdown editor section ([`markdown`]), and the Motion section's animation card
//! ([`motion`]).

mod dogfood;
pub(super) mod e2e;
mod markdown;
mod motion;
