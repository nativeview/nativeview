//! Desktop window host, multi-window GPU surface lifecycle, and host bridge seams.

pub mod bridge;
pub(crate) mod commands;
pub mod core_services;
pub(crate) mod events;
pub mod multi_window;
pub(crate) mod pump;
pub mod window_host;
#[cfg(test)]
mod wake_sink_tests;
