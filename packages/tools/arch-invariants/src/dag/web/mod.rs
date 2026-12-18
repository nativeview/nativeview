//! Web backend and web client dependency guards: backend auto-registration, zero Taffy in web
//! crates, and slim web/SSR dependency closures.

pub(super) mod backend;
pub mod no_taffy;
pub mod slim;
