//! Browser `wasm32` shell entrypoints, appearance watchers, and islands.

pub(crate) mod appearance;
#[cfg(feature = "dev")]
pub mod devtools;
pub mod island;
#[cfg(feature = "app-issues")]
pub mod issues;
pub mod shell;
