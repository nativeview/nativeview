//! Web leaf of `nativeview-media-picker`: renders the `nv.media_picker` table through
//! [`WebTableSystem`], emitting SSR attributes and bubbling [`MEDIA_PICKER_BIND_EVENT`] on
//! connect so `js/host.js` binds the interactive inline dropzone / embedded picker grid.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! nativeview_media_picker_web::register(web.table_registry_mut());
//! ```

use nativeview_abi::format_u32_ascii;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebBackend, WebTableCaps, WebTableRegistry, WebTableSystem};
#[cfg(target_arch = "wasm32")]
use nativeview_backend_web::WebSystemCommitCtx;
use nativeview_media_picker::MediaPicker;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// Bubbling DOM event dispatched on mounted `nv.media_picker` containers so `js/host.js` binds
/// the live inline dropzone/picker surface.
pub const MEDIA_PICKER_BIND_EVENT: &str = "nvmediapicker";
/// DOM attribute carrying the `picker_id` returned by `open_embedded` (`"0"` when unbound).
pub const MEDIA_PICKER_ID_ATTR: &str = "data-nv-media-picker-id";
/// DOM attribute carrying whether the embedded picker accepts pointer/touch input.
pub const MEDIA_PICKER_INTERACTIVE_ATTR: &str = "data-nv-media-picker-interactive";
/// DOM attribute carrying the requested corner radius in dp.
pub const MEDIA_PICKER_RADIUS_ATTR: &str = "data-nv-media-picker-radius";

#[cfg(target_arch = "wasm32")]
const BIND_SYNC_WORDS: u32 = (1u32 << MediaPicker::PICKER_ID.word())
    | (1u32 << MediaPicker::BORDER_RADIUS_DP.word())
    | (1u32 << MediaPicker::INTERACTIVE.word());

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
            let id_str = format_u32_ascii(row.picker_id(), &mut id_buf);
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

    #[cfg(target_arch = "wasm32")]
    fn commit_node(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId, changed_words: u32) {
        if changed_words & BIND_SYNC_WORDS == 0 {
            return;
        }
        let Some(el) = ctx.element(node) else {
            return;
        };
        if let Some(row) = ctx.store().try_row::<MediaPicker>(node) {
            let mut id_buf = [0u8; 10];
            let id_str = format_u32_ascii(row.picker_id(), &mut id_buf);
            let _ = el.set_attribute(MEDIA_PICKER_ID_ATTR, id_str);
            let _ = el.set_attribute(
                MEDIA_PICKER_INTERACTIVE_ATTR,
                if row.interactive() { "true" } else { "false" },
            );
            let mut rad_buf = [0u8; 16];
            let _ = el.set_attribute(
                MEDIA_PICKER_RADIUS_ATTR,
                format_radius_tenths(row.border_radius_dp(), &mut rad_buf),
            );
            ctx.queue_sync_connected(node);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        if let Some(el) = ctx.element(node) {
            Self::request_bind(el);
        }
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
