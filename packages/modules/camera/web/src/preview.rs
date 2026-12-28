//! `WebTableSystem` DOM & SSR presentation adapter for [`CameraPreviewTable`] (`nv.camera.preview`).
//!
//! Renders `<video>` elements whose `data-nv-camera-*` attributes name their session and mirror
//! mode, and dispatches [`PREVIEW_EVENT`] on an element when it connects or its row changes. The
//! browser camera host (`js/previews.js`) binds the session's `MediaStream` there and owns the
//! `scale` mirror of `auto` previews (only it knows which sessions face the user).

use core::fmt::Write as _;

use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_camera::{CameraMirrorMode, CameraPreviewTable, CameraResizeMode, ImageSampling};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

/// DOM event dispatched on a preview `<video>` to (re)bind it (`config.previewEvent`).
pub const PREVIEW_EVENT: &str = "nvcamerapreview";
/// Attribute naming the preview's session (`config.sessionAttr`).
pub const SESSION_ATTR: &str = "data-nv-camera-session";
/// Attribute carrying the preview's [`CameraMirrorMode`] (`config.mirrorAttr`).
pub const MIRROR_ATTR: &str = "data-nv-camera-mirror";

/// The JS host's preview configuration (`createCameraHost`'s `config`), from the constants this
/// system renders with.
pub fn host_config() -> nativeview_camera::spec::CameraWebConfig {
    nativeview_camera::spec::CameraWebConfig {
        preview_event: PREVIEW_EVENT.to_owned(),
        session_attr: SESSION_ATTR.to_owned(),
        mirror_attr: MIRROR_ATTR.to_owned(),
        mirror_auto: CameraMirrorMode::Auto.as_str().to_owned(),
    }
}

const SESSION_WORD_MASK: u32 = 1u32 << CameraPreviewTable::SESSION_ID.word();
const STYLE_WORD_MASK: u32 = (1u32 << CameraPreviewTable::FIT.word())
    | (1u32 << CameraPreviewTable::POSITION_X.word())
    | (1u32 << CameraPreviewTable::POSITION_Y.word())
    | (1u32 << CameraPreviewTable::VIEW_X.word())
    | (1u32 << CameraPreviewTable::VIEW_Y.word())
    | (1u32 << CameraPreviewTable::VIEW_W.word())
    | (1u32 << CameraPreviewTable::VIEW_H.word());
const ALL_WORDS_MASK: u32 = (1u32 << CameraPreviewTable::DESC.words()) - 1;

const _: () = {
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::MIRROR.word());
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::ORIENTATION_LOCK.word());
    assert!(CameraPreviewTable::FIT.word() == CameraPreviewTable::SAMPLING.word());
    assert!(CameraResizeMode::Cover as usize == 0);
    assert!(CameraResizeMode::Contain as usize == 1);
    assert!(CameraResizeMode::Fill as usize == 2);
    assert!(CameraResizeMode::None as usize == 3);
    assert!(CameraResizeMode::ScaleDown as usize == 4);
};

use nativeview_abi::format_u32_ascii;

/// Zero-allocation static CSS lookup for `object-fit` + independent `scale` mirroring (avoids
/// clobbering `el.style.transform` owned by NV `Transform` tables) + pixelated sampling, indexed by
/// [`CameraResizeMode`] and [`CameraMirrorMode`]. `auto` writes no `scale` (the camera host sets it
/// per session); `never` writes `scale:none`, so leaving `auto` always rewrites the style and drops
/// the host's `scale`.
#[inline]
const fn preview_inline_css(
    fit: CameraResizeMode,
    mirror: CameraMirrorMode,
    sampling: ImageSampling,
) -> &'static str {
    const TABLE: [[[&str; 2]; 3]; 5] = [
        [
            ["object-fit:cover;", "object-fit:cover;image-rendering:pixelated;"],
            ["object-fit:cover;scale:none;", "object-fit:cover;scale:none;image-rendering:pixelated;"],
            ["object-fit:cover;scale:-1 1;", "object-fit:cover;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:contain;", "object-fit:contain;image-rendering:pixelated;"],
            ["object-fit:contain;scale:none;", "object-fit:contain;scale:none;image-rendering:pixelated;"],
            ["object-fit:contain;scale:-1 1;", "object-fit:contain;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:fill;", "object-fit:fill;image-rendering:pixelated;"],
            ["object-fit:fill;scale:none;", "object-fit:fill;scale:none;image-rendering:pixelated;"],
            ["object-fit:fill;scale:-1 1;", "object-fit:fill;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:none;", "object-fit:none;image-rendering:pixelated;"],
            ["object-fit:none;scale:none;", "object-fit:none;scale:none;image-rendering:pixelated;"],
            ["object-fit:none;scale:-1 1;", "object-fit:none;scale:-1 1;image-rendering:pixelated;"],
        ],
        [
            ["object-fit:scale-down;", "object-fit:scale-down;image-rendering:pixelated;"],
            ["object-fit:scale-down;scale:none;", "object-fit:scale-down;scale:none;image-rendering:pixelated;"],
            ["object-fit:scale-down;scale:-1 1;", "object-fit:scale-down;scale:-1 1;image-rendering:pixelated;"],
        ],
    ];
    TABLE[fit as usize][mirror as usize][matches!(sampling, ImageSampling::Nearest) as usize]
}

/// `WebTableSystem` plugin for [`CameraPreviewTable`] (`nv.camera.preview`).
///
/// Renders `<video autoplay playsinline muted>` with declarative `object-fit` and `scale:-1 1`
/// mirroring for `always` (the host mirrors `auto`), and asks the browser camera host to bind the
/// stream in Step 6 (`sync_connected`). The host releases the stream of removed elements.
#[derive(Debug, Default)]
pub struct CameraWebSystem;

impl CameraWebSystem {
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    /// Asks the camera host to (re)bind `el` (see [`PREVIEW_EVENT`]).
    #[cfg(target_arch = "wasm32")]
    fn request_bind(el: &web_sys::Element) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        if let Ok(event) = web_sys::Event::new_with_event_init_dict(PREVIEW_EVENT, &init) {
            let _ = el.dispatch_event(&event);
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
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::INLINE_CSS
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
        out.push_str(preview_inline_css(row.fit(), row.mirror(), row.sampling()));
        row.framing().write_css_position_and_view_box(out);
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
            let session_str = format_u32_ascii(row.session_id().0, &mut session_buf);
            ctx.set_attr(node, SESSION_ATTR, session_str);
        }
        if style_dirty {
            ctx.set_attr(node, "data-nv-camera-fit", row.fit().as_str());
            ctx.set_attr(node, MIRROR_ATTR, row.mirror().as_str());
            ctx.set_attr(
                node,
                "data-nv-camera-orientation",
                row.orientation_lock().as_str(),
            );
        }
        ctx.request_connected_sync(node);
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
