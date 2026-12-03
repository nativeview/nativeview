//! `nve build`, `nve run`, and `nve xcframework` subcommands.

pub(crate) mod android_bundle;
pub(crate) mod android_compose;
pub(crate) mod android_jdk;
pub(crate) mod android_run;
pub(crate) mod android_tools;
pub(crate) mod android_view;
pub(crate) mod apple_tier3;
pub(crate) mod export_pkg;
pub(crate) mod host_cache;
pub(crate) mod ios_bundle;
pub(crate) mod macos_bundle;
pub(crate) mod pipeline;
pub(crate) mod plan_format;
pub(crate) mod probe;
pub(crate) mod web_bundle;
pub(crate) mod xcframework;

#[cfg(test)]
mod android_tests;
#[cfg(test)]
mod app_build_tests;
#[cfg(test)]
mod tests;

pub(crate) use pipeline::{cmd_build, cmd_run, AppBuildOptions, AppRunOptions};
pub(crate) use xcframework::{cmd_xcframework, XcframeworkOptions};
