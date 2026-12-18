//! Full NativeView experimental `.chrono-timeline` widget demo supporting both on-device compilation
//! and localhost HTTP server-driven streaming.

pub mod app;
pub mod ffi;
pub mod model;

pub use app::compile_widget_archive;
pub use model::DemoState;
