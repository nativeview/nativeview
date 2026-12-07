//! Browser leaf of `nativeview-video` (`NV_MOD_VIDEO_SERVICE_ID = 0x001C`, `nv.video_player`):
//! - Generated `export_video_web_host!` binding (ADR-018) over `js/host.js` + single-sourced
//!   `nv_video_policy.generated.js`, whose `HTMLVideoElement` controller implements `HybridVideoHost`.
//! - Zero-state [`VideoWebSystem`] DOM / SSR presentation adapter of `VideoPlayer`.
//!
//! [`WebVideo`] is `WebVideoHost` on `wasm32` and [`nativeview_video::MemoryVideo`] elsewhere
//! (native tests of web hosts): hosts create it with [`web_video`], box it with
//! [`web_video_host_ops`], and route its events with [`subscribe_web_video`].

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod system;

pub use system::{
    install_video_web, register_video_web_tables, VideoWebSystem, VIDEO_BIND_EVENT,
    VIDEO_INITIAL_SRC_ATTR, VIDEO_SESSION_ATTR,
};

use std::sync::Arc;

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_video::NvModVideoHostOps;

nativeview_video::export_video_web_host!(
    nativeview_video::spec,
    "/js/host.js",
    files = ["/js/media.js", "/js/nv_video_policy.generated.js"]
);

/// The browser video backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebVideo = WebVideoHost;
/// The browser video backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebVideo = nativeview_video::MemoryVideo;

/// The page's video backend. On `wasm32` the JS host is created eagerly so its `nvvideoplayer`
/// binding listener is active from the start.
pub fn web_video() -> Arc<WebVideo> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebVideoHost::ensure();
        Arc::new(WebVideoHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(nativeview_video::MemoryVideo::with_policy(
            nativeview_video::MediaUriSchemePolicy::Web,
        ))
    }
}

/// Boxes [`WebVideo`] into the Direct-FFI `NvModVideoHostOps` table.
pub fn web_video_host_ops(video: Arc<WebVideo>) -> OwnedHostOps<NvModVideoHostOps> {
    nativeview_video::box_video_host_ops(video)
}

/// Routes the video host's events to `sink` (those of `surface`, plus unscoped ones) until dropped.
#[cfg(target_arch = "wasm32")]
pub type WebVideoEvents = nativeview_hybrid_web::EventSubscription;

/// Routes the video host's events to `sink` until dropped.
#[cfg(not(target_arch = "wasm32"))]
#[must_use = "dropping the subscription stops the events"]
pub struct WebVideoEvents(Arc<WebVideo>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for WebVideoEvents {
    fn drop(&mut self) {
        self.0.set_event_sink(None);
    }
}

/// Delivers `video`'s events for `surface` to `sink` while the returned subscription lives.
pub fn subscribe_web_video(
    video: &Arc<WebVideo>,
    sink: NvDirectEventSink,
    surface: SurfaceToken,
) -> Result<WebVideoEvents, NvModStatus> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = video;
        WebVideoHost::subscribe(sink, surface)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = surface;
        video.set_event_sink(Some(sink));
        Ok(WebVideoEvents(Arc::clone(video)))
    }
}

#[cfg(test)]
mod tests;
