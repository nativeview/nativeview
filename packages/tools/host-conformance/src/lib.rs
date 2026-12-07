//! Host conformance spec ([INV:host-conformance-single-source], `docs/design/host-conformance.md`).
//!
//! One list of cases: a scene built with the production `NodeStore` (served to each host as `NV02`
//! frames by a replay app), input steps, and expected observations. Geometry is computed by the
//! reference layout; behaviour is declared once. Rust hosts run [`run`] with their [`Probe`];
//! `nv codegen abi` renders the same cases, probe interface and loop for the C++ and Java hosts.
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod builder;
mod cases;
mod hosts;
mod model;
mod runner;

pub use builder::CaseBuilder;
pub use cases::cases;
pub use hosts::{Host, MIN_SKIP_REASON, PENDING_RUNNER_CEILING, Runner, SKIP_CEILING, SKIPS, Skip, skip_reason};
pub use model::{A11y, CaseVector, Check, Event, FRAME_TOLERANCE, PIXEL_TOLERANCE, Rect, WATCHED_EVENTS, pixel_near};
pub use runner::{Probe, Report, run};

#[cfg(test)]
mod tests;
