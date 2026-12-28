//! Browser provider using the generated DragOut bindings.
nativeview_drag_out::export_drag_out_web_host!(nativeview_drag_out::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebDragOut = WebDragOutHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebDragOut = nativeview_drag_out::MemoryDragOut;

use std::sync::Arc;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_drag_out::{DragOutService, NvModDragOutHostOps};

/// Acquire the shared browser drag-out host.
pub fn web_drag_out() -> Result<Arc<WebDragOut>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebDragOut::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebDragOut::new();
    Ok(Arc::new(backend))
}

/// Connect a typed service to the browser drag-out host.
pub fn web_drag_out_service() -> Result<DragOutService, NvModStatus> {
    web_drag_out().map(DragOutService::new)
}

/// Register this provider with a Native View Engine runtime.
pub fn web_drag_out_host_ops(host: Arc<WebDragOut>) -> OwnedHostOps<NvModDragOutHostOps> {
    nativeview_drag_out::box_drag_out_host_ops(host)
}
