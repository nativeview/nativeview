//! `WebTableSystem` DOM & zero-reload SSR presentation adapter for [`VideoPlayer`] (`nv.video_player`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_video::{
    validate_media_uri, ImageSampling, MediaUriSchemePolicy, VideoPlayer, VideoResizeMode,
};

use crate::shared::WebVideoShared;

static NEXT_SYSTEM_ID: AtomicU64 = AtomicU64::new(1);

const FIT_SAMPLING_INLINE_CSS: [[&str; 2]; 3] = [
    ["object-fit:contain;", "object-fit:contain;image-rendering:pixelated;"],
    ["object-fit:cover;", "object-fit:cover;image-rendering:pixelated;"],
    ["object-fit:fill;", "object-fit:fill;image-rendering:pixelated;"],
];

const _: () = {
    assert!(VideoResizeMode::Contain as usize == 0);
    assert!(VideoResizeMode::Cover as usize == 1);
    assert!(VideoResizeMode::Fill as usize == 2);
};

#[inline]
const fn video_inline_css(fit: VideoResizeMode, sampling: ImageSampling) -> &'static str {
    FIT_SAMPLING_INLINE_CSS[fit as usize][matches!(sampling, ImageSampling::Nearest) as usize]
}

/// `WebTableSystem` plugin for [`VideoPlayer`] (`nv.video_player`, 0 commands, 0 table events).
///
/// Shares a per-surface [`WebVideoShared`] registry with [`crate::WebVideo`]:
/// - `write_ssr_attrs` emits `playsinline`, `controls`, validated `poster`, and validated `src`
///   from `initial_src` strictly when `session_id == 0`.
/// - `commit_node` updates `controls`, validated `poster`, and `object-fit` inline CSS, and NEVER
///   writes `src` (preserving zero-reload SSR hydration).
/// - `sync_connected` binds the `<video>` element to `session_id`, adopting matching SSR `src`
///   without reloading and synthesizing `ready` if `readyState >= 1`.
pub struct VideoWebSystem {
    system_id: u64,
    shared: Arc<WebVideoShared>,
}

impl Default for VideoWebSystem {
    fn default() -> Self {
        Self::new(Arc::new(WebVideoShared::new()))
    }
}

impl VideoWebSystem {
    /// Creates a [`VideoWebSystem`] wired to the per-surface [`WebVideoShared`] registry.
    #[must_use]
    pub fn new(shared: Arc<WebVideoShared>) -> Self {
        let system_id = loop {
            let id = NEXT_SYSTEM_ID.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                break id;
            }
        };
        Self { system_id, shared }
    }

    #[must_use]
    #[inline]
    pub fn shared(&self) -> &Arc<WebVideoShared> {
        &self.shared
    }
}

impl Drop for VideoWebSystem {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        crate::wasm_impl::detach_system(self.system_id, &self.shared);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (self.system_id, &self.shared);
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
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::REMOVE_NODE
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
        if let Ok(poster) = validate_media_uri(row.poster_uri(), MediaUriSchemePolicy::Web) {
            write_attr("poster", poster, out);
        }
        if row.session_id() == 0
            && let Ok(src) = validate_media_uri(row.initial_src(), MediaUriSchemePolicy::Web)
        {
            write_attr("src", src, out);
        }
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        let Some(row) = store.try_row::<VideoPlayer>(node) else {
            return;
        };
        out.push_str(video_inline_css(row.fit(), row.sampling()));
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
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
        if let Ok(poster) = validate_media_uri(row.poster_uri(), MediaUriSchemePolicy::Web) {
            ctx.set_attr(node, "poster", poster);
        } else {
            ctx.remove_attr(node, "poster");
        }
        ctx.set_inline_css(node, video_inline_css(row.fit(), row.sampling()).to_owned());
        ctx.request_connected_sync(node);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        #[cfg(target_arch = "wasm32")]
        crate::wasm_impl::detach_node(self.system_id, node.raw(), &self.shared);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (self.system_id, node);
    }

    fn reset(&self) {
        #[cfg(target_arch = "wasm32")]
        crate::wasm_impl::detach_system(self.system_id, &self.shared);
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<VideoPlayer>(node) {
            crate::wasm_impl::sync_connected_element(
                self.system_id,
                node.raw(),
                el,
                row.session_id(),
                &self.shared,
            );
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(row) = store.try_row::<VideoPlayer>(node) {
            crate::wasm_impl::sync_connected_element(
                self.system_id,
                node.raw(),
                el,
                row.session_id(),
                &self.shared,
            );
        }
    }
}

#[cfg(test)]
mod sampling_tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_store::{ChangeSet, NodeStore};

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
        web.table_registry_mut().register(VideoWebSystem::default());
        web.commit(&store, &changes).expect("commit nearest");
        assert_eq!(
            web.renderer().plugin_inline_css(node),
            Some("object-fit:contain;image-rendering:pixelated;")
        );
        let html = web.render_html(&store);
        assert!(html.contains("image-rendering:pixelated;"), "{html}");
    }
}
