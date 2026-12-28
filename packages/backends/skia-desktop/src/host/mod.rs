//! Desktop window host, multi-window GPU surface lifecycle, and host bridge seams.

pub mod bridge;
pub(crate) mod commands;
pub use nv_runtime::retained::services as core_services;
pub(crate) mod display_corners;
pub(crate) mod events;
pub mod multi_window;
pub(crate) mod pump;
pub mod window;
#[cfg(test)]
mod wake_sink_tests;
