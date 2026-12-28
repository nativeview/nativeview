//! Browser provider using the generated Audio bindings.
nativeview_audio::export_audio_web_host!(nativeview_audio::spec, "/js/host.js");

#[cfg(target_arch = "wasm32")]
pub type WebAudio = WebAudioHost;
#[cfg(not(target_arch = "wasm32"))]
pub type WebAudio = nativeview_audio::MemoryAudio;

use nativeview_abi::{NvModStatus, OwnedHostOps};
use nativeview_audio::{AudioService, NvModAudioHostOps};
use std::sync::Arc;

/// Acquire the shared browser audio host.
pub fn web_audio() -> Result<Arc<WebAudio>, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    let backend = WebAudio::ensure()?;
    #[cfg(not(target_arch = "wasm32"))]
    let backend = WebAudio::default();
    Ok(Arc::new(backend))
}

/// Connect an audio service to the current browser host.
pub fn web_audio_service() -> Result<AudioService, NvModStatus> {
    web_audio().map(AudioService::new)
}

/// Register this provider with a native view runtime.
pub fn web_audio_host_ops(host: Arc<WebAudio>) -> OwnedHostOps<NvModAudioHostOps> {
    nativeview_audio::box_audio_host_ops(host)
}
