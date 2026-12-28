//! Browser provider using the generated Fonts bindings.
nativeview_fonts::export_fonts_web_host!(nativeview_fonts::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebFonts = WebFontsHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebFonts = nativeview_fonts::MemoryFonts;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_fonts::{FontsService, NvModFontsHostOps};
use std::sync::Arc;

/// Acquire the shared browser font host.
pub fn web_fonts() -> Result<Arc<WebFonts>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebFonts::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebFonts::default();
    Ok(Arc::new(backend))
}

/// Connect a fonts service to the current browser host.
pub fn web_fonts_service() -> Result<FontsService, NvModStatus> {
    web_fonts().map(FontsService::new)
}

/// Register this provider with a native view runtime.
pub fn web_fonts_host_ops(host: Arc<WebFonts>) -> OwnedHostOps<NvModFontsHostOps> {
    nativeview_fonts::box_fonts_host_ops(host)
}
