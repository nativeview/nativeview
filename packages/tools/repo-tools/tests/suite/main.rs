//! Consolidated integration test suite for `nativeview-repo-tools`.

mod common;

mod bump_version;
#[cfg(unix)]
mod check_scripts;
#[cfg(unix)]
mod cmake_configure;
mod companion_release_workflow;
#[cfg(unix)]
mod host_runtimes;
mod npm_pub;
#[cfg(unix)]
mod publish_scripts;
mod release_bundle1;
mod release_cohort;
mod release_workflow;
mod workflows;
// `nv-repo seed` clones files with the copy-on-write `cp -c` of macOS.
#[cfg(target_os = "macos")]
mod worktree_seed;
