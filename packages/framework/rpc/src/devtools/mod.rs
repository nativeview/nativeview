//! Opt-in RPC DevTools transport wrapper, call log recorder, fault simulator, and runtime
//! NativeView `view!` plugin (`devtools` feature).

mod plugin;
mod recorder;

pub use plugin::rpc_devtools_plugin;
pub use recorder::{
    DevToolsRpcTransport, RpcDevToolsRecorder, RpcFaultConfig, RpcTraceEntry, RpcTraceInput,
    DEFAULT_RPC_RECORDER_CAPACITY,
};
