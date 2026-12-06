//! Release tooling: version parity and bumps, packaging and staging for every registry.

pub mod bump;
pub mod crates;
pub mod homebrew;
pub mod manifests;
pub mod npm;
pub mod pubdev;
pub mod sdk;
pub mod swift_mirror;

/// GitHub Releases download base of the main repository.
pub const RELEASE_BASE_URL: &str = "https://github.com/nativeview/nativeview/releases/download";
