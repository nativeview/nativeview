//! Process-scoped registration of the SSRF-hardened Rust [`nativeview_http::DirectHttpEngine`]
//! (`0x0023`) into [`nativeview_abi::DirectHostRegistry`] and
//! [`nativeview_abi::DirectWireBridgeRegistry`] for Android Companion sessions.
//!
//! Delegates to the single-source [`nativeview_http::runtime_service`] implementation.

use nativeview_abi::NvModStatus;

/// Registers (or increments the reference count of) the process-wide SSRF-hardened
/// `DirectHttpEngine` (`interface_id = 0x0023`).
pub fn register_http_host(allow_local_dev: bool) -> NvModStatus {
    nativeview_http::register_http_direct_service(allow_local_dev)
}

/// Decrements the reference count and unregisters `DirectHttpEngine` when the final holder
/// releases it.
pub fn unregister_http_host() -> NvModStatus {
    nativeview_http::unregister_http_direct_service()
}
