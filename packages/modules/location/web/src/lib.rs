//! Browser provider using the generated Location bindings.
nativeview_location::export_location_web_host!(nativeview_location::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebLocation = WebLocationHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebLocation = nativeview_location::MemoryLocation;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_location::{LocationService, NvModLocationHostOps};
use std::sync::Arc;

/// Acquire the shared browser host without replacing active subscriptions.
pub fn web_location() -> Result<Arc<WebLocation>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebLocation::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebLocation::default();
    Ok(Arc::new(backend))
}

/// Connect a service to the current browser host.
pub fn web_location_service() -> Result<LocationService, NvModStatus> {
    web_location().map(LocationService::new)
}

/// Register this provider with a native view runtime.
pub fn web_location_host_ops(host: Arc<WebLocation>) -> OwnedHostOps<NvModLocationHostOps> {
    nativeview_location::box_location_host_ops(host)
}
