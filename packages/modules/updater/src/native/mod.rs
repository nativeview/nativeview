//! Desktop native self-update engine (`origin`, `delta`, `swap`).

#[cfg(feature = "native")]
pub mod delta;
pub mod origin;
pub mod swap;

#[cfg(feature = "native")]
pub use delta::{
    NVDELTA_MAGIC, NVDELTA_VERSION, DeltaHeader, apply_delta, apply_delta_files,
    apply_delta_with_fallback, generate_delta, parse_delta_header,
};
pub use origin::{
    HostOsKind, OriginProbe, SystemOriginProbe, detect_current_origin, detect_install_origin,
};
pub use swap::{
    DesktopSwapper, NoopSwapVerifier, OsSwapVerifier, PendingSwapRecord, SwapPlan,
    SwapReconcileResult, SwapTargetKind, SwapVerifier, UpdatePlatformBridge,
};
