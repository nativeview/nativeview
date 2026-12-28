//! Browser leaf of `nativeview-media-picker`:
//! - Generated `export_media_picker_web_host!` binding (ADR-018) over `js/host.js`, which opens the
//!   browser's file dialog and takes dropped files.
//! - [`MediaPickerWebSystem`], which renders the `nv.media_picker` table and bubbles
//!   [`MEDIA_PICKER_BIND_EVENT`] on connect, so that host binds the element as a drop and click area.
//!
//! [`WebMediaPicker`] is `WebMediaPickerHost` on `wasm32` and
//! [`nativeview_media_picker::MemoryMediaPicker`] elsewhere: hosts create it with
//! [`web_media_picker`], box it with [`web_media_picker_host_ops`], and route its events with
//! `subscribe_web_media_picker`.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_media_picker_web::register(web.table_registry_mut());
//! ```

use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
use nativeview_abi::{NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_abi::{OwnedHostOps, format_u32_ascii};
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem};
use nativeview_media_picker::{MediaPicker, NvModMediaPickerHostOps};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

nativeview_media_picker::export_media_picker_web_host!(
    nativeview_media_picker::spec,
    "/js/host.js",
    files = ["/js/nv_media_picker_policy.generated.js"]
);

/// The browser media picker of this target.
#[cfg(target_arch = "wasm32")]
pub type WebMediaPicker = WebMediaPickerHost;
/// The browser media picker of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebMediaPicker = nativeview_media_picker::MemoryMediaPicker;

/// The page's media picker. On `wasm32` the JS host is created eagerly, so it hears of every
/// embedded picker element from the start.
pub fn web_media_picker() -> Arc<WebMediaPicker> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = WebMediaPickerHost::ensure();
        Arc::new(WebMediaPickerHost)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Arc::new(WebMediaPicker::default())
    }
}

/// Boxes [`WebMediaPicker`] into the Direct-FFI `NvModMediaPickerHostOps` table.
pub fn web_media_picker_host_ops(picker: Arc<WebMediaPicker>) -> OwnedHostOps<NvModMediaPickerHostOps> {
    nativeview_media_picker::box_media_picker_host_ops(picker)
}

/// Routes the media picker's events to `sink` (those of `surface`, plus unscoped ones) until dropped.
#[cfg(target_arch = "wasm32")]
pub type WebMediaPickerEvents = nativeview_hybrid_web::EventSubscription;

/// Delivers the media picker's events for `surface` to `sink` while the returned subscription lives.
#[cfg(target_arch = "wasm32")]
pub fn subscribe_web_media_picker(
    sink: NvDirectEventSink,
    surface: SurfaceToken,
) -> Result<WebMediaPickerEvents, NvModStatus> {
    WebMediaPickerHost::subscribe(sink, surface)
}

/// Bubbling DOM event dispatched on mounted `nv.media_picker` containers so `js/host.js` binds
/// the live inline dropzone/picker surface.
pub const MEDIA_PICKER_BIND_EVENT: &str = "nvmediapicker";
/// DOM attribute carrying the `picker_id` returned by `open_embedded` (`"0"` when unbound).
pub const MEDIA_PICKER_ID_ATTR: &str = "data-nv-media-picker-id";
/// DOM attribute carrying whether the embedded picker accepts pointer/touch input.
pub const MEDIA_PICKER_INTERACTIVE_ATTR: &str = "data-nv-media-picker-interactive";
/// DOM attribute carrying the requested corner radius in dp.
pub const MEDIA_PICKER_RADIUS_ATTR: &str = "data-nv-media-picker-radius";

// The host reads the radius when it binds, and `interactive` with every event.
const BIND_SYNC_WORDS: u32 = (1u32 << MediaPicker::PICKER_ID.word())
    | (1u32 << MediaPicker::BORDER_RADIUS_DP.word());

/// [`WebTableSystem`] of the [`MediaPicker`] table (`nv.media_picker`).
#[derive(Debug, Default, Clone, Copy)]
pub struct MediaPickerWebSystem;

impl MediaPickerWebSystem {
    /// Creates a new zero-state [`MediaPickerWebSystem`].
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    #[cfg(target_arch = "wasm32")]
    fn request_bind(el: &web_sys::Element) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        if let Ok(event) =
            web_sys::Event::new_with_event_init_dict(MEDIA_PICKER_BIND_EVENT, &init)
        {
            let _ = el.dispatch_event(&event);
        }
    }
}

fn format_radius_tenths(radius: f32, buf: &mut [u8; 16]) -> &str {
    let clamped = if radius.is_finite() { radius.clamp(0.0, 9999.0) } else { 0.0 };
    let tenths = (clamped * 10.0).round() as u32;
    let whole = tenths / 10;
    let frac = tenths % 10;
    let mut tmp = [0u8; 10];
    let w = format_u32_ascii(whole, &mut tmp);
    let len = w.len();
    buf[..len].copy_from_slice(w.as_bytes());
    buf[len] = b'.';
    buf[len + 1] = b'0' + (frac as u8);
    core::str::from_utf8(&buf[..len + 2]).unwrap_or("0.0")
}

impl WebTableSystem for MediaPickerWebSystem {
    fn slot(&self) -> TableSlot {
        MediaPicker::slot()
    }

    fn priority(&self) -> u8 {
        120
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::SSR_ATTRS
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        if let Some(row) = store.try_row::<MediaPicker>(node) {
            let mut id_buf = [0u8; 10];
            let id_str = format_u32_ascii(row.picker_id().0, &mut id_buf);
            write_attr(MEDIA_PICKER_ID_ATTR, id_str, out);
            write_attr(
                MEDIA_PICKER_INTERACTIVE_ATTR,
                if row.interactive() { "true" } else { "false" },
                out,
            );
            let mut rad_buf = [0u8; 16];
            write_attr(
                MEDIA_PICKER_RADIUS_ATTR,
                format_radius_tenths(row.border_radius_dp(), &mut rad_buf),
                out,
            );
        }
    }

    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, store: &NodeStore, node: NodeId, dirty_words: u32) {
        let Some(row) = store.try_row::<MediaPicker>(node) else {
            return;
        };
        let mut id_buf = [0u8; 10];
        ctx.set_attr(node, MEDIA_PICKER_ID_ATTR, format_u32_ascii(row.picker_id().0, &mut id_buf));
        ctx.set_attr(node, MEDIA_PICKER_INTERACTIVE_ATTR, if row.interactive() { "true" } else { "false" });
        let mut rad_buf = [0u8; 16];
        ctx.set_attr(node, MEDIA_PICKER_RADIUS_ATTR, format_radius_tenths(row.border_radius_dp(), &mut rad_buf));
        // A zero mask is the first commit of the node.
        if dirty_words == 0 || dirty_words & BIND_SYNC_WORDS != 0 {
            ctx.request_connected_sync(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, _store: &NodeStore, _node: NodeId, _tag: &str, el: &web_sys::Element) {
        Self::request_bind(el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, _store: &NodeStore, _node: NodeId, el: &web_sys::Element) {
        Self::request_bind(el);
    }
}

/// Installs the `media-picker` web leaf on a renderer's table registry.
#[inline]
pub fn register(registry: &mut WebTableRegistry) {
    registry.register(MediaPickerWebSystem);
}

/// Installs [`MediaPickerWebSystem`] directly on a [`WebBackend`].
#[inline]
pub fn install_media_picker_web(backend: &mut WebBackend) {
    backend.register_table_system(MediaPickerWebSystem);
}
