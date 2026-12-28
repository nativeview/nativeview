//! Browser provider using the generated AppLifecycle bindings.
nativeview_app_lifecycle::export_app_lifecycle_web_host!(
    nativeview_app_lifecycle::spec,
    "/js/host.js"
);

#[cfg(target_arch = "wasm32")]
pub type WebAppLifecycle = WebAppLifecycleHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebAppLifecycle = nativeview_app_lifecycle::MemoryAppLifecycle;

use std::sync::Arc;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_app_lifecycle::{AppLifecycleService, NvModAppLifecycleHostOps};

/// Acquire the shared browser lifecycle host without replacing active listeners.
pub fn web_app_lifecycle() -> Result<Arc<WebAppLifecycle>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebAppLifecycle::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebAppLifecycle::new();
    Ok(Arc::new(backend))
}

/// Connect a typed service to the browser lifecycle host.
pub fn web_app_lifecycle_service() -> Result<AppLifecycleService, NvModStatus> {
    web_app_lifecycle().map(AppLifecycleService::new)
}

/// Register this provider with a Native View Engine runtime.
pub fn web_app_lifecycle_host_ops(
    host: Arc<WebAppLifecycle>,
) -> OwnedHostOps<NvModAppLifecycleHostOps> {
    nativeview_app_lifecycle::box_app_lifecycle_host_ops(host)
}
