//! Opt-in Network (HTTP) DevTools recorder, fault simulator, instrumented client wrapper, and
//! runtime NativeView `view!` plugin (`devtools` feature).

mod plugin;
mod recorder;
mod view;
mod wrapper;

pub use plugin::http_devtools_plugin;
pub use recorder::{
    DEFAULT_RECORDER_CAPACITY, HttpDevToolsRecorder, HttpFaultConfig, HttpTraceEntry,
    HttpTraceInput, MAX_SIMULATED_LATENCY_MS,
};
pub use wrapper::DevToolsHttpClient;
