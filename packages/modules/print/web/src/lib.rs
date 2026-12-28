//! Browser provider using the generated Print Direct-FFI bindings.
nativeview_print::export_print_web_host!(nativeview_print::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebPrint = WebPrintHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebPrint = nativeview_print::MemoryPrint;

use std::sync::Arc;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_print::{NvModPrintHostOps, PrintService};

/// Acquire the shared browser print host.
pub fn web_print() -> Result<Arc<WebPrint>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebPrint::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebPrint::default();
    Ok(Arc::new(backend))
}

/// Connect a typed service to the current browser print host.
pub fn web_print_service() -> Result<PrintService, NvModStatus> {
    web_print().map(PrintService::new)
}

/// Register this provider with a native view runtime.
pub fn web_print_host_ops(host: Arc<WebPrint>) -> OwnedHostOps<NvModPrintHostOps> {
    nativeview_print::box_print_host_ops(host)
}
