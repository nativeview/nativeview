//! Browser provider using the generated Network bindings.
nativeview_network::export_network_web_host!(nativeview_network::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebNetwork = WebNetworkHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebNetwork = nativeview_network::MemoryNetwork;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_network::{NetworkService, NvModNetworkHostOps};
use std::sync::Arc;

/// Acquire the shared browser host without replacing active subscriptions.
pub fn web_network() -> Result<Arc<WebNetwork>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebNetwork::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebNetwork::default();
    Ok(Arc::new(backend))
}

/// Connect a service to the current browser host.
pub fn web_network_service() -> Result<NetworkService, NvModStatus> {
    web_network().map(NetworkService::new)
}

/// Register this provider with a native view runtime.
pub fn web_network_host_ops(host: Arc<WebNetwork>) -> OwnedHostOps<NvModNetworkHostOps> {
    nativeview_network::box_network_host_ops(host)
}
