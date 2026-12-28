//! Browser provider using the generated Permissions bindings.
nativeview_permissions::export_permissions_web_host!(nativeview_permissions::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebPermissions = WebPermissionsHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebPermissions = nativeview_permissions::MemoryPermissions;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_permissions::{NvModPermissionsHostOps, PermissionsService};
use std::sync::Arc;

/// Acquire the shared browser host without replacing active subscriptions.
pub fn web_permissions() -> Result<Arc<WebPermissions>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebPermissions::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebPermissions::default();
    Ok(Arc::new(backend))
}

/// Connect a service to the current browser host.
pub fn web_permissions_service() -> Result<PermissionsService, NvModStatus> {
    web_permissions().map(PermissionsService::new)
}

/// Register this provider with a native view runtime.
pub fn web_permissions_host_ops(
    host: Arc<WebPermissions>,
) -> OwnedHostOps<NvModPermissionsHostOps> {
    nativeview_permissions::box_permissions_host_ops(host)
}
