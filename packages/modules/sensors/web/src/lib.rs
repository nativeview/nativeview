//! Browser provider using the generated Sensors bindings.
nativeview_sensors::export_sensors_web_host!(nativeview_sensors::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebSensors = WebSensorsHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebSensors = nativeview_sensors::MemorySensors;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_sensors::{NvModSensorsHostOps, SensorsService};
use std::sync::Arc;

/// Acquire the shared browser host without replacing active subscriptions.
pub fn web_sensors() -> Result<Arc<WebSensors>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebSensors::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebSensors::default();
    Ok(Arc::new(backend))
}

/// Connect a service to the current browser host.
pub fn web_sensors_service() -> Result<SensorsService, NvModStatus> {
    web_sensors().map(SensorsService::new)
}

/// Register this provider with a native view runtime.
pub fn web_sensors_host_ops(host: Arc<WebSensors>) -> OwnedHostOps<NvModSensorsHostOps> {
    nativeview_sensors::box_sensors_host_ops(host)
}
