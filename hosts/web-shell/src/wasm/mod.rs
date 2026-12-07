//! Browser `wasm32` shell entrypoints, appearance watchers, islands, and E2E probes.

pub(crate) mod appearance;
pub mod island;
#[cfg(any(feature = "app-issues", feature = "issues-probes"))]
pub mod issues;
#[cfg(any(feature = "issues-probes", feature = "dev-probes"))]
pub mod probes;
pub mod shell;
