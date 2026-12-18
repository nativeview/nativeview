//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.image` ([`ImageWebSystem`]).
//!
//! Renders [`nativeview_image::Image`] nodes as void `<img>` elements with sanitized `src` / `alt`
//! attributes, optional opt-in `loading="lazy"` (always emitted before `src`), optional intrinsic
//! `width` / `height` HTML attributes, and content-addressed `object-fit` / `image-rendering` CSS
//! declarations. Bundled `asset://<rel>` sources map to document-base-relative `assets/<rel>` URLs
//! ([`nativeview_assets::asset_web_url`]) under the same path policy as every native leaf.
//!
//! ## Registration
//!
//! ```rust
//! let mut web = nativeview_backend_web::WebBackend::new();
//! web.table_registry_mut().register(nativeview_image_web::ImageWebSystem::new());
//! ```

use std::borrow::Cow;

use nativeview_backend_web::css::format_plugin_class;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    is_safe_web_url, ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_image::{read_image_src, Image, ImageFit, ImageSampling, ImageSrcView};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::Layout;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

mod framing;

#[cfg(target_arch = "wasm32")]
mod emulation;

const SRC_WORD_MASK: u32 = 1u32 << Image::SRC.word();
/// Words whose change can start, update or stop the `object-view-box` emulation.
const FRAMING_WORD_MASK: u32 = SRC_WORD_MASK
    | (1u32 << Image::FIT.word())
    | (1u32 << Image::POSITION_X.word())
    | (1u32 << Image::POSITION_Y.word())
    | (1u32 << Image::VIEW_X.word())
    | (1u32 << Image::VIEW_Y.word())
    | (1u32 << Image::VIEW_W.word())
    | (1u32 << Image::VIEW_H.word());
const ALT_WORD_MASK: u32 = 1u32 << Image::ALT.word();
const DIMS_WORD_MASK: u32 =
    (1u32 << Image::INTRINSIC_WIDTH.word()) | (1u32 << Image::INTRINSIC_HEIGHT.word());

const _: () = {
    assert!(Image::FIT.word() != Image::SRC.word());
    assert!(Image::SAMPLING.word() != Image::SRC.word());
    assert!(Image::ALT.word() != Image::SRC.word());
    assert!(Image::INTRINSIC_WIDTH.word() != Image::SRC.word());
    assert!(Image::INTRINSIC_HEIGHT.word() != Image::SRC.word());
    assert!(Image::FIT.word() != Image::ALT.word());
    assert!(Image::SAMPLING.word() != Image::ALT.word());
    assert!(Image::INTRINSIC_WIDTH.word() != Image::ALT.word());
    assert!(Image::INTRINSIC_HEIGHT.word() != Image::ALT.word());
};

/// The `src` attribute for `url`: `asset://` mapped (and dropped when its path is invalid), any
/// other URL only when [`is_safe_web_url`].
fn web_image_src(url: &str) -> Option<Cow<'_, str>> {
    match nativeview_assets::asset_web_url(url) {
        Some(mapped) => mapped.ok().map(Cow::Owned),
        None => is_safe_web_url(url).then_some(Cow::Borrowed(url)),
    }
}

#[inline]
fn is_data_uri(url: &str) -> bool {
    url.trim_start()
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("data:"))
}

/// Returns `true` when `node` explicitly opts into `loading="lazy"` via [`HtmlDataAttrs`]
/// (`data-loading="lazy"` / `loading="lazy"`).
fn wants_lazy_loading(store: &NodeStore, node: NodeId) -> bool {
    let Some(row) = store.try_row::<HtmlDataAttrs>(node) else {
        return false;
    };
    let Some(list) = store.resource::<DataAttrList>(row.entries()) else {
        return false;
    };
    list.iter().any(|(k, v)| {
        (k == "loading" || k == "data-loading") && v.eq_ignore_ascii_case("lazy")
    })
}

#[inline]
fn format_u16(mut value: u16, buf: &mut [u8; 5]) -> &str {
    let mut idx = buf.len();
    loop {
        idx -= 1;
        buf[idx] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[idx..]).unwrap_or("0")
}

/// CSS `object-fit` keyword written for `fit`.
#[inline]
#[must_use]
pub const fn image_fit_css(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Cover => "cover",
        ImageFit::Contain => "contain",
        ImageFit::Fill => "fill",
        ImageFit::None => "none",
        ImageFit::ScaleDown => "scale-down",
    }
}

/// [`WebTableSystem`] plugin for [`Image`] (`nv.image`).
///
/// - `tag_name`: `"img"` (void HTML element).
/// - `write_ssr_attrs` & `commit_node`: syncs opt-in `loading="lazy"` (always written before
///   `src` per HTML §4.8.4.3.5 when `HtmlDataAttrs` sets `loading=lazy` on a non-`data:` URL),
///   sanitized `src` (only safe URLs from [`ImageSrcView::Url`], `asset://` mapped to
///   `assets/<rel>`), non-empty `alt`, and `width`/`height` HTML attributes when both
///   `intrinsic_width` and `intrinsic_height` are positive.
/// - `write_structural_css`: emits `object-fit:<fit>;`, `object-position` / `object-view-box`
///   for a non-centered or cropped [`nativeview_image::Framing`], (only for
///   [`ImageSampling::Nearest`]) `image-rendering:pixelated;`, and `height:auto;` / `width:auto;`
///   when intrinsic `width`/`height` HTML attributes are emitted alongside a single-axis CSS size
///   constraint so browsers transfer the intrinsic aspect ratio instead of falling back to the raw
///   pixel attribute on the other axis.
/// - `resolve_style` / `sync_connected`: where the browser lacks `object-view-box`
///   ([`nativeview_backend_web::WebCap::ObjectViewBox`]), a cropped image hides its own content
///   under the matching `@supports not (...)` rule and is painted from the shared placement by
///   the live emulation (background + padding clip, `ResizeObserver` while tracked).
#[derive(Debug, Clone)]
pub struct ImageWebSystem {
    /// Tells this surface's nodes from other surfaces' in the shared emulation state.
    #[cfg(target_arch = "wasm32")]
    system_id: u64,
}

impl Default for ImageWebSystem {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl ImageWebSystem {
    #[must_use]
    #[inline]
    pub fn new() -> Self {
        #[cfg(target_arch = "wasm32")]
        static NEXT_SYSTEM_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            #[cfg(target_arch = "wasm32")]
            system_id: NEXT_SYSTEM_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
}

impl WebTableSystem for ImageWebSystem {
    #[inline]
    fn slot(&self) -> TableSlot {
        Image::slot()
    }

    #[inline]
    fn priority(&self) -> u8 {
        100
    }

    #[inline]
    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::TAG
            | WebTableCaps::SSR_ATTRS
            | WebTableCaps::STRUCTURAL_CSS
            | WebTableCaps::INLINE_CSS
            | WebTableCaps::STYLE | WebTableCaps::STYLE_BY_ROW
            | WebTableCaps::FRAME_HOOKS
    }

    #[inline]
    fn tag_name<'a>(&self, _store: &'a NodeStore, _node: NodeId) -> Option<&'a str> {
        Some("img")
    }

    fn write_ssr_attrs(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(img) = store.try_row::<Image>(node) else {
            return;
        };
        if let Some(ImageSrcView::Url(url)) = read_image_src(store, img.src())
            && let Some(src) = web_image_src(url)
        {
            if !is_data_uri(&src) && wants_lazy_loading(store, node) {
                write_attr("loading", "lazy", out);
            }
            write_attr("src", &src, out);
        }
        let alt = img.alt();
        if !alt.is_empty() {
            write_attr("alt", alt, out);
        }
        if let (Some(w), Some(h)) = (
            img.intrinsic_width().filter(|&v| v > 0),
            img.intrinsic_height().filter(|&v| v > 0),
        ) {
            let mut w_buf = [0u8; 5];
            let mut h_buf = [0u8; 5];
            write_attr("width", format_u16(w, &mut w_buf), out);
            write_attr("height", format_u16(h, &mut h_buf), out);
        }
    }

    /// The live `object-view-box` emulation's placement, so the core's inline-style write keeps it.
    fn write_inline_css(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {
        #[cfg(target_arch = "wasm32")]
        emulation::write_inline_css(self.system_id, _node, _out);
    }

    fn write_structural_css(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut String,
    ) {
        let Some(img) = store.try_row::<Image>(node) else {
            return;
        };
        let framing = img.framing();
        out.push_str("object-fit:");
        out.push_str(image_fit_css(framing.fit));
        out.push(';');
        framing::write_framing_css(framing, out);
        if img.sampling() == ImageSampling::Nearest {
            out.push_str("image-rendering:pixelated;");
        }
        // HTML `width`/`height` attributes act as presentational hints (`width: Wpx; height: Hpx;`).
        // Because core layout CSS omits `Dimension::Auto` axes, constraining only one axis in CSS
        // (e.g. `width: 100%` or `max-width: 100%`) would otherwise leave the unconstrained axis
        // pinned to the raw HTML pixel attribute. Emit `height:auto;` (or `width:auto;`) so the
        // browser preserves the intrinsic aspect ratio with zero CLS.
        if img.intrinsic_width().is_some_and(|v| v > 0)
            && img.intrinsic_height().is_some_and(|v| v > 0)
            && let Some(layout) = store.try_row::<Layout>(node)
        {
            let width_auto = layout.width().is_auto();
            let height_auto = layout.height().is_auto();
            let width_constrained = !width_auto || !layout.max_width().is_auto();
            let height_constrained = !height_auto || !layout.max_height().is_auto();
            if height_auto && width_constrained {
                out.push_str("height:auto;");
            } else if width_auto && height_constrained {
                out.push_str("width:auto;");
            }
        }
    }

    fn resolve_style(
        &self,
        store: &NodeStore,
        node: NodeId,
        _id_scope: Option<&str>,
        out: &mut ResolvedNodeStyle,
    ) {
        if store.try_row::<Image>(node).is_none_or(|img| img.framing().view_box.is_full()) {
            return;
        }
        let cond = framing::unsupported_condition();
        let decls = framing::HIDDEN_CONTENT_DECLS;
        let class = format_plugin_class(out.class_naming(), "nv-img-vb-", &[cond.as_bytes(), decls.as_bytes()]);
        out.push_supports_class_rule(class, &cond, decls.to_owned());
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_connected(&self, store: &NodeStore, node: NodeId, el: &web_sys::Element) {
        if let Some(img) = store.try_row::<Image>(node) {
            emulation::sync(self.system_id, node, el, img.framing());
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_retagged_element(&self, store: &NodeStore, node: NodeId, _tag: &str, el: &web_sys::Element) {
        self.sync_connected(store, node, el);
    }

    #[cfg(target_arch = "wasm32")]
    fn after_live_commit(
        &self,
        _store: &NodeStore,
        _live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        emulation::after_commit();
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(img) = store.try_row::<Image>(node) else {
            ctx.remove_attr(node, "loading");
            ctx.remove_attr(node, "src");
            ctx.remove_attr(node, "alt");
            ctx.remove_attr(node, "width");
            ctx.remove_attr(node, "height");
            return;
        };
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        if sync_all || (dirty_words & FRAMING_WORD_MASK) != 0 {
            ctx.request_connected_sync(node);
        }
        if sync_all || (dirty_words & SRC_WORD_MASK) != 0 {
            if let Some(ImageSrcView::Url(url)) = read_image_src(store, img.src())
                && let Some(src) = web_image_src(url)
            {
                // Set `loading` before `src` so dynamic DOM `<img>` nodes defer fetches per HTML §4.8.4.3.5.
                if !is_data_uri(&src) && wants_lazy_loading(store, node) {
                    ctx.set_attr_if_changed(node, "loading", "lazy");
                } else {
                    ctx.remove_attr(node, "loading");
                }
                ctx.set_attr_if_changed(node, "src", &src);
            } else {
                ctx.remove_attr(node, "src");
                ctx.remove_attr(node, "loading");
            }
        }
        if sync_all || (dirty_words & ALT_WORD_MASK) != 0 {
            let alt = img.alt();
            if !alt.is_empty() {
                ctx.set_attr_if_changed(node, "alt", alt);
            } else {
                ctx.remove_attr(node, "alt");
            }
        }
        if sync_all || (dirty_words & DIMS_WORD_MASK) != 0 {
            if let (Some(w), Some(h)) = (
                img.intrinsic_width().filter(|&v| v > 0),
                img.intrinsic_height().filter(|&v| v > 0),
            ) {
                let mut w_buf = [0u8; 5];
                let mut h_buf = [0u8; 5];
                ctx.set_attr_if_changed(node, "width", format_u16(w, &mut w_buf));
                ctx.set_attr_if_changed(node, "height", format_u16(h, &mut h_buf));
            } else {
                ctx.remove_attr(node, "width");
                ctx.remove_attr(node, "height");
            }
        }
    }
}

#[cfg(test)]
mod tests;
