//! `WebTableSystem` DOM & SSR presentation adapter for [`CameraPreviewTable`] (`nv.camera.preview`).

use core::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_camera::{CameraMirrorMode, CameraPreviewTable, CameraResizeMode, ImageSampling};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

const SESSION_WORD_MASK: u32 = 1u32 << CameraPreviewTable::SESSION_ID.word();
const STYLE_WORD_MASK: u32 = 1u32 << CameraPreviewTable::FIT.word();
const ALL_WORDS_MASK: u32 = (1u32 << CameraPreviewTable::DESC.words()) - 1;

const _: () = {
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::MIRROR.word());
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::ORIENTATION_LOCK.word());
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::SAMPLING.word());
};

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

/// Zero-allocation static CSS lookup for `object-fit` + independent `scale:-1 1;` mirroring
/// (avoids clobbering `el.style.transform` owned by NV `Transform` tables) + pixelated sampling.
#[inline]
const fn preview_inline_css(
    fit: CameraResizeMode,
    mirrored: bool,
    sampling: ImageSampling,
) -> &'static str {
    const TABLE: [[[&str; 2]; 2]; 3] = [
        [
            ["object-fit:cover;", "object-fit:cover;image-rendering:pixelated;"],
            ["object-fit:cover;scale:-1 1;", "object-fit:cover;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:contain;", "object-fit:contain;image-rendering:pixelated;"],
            ["object-fit:contain;scale:-1 1;", "object-fit:contain;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:fill;", "object-fit:fill;image-rendering:pixelated;"],
            ["object-fit:fill;scale:-1 1;", "object-fit:fill;scale:-1 1;image-rendering:pixelated;"],
        ],
    ];
    TABLE[fit as usize][mirrored as usize][matches!(sampling, ImageSampling::Nearest) as usize]
}

/// `WebTableSystem` plugin for [`CameraPreviewTable`] (`nv.camera.preview`).
///
/// Renders `<video autoplay playsinline muted>` with declarative `object-fit` and horizontal
/// mirror `scale:-1 1` styling, binding `HTMLVideoElement.srcObject` in Step 6
/// (`sync_connected`) and detaching cleanly on `remove_node` / `reset` / `Drop`.
#[derive(Debug)]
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

impl Drop for CameraWebSystem {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            let prefix = format!("{}:", self.system_id);
            crate::wasm_impl::detach_previews_for_prefix(&prefix);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = self.system_id;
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

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::REMOVE_NODE
    }

    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("video")
    }

    fn write_ssr_attrs(&self, store: &NodeStore, node: NodeId, _id_scope: Option<&str>, out: &mut String) {
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        let _ = write!(
            out,
            " autoplay playsinline muted data-nv-camera=\"1\" data-nv-camera-session=\"{}\" data-nv-camera-fit=\"{}\" data-nv-camera-mirror=\"{}\" data-nv-camera-orientation=\"{}\"",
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
        let mirrored = should_mirror_preview(row.mirror(), row.session_id());
        out.push_str(preview_inline_css(row.fit(), mirrored, row.sampling()));
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let session_dirty = (dirty_words & SESSION_WORD_MASK) != 0;
        let style_dirty = (dirty_words & STYLE_WORD_MASK) != 0;
        if !session_dirty && !style_dirty {
            return;
        }
        let Some(row) = store.try_row::<CameraPreviewTable>(node) else {
            return;
        };
        if (dirty_words & ALL_WORDS_MASK) == ALL_WORDS_MASK {
            ctx.set_attr(node, "autoplay", "");
            ctx.set_attr(node, "playsinline", "");
            ctx.set_attr(node, "muted", "");
            ctx.set_attr(node, "data-nv-camera", "1");
        }
        if session_dirty {
            let mut session_buf = [0u8; 10];
            let session_str = format_u32_ascii(row.session_id(), &mut session_buf);
            ctx.set_attr(node, "data-nv-camera-session", session_str);
        }
        if style_dirty {
            ctx.set_attr(node, "data-nv-camera-fit", row.fit().as_str());
            ctx.set_attr(node, "data-nv-camera-mirror", row.mirror().as_str());
            ctx.set_attr(
                node,
                "data-nv-camera-orientation",
                row.orientation_lock().as_str(),
            );
        }
        if style_dirty || (session_dirty && row.mirror() == CameraMirrorMode::Auto) {
            let mirrored = should_mirror_preview(row.mirror(), row.session_id());
            ctx.set_inline_css(
                node,
                preview_inline_css(row.fit(), mirrored, row.sampling()).to_owned(),
            );
        }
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
