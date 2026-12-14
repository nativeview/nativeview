//! Apple macOS `.app`, iOS Simulator `.app`, physical iOS `.xcodeproj`/`.app`, Tier-3 staticlibs, and `.xcframework` build support.

pub(crate) mod asc_api;
pub(crate) mod assets;
pub(crate) mod clip;
#[cfg(test)]
mod clip_tests;
pub(crate) mod devicectl;
pub(crate) mod ios_bundle;
pub(crate) mod ios_device;
pub(crate) mod macos_bundle;
pub(crate) mod macos_dmg;
pub(crate) mod tier3;
pub(crate) mod xcode_proj;
pub(crate) mod xcode_script;
pub(crate) mod xcframework;
