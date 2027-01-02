//! Consolidated integration test suite for `nativeview-repo-tools`.
#![cfg(test)]

mod common;

mod bump_version;
#[cfg(unix)]
mod check_scripts;
#[cfg(unix)]
mod cmake_configure;
mod companion_release_workflow;
#[cfg(unix)]
mod host_runtimes;
#[cfg(unix)]
mod ios_release;
mod npm_pub;
#[cfg(unix)]
mod publish_scripts;
mod release_bundle1;
mod release_cohort;
mod release_workflow;
mod workflows;
#[cfg(unix)]
mod worktree_seed;
