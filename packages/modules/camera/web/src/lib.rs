//! Browser leaf of `nativeview-camera` (`NV_MOD_CAMERA_SERVICE_ID = 0x0019`, `nv.camera.preview`):
//! the generated `export_camera_web_host!` binding (ADR-018) over `js/host.js` (+ `session.js`,
//! `capture.js`, `controls.js`, `previews.js`), whose `getUserMedia` sessions, `ImageCapture` /
//! canvas stills, `MediaRecorder` recordings, `applyConstraints` controls and preview binding
//! implement `HybridCameraHost`; the [`WebCameraContract`] pre-call hooks; and the
//! [`CameraWebSystem`] DOM / SSR adapter of `CameraPreviewTable`.
//!
//! [`WebCamera`] is `WebCameraHost` on `wasm32` and the shared in-memory
//! [`nativeview_camera::MemoryCameraBackend`] elsewhere (native tests of web hosts): hosts create it
//! with [`web_camera`], box it with [`web_camera_host_ops`] and route its events with
//! [`subscribe_web_camera`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod contract;
pub mod preview;
#[cfg(target_arch = "wasm32")]
mod slots;

pub use contract::WebCameraContract;
pub use preview::CameraWebSystem;

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_camera::NvModCameraHostOps;

nativeview_camera::export_camera_web_host!(
    nativeview_camera::spec,
    "/js/host.js",
    files = ["/js/session.js", "/js/capture.js", "/js/controls.js", "/js/previews.js"],
    contract = crate::WebCameraContract,
    config = crate::preview::host_config()
);

/// The browser camera backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebCamera = WebCameraHost;
/// The browser camera backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebCamera = nativeview_camera::MemoryCameraBackend;

/// The page's camera backend. On `wasm32` the JS host is created now, not on first use: its
/// `devicechange` / `visibilitychange` / `pagehide` / preview listeners must run from the start. A
/// host whose factory failed reports that status on every call.
pub fn web_camera() -> Arc<WebCamera> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebCameraHost::ensure();
        Arc::new(WebCameraHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebCamera::default())
    }
}

/// Boxes [`WebCamera`] into the Direct-FFI `NvModCameraHostOps` table.
pub fn web_camera_host_ops(camera: Arc<WebCamera>) -> OwnedHostOps<NvModCameraHostOps> {
    #[cfg(target_arch = "wasm32")]
    {
        nativeview_camera::box_camera_host_ops(camera)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        nativeview_camera::box_camera_backend_host_ops(camera)
    }
}

/// Routes the camera's events to `sink` (those of `surface`, plus unscoped ones) until dropped.
#[cfg(target_arch = "wasm32")]
pub type WebCameraEvents = nativeview_hybrid_web::EventSubscription;

/// Routes the camera's events to `sink` until dropped.
#[cfg(not(target_arch = "wasm32"))]
#[must_use = "dropping the subscription stops the events"]
pub struct WebCameraEvents(Arc<WebCamera>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WebCameraEvents {
    fn drop(&mut self) {
        self.0.set_event_sink(None);
    }
}

/// Delivers `camera`'s events for `surface` to `sink` while the returned subscription lives.
pub fn subscribe_web_camera(
    camera: &Arc<WebCamera>,
    sink: NvDirectEventSink,
    surface: SurfaceToken,
) -> Result<WebCameraEvents, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = camera;
        WebCameraHost::subscribe(sink, surface)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = surface;
        camera.set_event_sink(Some(sink));
        Ok(WebCameraEvents(Arc::clone(camera)))
    }
}

/// Revokes a `blob:` URL a photo or recording returned (`file_path`), releasing its memory now
/// instead of when the host evicts it. No-op off `wasm32`.
pub fn revoke_object_url(url: &str) {
    #[cfg(target_arch = "wasm32")]
    let _ = web_sys::Url::revoke_object_url(url);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = url;
}
