//! `WebTableSystem` DOM & SSR presentation adapter for [`CameraPreviewTable`] (`nve.camera.preview`).

use core::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use nve_backend_web::{WebSystemCommitCtx, WebTableSystem};
use nve_camera::{CameraMirrorMode, CameraPreviewTable};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};

static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

/// Stack-formats a decimal `u32` without heap allocation.
#[inline]
fn format_u32_ascii(mut v: u32, buf: &mut [u8; 10]) -> &str {
    if v == 0 {
        buf[9] = b'0';
        return core::str::from_utf8(&buf[9..]).unwrap_or("0");
    }
    let mut pos = buf.len();
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    core::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

/// `WebTableSystem` plugin for [`CameraPreviewTable`] (`nve.camera.preview`).
///
/// Renders `<video autoplay playsinline muted>` with declarative `object-fit` and horizontal
/// mirror `transform: scaleX(-1)` styling, binding `HTMLVideoElement.srcObject` in Step 6
/// (`sync_connected`) and detaching cleanly on `remove_node` / `reset`.
#[derive(Debug, Clone)]
pub struct CameraWebSystem {
    system_id: u64,
}

impl Default for CameraWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl CameraWebSystem {
    /// Creates a new surface-isolated [`CameraWebSystem`] instance.
    #[inline]
    pub fn new() -> Self {
        Self {
            system_id: NEXT_SYSTEM_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn preview_key(&self, node: NodeId) -> String {
        format!("{}:{}", self.system_id, node.raw())
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_dom_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let key = self.preview_key(node);
        crate::wasm_impl::sync_preview(
            &key,
            el.as_ref(),
            row.session_id(),
            row.fit().as_str(),
            row.mirror() as u8,
        );
    }
}

fn should_mirror_preview(mirror: CameraMirrorMode, session_id: u32) -> bool {
    match mirror {
        CameraMirrorMode::Always => true,
        CameraMirrorMode::Never => false,
        CameraMirrorMode::Auto => {
            #[cfg(target_arch = "wasm32")]
            {
                crate::wasm_impl::is_session_front(session_id)
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let _ = session_id;
                false
            }
        }
    }
}

impl WebTableSystem for CameraWebSystem {
    fn slot(&self) -> TableSlot {
        CameraPreviewTable::slot()
    }

    fn priority(&self) -> u8 {
        110
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("video")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let _ = write!(
            out,
            " autoplay playsinline muted data-nve-camera=\"1\" data-nve-camera-session=\"{}\" data-nve-camera-fit=\"{}\" data-nve-camera-mirror=\"{}\" data-nve-camera-orientation=\"{}\"",
            row.session_id(),
            row.fit().as_str(),
            row.mirror().as_str(),
            row.orientation_lock().as_str(),
        );
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let _ = write!(out, "object-fit:{};", row.fit().as_str());
        if should_mirror_preview(row.mirror(), row.session_id()) {
            out.push_str("transform:scaleX(-1);");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let mut session_buf = [0u8; 10];
        let session_str = format_u32_ascii(row.session_id(), &mut session_buf);
        ctx.set_attr(node, "autoplay", "");
        ctx.set_attr(node, "playsinline", "");
        ctx.set_attr(node, "muted", "");
        ctx.set_attr(node, "data-nve-camera", "1");
        ctx.set_attr(node, "data-nve-camera-session", session_str);
        ctx.set_attr(node, "data-nve-camera-fit", row.fit().as_str());
        ctx.set_attr(node, "data-nve-camera-mirror", row.mirror().as_str());
        ctx.set_attr(
            node,
            "data-nve-camera-orientation",
            row.orientation_lock().as_str(),
        );
        let mut css = format!("object-fit:{};", row.fit().as_str());
        if should_mirror_preview(row.mirror(), row.session_id()) {
            css.push_str("transform:scaleX(-1);");
        }
        ctx.set_inline_css(node, css);
        ctx.request_connected_sync(node);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        {
            let key = self.preview_key(node);
            crate::wasm_impl::detach_preview(&key);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (self.system_id, node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let prefix = format!("{}:", self.system_id);
            crate::wasm_impl::detach_previews_for_prefix(&prefix);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.sync_dom_element(store, node, el);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        self.sync_dom_element(store, node, el);
    }
}
