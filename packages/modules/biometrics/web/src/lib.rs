//! Browser provider using the generated Biometrics bindings.
nativeview_biometrics::export_biometrics_web_host!(nativeview_biometrics::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebBiometrics = WebBiometricsHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebBiometrics = nativeview_biometrics::MemoryBiometrics;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_biometrics::{BiometricsService, NvModBiometricsHostOps};
use std::sync::Arc;

/// Acquire the shared browser host without replacing active subscriptions.
pub fn web_biometrics() -> Result<Arc<WebBiometrics>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebBiometrics::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebBiometrics::default();
    Ok(Arc::new(backend))
}

/// Connect a service to the current browser host.
pub fn web_biometrics_service() -> Result<BiometricsService, NvModStatus> {
    web_biometrics().map(BiometricsService::new)
}

/// Register this provider with a native view runtime.
pub fn web_biometrics_host_ops(host: Arc<WebBiometrics>) -> OwnedHostOps<NvModBiometricsHostOps> {
    nativeview_biometrics::box_biometrics_host_ops(host)
}
