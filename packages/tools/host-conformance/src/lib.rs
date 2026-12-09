//! Host conformance spec ([INV:host-conformance-single-source], `docs/design/archive/host-conformance.md`).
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
#[cfg(feature = "pack-probes")]
mod pack_cases;
#[cfg(feature = "pack-probes")]
mod pack_direct;
mod runner;

pub use builder::CaseBuilder;
pub use cases::cases;
pub use hosts::{Host, MIN_SKIP_REASON, PENDING_RUNNER_CEILING, Runner, SKIP_CEILING, SKIPS, Skip, skip_reason};
pub use model::{A11y, CaseVector, Check, Event, FRAME_TOLERANCE, PIXEL_TOLERANCE, Rect, WATCHED_EVENTS, pixel_near};
#[cfg(feature = "pack-probes")]
pub use pack_cases::pack_cases;
#[cfg(feature = "pack-probes")]
pub use pack_direct::{
    DirectPackProbe, DirectPackVectors, ExpectedMenuItem, MenuItemDump, ThemeSnapshotDump,
    canonical_invalid_menu_trees, canonical_menu_items, canonical_menu_patch, direct_pack_vectors,
    run_direct_pack,
};
pub use runner::{Probe, Report, run};

#[cfg(test)]
mod tests;
