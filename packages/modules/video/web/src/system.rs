//! `WebTableSystem` DOM & zero-reload SSR presentation adapter for [`VideoPlayer`] (`nv.video_player`).
//!
//! Renders `<video playsinline data-nv-video-session="N">` elements and dispatches bubbling
//! [`VIDEO_BIND_EVENT`] on connect/retag so the browser video host (`js/host.js`) binds the
//! session, adopts matching SSR `src` without reloading, and releases removed elements.

use nativeview_abi::format_u32_ascii;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableRegistry, WebTableSystem,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_video::{
    validate_media_uri, ImageSampling, MediaUriSchemePolicy, VideoPlayer, VideoResizeMode,
};

/// Bubbling DOM event dispatched on `<video>` elements to ask the JS host to (re)bind them.
pub const VIDEO_BIND_EVENT: &str = "nvvideoplayer";
/// DOM attribute naming a `<video>` element's session id (`0` = unbound).
pub const VIDEO_SESSION_ATTR: &str = "data-nv-video-session";
/// DOM attribute carrying a validated initial media URI for a session-less `<video>` element.
pub const VIDEO_INITIAL_SRC_ATTR: &str = "data-nv-video-initial-src";
/// DOM attribute signaling desired Picture-in-Picture state (`"1"` = enter, absent = exit).
pub const VIDEO_PIP_ATTR: &str = "data-nv-video-pip";
/// DOM attribute carrying the authoritative Picture-in-Picture request generation (`0` omitted).
pub const VIDEO_PIP_GEN_ATTR: &str = "data-nv-video-pip-gen";

const BIND_SYNC_WORDS: u32 = (1u32 << VideoPlayer::SESSION_ID.word())
    | (1u32 << VideoPlayer::INITIAL_SRC.word())
    | (1u32 << VideoPlayer::PIP.word())
    | (1u32 << VideoPlayer::PIP_REQUEST_GEN.word());

const FIT_SAMPLING_INLINE_CSS: [[&str; 2]; 5] = [
    ["object-fit:contain;", "object-fit:contain;image-rendering:pixelated;"],
    ["object-fit:cover;", "object-fit:cover;image-rendering:pixelated;"],
    ["object-fit:fill;", "object-fit:fill;image-rendering:pixelated;"],
    ["object-fit:none;", "object-fit:none;image-rendering:pixelated;"],
    ["object-fit:scale-down;", "object-fit:scale-down;image-rendering:pixelated;"],
];

const _: () = {
    assert!(VideoResizeMode::Contain as usize == 0);
    assert!(VideoResizeMode::Cover as usize == 1);
    assert!(VideoResizeMode::Fill as usize == 2);
    assert!(VideoResizeMode::None as usize == 3);
    assert!(VideoResizeMode::ScaleDown as usize == 4);
};

#[inline]
const fn video_inline_css(fit: VideoResizeMode, sampling: ImageSampling) -> &'static str {
    FIT_SAMPLING_INLINE_CSS[fit as usize][matches!(sampling, ImageSampling::Nearest) as usize]
}

/// Zero-state `WebTableSystem` plugin for [`VideoPlayer`] (`nv.video_player`, 0 commands, 0 table events).
///
/// - `write_ssr_attrs` emits `playsinline`, `controls`, validated `poster`, `data-nv-video-session`,
///   and validated `src` from `initial_src` strictly when `session_id == 0`.
/// - `commit_node` updates `controls`, validated `poster`, `data-nv-video-session`, and `object-fit`
///   inline CSS, and NEVER writes `src` (preserving zero-reload SSR hydration).
/// - `sync_connected` / `sync_retagged_element` dispatches bubbling [`VIDEO_BIND_EVENT`] so
///   `js/host.js` binds the `<video>` element to its session and adopts matching SSR `src`.
#[derive(Debug, Default, Clone, Copy)]
pub struct VideoWebSystem;

/// Registers [`VideoWebSystem`] into a [`WebTableRegistry`].
#[inline]
pub fn register_video_web_tables(registry: &mut WebTableRegistry) {
    registry.register(VideoWebSystem);
}

/// Installs [`VideoWebSystem`] on a [`WebBackend`].
#[inline]
pub fn install_video_web(backend: &mut WebBackend) {
    backend.register_table_system(VideoWebSystem);
}

impl VideoWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
    }

    #[cfg(target_arch = "wasm32")]
    fn request_bind(el: &web_sys::Element) {
        let init = web_sys::EventInit::new();
        init.set_bubbles(true);
        if let Ok(event) = web_sys::Event::new_with_event_init_dict(VIDEO_BIND_EVENT, &init) {
            let _ = el.dispatch_event(&event);
        }
    }
}

impl WebTableSystem for VideoWebSystem {
    fn slot(&self) -> TableSlot {
        VideoPlayer::slot()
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
        let Some(row) = store.try_row::<VideoPlayer>(node) else {
            return;
        };
        out.push_str(" playsinline");
        if row.controls() {
            out.push_str(" controls");
        }
        if row.pip() {
            write_attr(VIDEO_PIP_ATTR, "1", out);
        }
        let pip_gen = row.pip_request_gen();
        if pip_gen != 0 {
            let mut gen_buf = [0u8; 10];
            write_attr(VIDEO_PIP_GEN_ATTR, format_u32_ascii(pip_gen, &mut gen_buf), out);
        }
        if let Ok(poster) = validate_media_uri(row.poster_uri(), MediaUriSchemePolicy::Web) {
            write_attr("poster", poster, out);
        }
        let sid = row.session_id().0;
        if sid == 0 {
            if let Ok(src) = validate_media_uri(row.initial_src(), MediaUriSchemePolicy::Web) {
                write_attr("src", src, out);
            }
        } else {
            let mut buf = [0u8; 10];
            write_attr(VIDEO_SESSION_ATTR, format_u32_ascii(sid, &mut buf), out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<VideoPlayer>(node) else {
            return;
        };
        out.push_str(video_inline_css(row.fit(), row.sampling()));
        row.framing().write_css_position_and_view_box(out);
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(row) = store.try_row::<VideoPlayer>(node) else {
            return;
        };
        // NEVER write `src` in `commit_node` so SSR-hydrated `<video src="...">` never reloads!
        ctx.set_attr(node, "playsinline", "");
        if row.controls() {
            ctx.set_attr(node, "controls", "");
        } else {
            ctx.remove_attr(node, "controls");
        }
        if row.pip() {
            ctx.set_attr(node, VIDEO_PIP_ATTR, "1");
        } else {
            ctx.remove_attr(node, VIDEO_PIP_ATTR);
        }
        let pip_gen = row.pip_request_gen();
        if pip_gen != 0 {
            let mut gen_buf = [0u8; 10];
            ctx.set_attr(node, VIDEO_PIP_GEN_ATTR, format_u32_ascii(pip_gen, &mut gen_buf));
        } else {
            ctx.remove_attr(node, VIDEO_PIP_GEN_ATTR);
        }
        if let Ok(poster) = validate_media_uri(row.poster_uri(), MediaUriSchemePolicy::Web) {
            ctx.set_attr(node, "poster", poster);
        } else {
            ctx.remove_attr(node, "poster");
        }
        let sid = row.session_id().0;
        if sid == 0 {
            ctx.remove_attr(node, VIDEO_SESSION_ATTR);
            if let Ok(src) = validate_media_uri(row.initial_src(), MediaUriSchemePolicy::Web) {
                ctx.set_attr(node, VIDEO_INITIAL_SRC_ATTR, src);
            } else {
                ctx.remove_attr(node, VIDEO_INITIAL_SRC_ATTR);
            }
        } else {
            let mut buf = [0u8; 10];
            ctx.set_attr(node, VIDEO_SESSION_ATTR, format_u32_ascii(sid, &mut buf));
            ctx.remove_attr(node, VIDEO_INITIAL_SRC_ATTR);
        }
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        if sync_all || (dirty_words & BIND_SYNC_WORDS) != 0 {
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

#[cfg(test)]
mod sampling_tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn video_web_system_emits_pixelated_css_only_for_nearest_sampling() {
        assert_eq!(
            video_inline_css(VideoResizeMode::Contain, ImageSampling::Auto),
            "object-fit:contain;"
        );
        assert_eq!(
            video_inline_css(VideoResizeMode::Cover, ImageSampling::Linear),
            "object-fit:cover;"
        );
        assert_eq!(
            video_inline_css(VideoResizeMode::Fill, ImageSampling::High),
            "object-fit:fill;"
        );
        assert_eq!(
            video_inline_css(VideoResizeMode::Contain, ImageSampling::Nearest),
            "object-fit:contain;image-rendering:pixelated;"
        );
        assert_eq!(
            video_inline_css(VideoResizeMode::Cover, ImageSampling::Nearest),
            "object-fit:cover;image-rendering:pixelated;"
        );

        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<VideoPlayer>(n)
                .fit(VideoResizeMode::Contain)
                .sampling(ImageSampling::Nearest);
            tx.commit_into(&mut changes);
            n
        };

        let mut web = WebBackend::new();
        web.table_registry_mut().register(VideoWebSystem);
        web.commit(&store, &changes).expect("commit nearest");
        let mut css = String::new();
        VideoWebSystem.write_inline_css(&store, node, &mut css);
        assert_eq!(css, "object-fit:contain;image-rendering:pixelated;");
        let html = web.render_html(&store);
        assert!(html.contains("image-rendering:pixelated;"), "{html}");
    }
}
