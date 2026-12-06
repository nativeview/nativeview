//! `nativeview-repo-tools` (`cargo repo`, binary `nv-repo`): the repository's scripting in Rust.
//!
//! - `release` — version parity / bumps, Homebrew formula, SwiftPM mirror and SDK staging.
//! - `npm` / `pub` / `crates` — registry helpers for `scripts/publish-*.sh`.
//! - `json` — read one value from JSON on stdin (shell glue).

pub mod release;
pub mod util;
