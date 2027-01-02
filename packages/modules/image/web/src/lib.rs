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
use std::fmt::Write as _;

use nativeview_backend_web::css::format_plugin_class;
use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{
    is_safe_web_url, ResolvedNodeStyle, WebSystemCommitCtx, WebTableCaps, WebTableSystem,
};
use nativeview_image::{
    read_image_src, sanitize_srcset_with, validate_sizes, Image, ImageFit, ImageFlags,
    ImageSampling, ImageSrcView,
};
use nativeview_store::{NodeId, NodeStore, NvTable, StackStr, TableSlot};
use nativeview_tables::tables::Layout;
use nativeview_web_html::{DataAttrList, HtmlDataAttrs};

pub mod capture;
mod encoded_bytes;
mod framing;

#[cfg(target_arch = "wasm32")]
mod blur_up;
#[cfg(target_arch = "wasm32")]
mod emulation;
#[cfg(target_arch = "wasm32")]
mod error_events;

#[cfg(target_arch = "wasm32")]
pub use capture::{with_excluded_elements, ExclusionRestoreGuard};
pub use capture::{
    build_foreign_object_svg, decode_web_capture_data_url, encode_web_capture_bounded,
    encode_web_capture_bounded_with_downscale, WebCaptureBackend, WebCaptureFrame,
    DATA_CAPTURE_EXCLUDE_ATTR,
};
pub use encoded_bytes::{encode_ssr_data_uri, MAX_SSR_INLINE_IMAGE_BYTES};

const SRC_WORD_MASK: u32 = 1u32 << Image::SRC.word();
const FLAGS_WORD_MASK: u32 = 1u32 << Image::PRESENTATION_FLAGS.word();
const RESPONSIVE_WORD_MASK: u32 = (1u32 << Image::SRCSET.word())
    | (1u32 << Image::SIZES.word())
    | (1u32 << Image::PLACEHOLDER_URI.word());
/// Words whose change can start, update or stop the `object-view-box` / `EncodedBytes` / blur-up sync.
const FRAMING_WORD_MASK: u32 = SRC_WORD_MASK
    | FLAGS_WORD_MASK
    | RESPONSIVE_WORD_MASK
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

/// Returns `true` when `node` opts into `loading="lazy"` via `ImageFlags::LAZY_LOAD` or
/// [`HtmlDataAttrs`] (`data-loading="lazy"` / `loading="lazy"`).
fn wants_lazy_loading(store: &NodeStore, node: NodeId, flags: ImageFlags) -> bool {
    if flags.contains(ImageFlags::LAZY_LOAD) {
        return true;
    }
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

/// Sanitizes a responsive `srcset` string, mapping `asset://` candidates to `assets/<rel>` and
/// dropping unsafe URLs.
fn web_image_srcset(raw: &str) -> String {
    if raw.trim().is_empty() {
        return String::new();
    }
    sanitize_srcset_with(raw, web_image_src)
}

#[inline]
fn fmt_u16_stack(value: u16) -> StackStr<8> {
    let mut s = StackStr::<8>::new();
    let _ = write!(s, "{value}");
    s
}

/// CSS `object-fit` keyword written for `fit`.
#[inline]
#[must_use]
pub const fn image_fit_css(fit: ImageFit) -> &'static str {
    fit.css_keyword()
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
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
struct SystemDropGuard(u64);

#[cfg(target_arch = "wasm32")]
impl Drop for SystemDropGuard {
    fn drop(&mut self) {
        encoded_bytes::wasm::dispose_system(self.0);
        error_events::dispose_system(self.0);
        blur_up::dispose_system(self.0);
    }
}

#[derive(Debug, Clone)]
pub struct ImageWebSystem {
    /// Tells this surface's nodes from other surfaces' in shared emulation/blob/reveal state,
    /// releasing all system-owned resources when the last clone drops.
    #[cfg(target_arch = "wasm32")]
    system: std::sync::Arc<SystemDropGuard>,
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
            system: std::sync::Arc::new(SystemDropGuard(
                NEXT_SYSTEM_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )),
        }
    }

    #[cfg(target_arch = "wasm32")]
    #[inline]
    fn system_id(&self) -> u64 {
        self.system.0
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
            | WebTableCaps::ROOT_LISTENERS
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        use wasm_bindgen::JsCast;
        error_events::set_event_sinks(self.system_id(), ctx.sinks.clone());
        if !ctx.is_attached() {
            let sinks = ctx.sinks.clone();
            // HTML `<img>` `"error"` events do not bubble, so capture on the surface root catches
            // every live image load failure with zero per-node listener overhead.
            ctx.on_root("error", true, move |ev| {
                let Some(root) = ev.current_target().and_then(|r| r.dyn_into().ok()) else { return };
                let Some((_, chain)) =
                    nativeview_backend_web::node_element_target::<web_sys::HtmlImageElement>(&ev, &root)
                else {
                    return;
                };
                let node = chain[0].0;
                sinks.emit(|q, sid, ts| q.push_custom(sid, node, ts, "error", &[]));
            });
        }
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
        let flags = img.image_flags();
        match read_image_src(store, img.src()) {
            Some(ImageSrcView::Url(url)) => {
                if let Some(src) = web_image_src(url) {
                    if !is_data_uri(&src) && wants_lazy_loading(store, node, flags) {
                        write_attr("loading", "lazy", out);
                    }
                    let srcset = web_image_srcset(img.srcset());
                    if !srcset.is_empty() {
                        if let Some(sizes) = validate_sizes(img.sizes()) {
                            write_attr("sizes", sizes, out);
                        }
                        write_attr("srcset", &srcset, out);
                    }
                    write_attr("src", &src, out);
                }
            }
            Some(ImageSrcView::EncodedBytes(bytes)) => {
                if let Some(data_uri) = encode_ssr_data_uri(bytes) {
                    write_attr("src", &data_uri, out);
                }
            }
            None => {}
        }
        let alt = img.alt();
        if !alt.is_empty() {
            write_attr("alt", alt, out);
        }
        if let (Some(w), Some(h)) = (
            img.intrinsic_width().filter(|&v| v > 0),
            img.intrinsic_height().filter(|&v| v > 0),
        ) {
            write_attr("width", fmt_u16_stack(w).as_str(), out);
            write_attr("height", fmt_u16_stack(h).as_str(), out);
        }
    }

    /// The live `object-view-box` emulation's placement, so the core's inline-style write keeps it.
    fn write_inline_css(&self, _store: &NodeStore, _node: NodeId, _out: &mut String) {
        #[cfg(target_arch = "wasm32")]
        emulation::write_inline_css(self.system_id(), _node, _out);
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
        let flags = img.image_flags();
        if flags.contains(ImageFlags::INSET_RING) {
            out.push_str("outline:1px solid color-mix(in srgb,currentColor 12%,transparent);outline-offset:-1px;");
        }
        if flags.contains(ImageFlags::BLUR_UP)
            && let Some(ph) = img.validated_placeholder_uri()
            && let Some(ph_url) = web_image_src(ph)
        {
            out.push_str("background-image:");
            encoded_bytes::write_css_url(&ph_url, out);
            out.push_str(";background-size:cover;background-position:center;background-repeat:no-repeat;");
        }
        // Reserved aspect-ratio box prevents CLS before image decode completes, paired with
        // single-axis `height:auto;` / `width:auto;` preservation.
        if let (Some(w), Some(h)) = (
            img.intrinsic_width().filter(|&v| v > 0),
            img.intrinsic_height().filter(|&v| v > 0),
        ) {
            out.push_str("aspect-ratio:");
            out.push_str(fmt_u16_stack(w).as_str());
            out.push('/');
            out.push_str(fmt_u16_stack(h).as_str());
            out.push(';');
            if let Some(layout) = store.try_row::<Layout>(node) {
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
            let sid = self.system_id();
            let src_id = img.src();
            let (bytes, has_url, src_content_hash) = match read_image_src(store, src_id) {
                Some(ImageSrcView::EncodedBytes(b)) => {
                    (Some(b), false, nativeview_abi::xxh64(b, b.len() as u64))
                }
                Some(ImageSrcView::Url(u)) => {
                    (None, web_image_src(u).is_some(), nativeview_abi::xxh64(u.as_bytes(), u.len() as u64))
                }
                None => (None, false, 0),
            };
            encoded_bytes::wasm::sync_encoded_bytes(sid, node, el, src_id, bytes, has_url);
            let has_source = has_url || bytes.is_some_and(|b| !b.is_empty());
            error_events::probe_failed_image(sid, node, el, (src_id, src_content_hash), has_source);
            let blur_enabled = img.image_flags().contains(ImageFlags::BLUR_UP)
                && img.validated_placeholder_uri().and_then(web_image_src).is_some()
                && !src_id.is_none();
            let srcset_hash = nativeview_abi::xxh64(img.srcset().as_bytes(), img.srcset().len() as u64);
            let emulation_owns_bg = !img.framing().view_box.is_full()
                && !nativeview_backend_web::web_caps().has(nativeview_backend_web::WebCap::ObjectViewBox);
            blur_up::sync(
                sid,
                node,
                el,
                (src_id, src_content_hash, srcset_hash),
                blur_enabled,
                emulation_owns_bg,
            );
            emulation::sync(sid, node, el, img.framing());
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
        live: &nativeview_abi::hash::HashMap<NodeId, web_sys::Element>,
    ) {
        encoded_bytes::wasm::after_commit(self.system_id(), live);
        error_events::after_commit(self.system_id(), live);
        blur_up::after_commit(self.system_id(), live);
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
            ctx.remove_attr(node, "sizes");
            ctx.remove_attr(node, "srcset");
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
        let src_dirty = sync_all || (dirty_words & SRC_WORD_MASK) != 0;
        let flags_dirty = sync_all || (dirty_words & FLAGS_WORD_MASK) != 0;
        let resp_dirty = sync_all || (dirty_words & RESPONSIVE_WORD_MASK) != 0;
        if src_dirty || flags_dirty || resp_dirty {
            let flags = img.image_flags();
            match read_image_src(store, img.src()) {
                Some(ImageSrcView::Url(url)) => {
                    if let Some(src) = web_image_src(url) {
                        // Keep `loading` & responsive attrs independent of `src` rewrites so
                        // fit/sampling/flag-only commits never rewrite an uncommitted `src`.
                        if src_dirty || flags_dirty {
                            if !is_data_uri(&src) && wants_lazy_loading(store, node, flags) {
                                ctx.set_attr_if_changed(node, "loading", "lazy");
                            } else {
                                ctx.remove_attr(node, "loading");
                            }
                        }
                        if src_dirty || resp_dirty {
                            let srcset = web_image_srcset(img.srcset());
                            if !srcset.is_empty() {
                                if let Some(sizes) = validate_sizes(img.sizes()) {
                                    ctx.set_attr_if_changed(node, "sizes", sizes);
                                } else {
                                    ctx.remove_attr(node, "sizes");
                                }
                                ctx.set_attr_if_changed(node, "srcset", &srcset);
                            } else {
                                ctx.remove_attr(node, "sizes");
                                ctx.remove_attr(node, "srcset");
                            }
                        }
                        if src_dirty {
                            ctx.set_attr_if_changed(node, "src", &src);
                        }
                    } else if src_dirty {
                        ctx.remove_attr(node, "src");
                        ctx.remove_attr(node, "srcset");
                        ctx.remove_attr(node, "sizes");
                        ctx.remove_attr(node, "loading");
                    }
                }
                Some(ImageSrcView::EncodedBytes(bytes)) if src_dirty => {
                    ctx.remove_attr(node, "loading");
                    ctx.remove_attr(node, "sizes");
                    ctx.remove_attr(node, "srcset");
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if let Some(data_uri) = encode_ssr_data_uri(bytes) {
                            ctx.set_attr_if_changed(node, "src", &data_uri);
                        } else {
                            ctx.remove_attr(node, "src");
                            if !bytes.is_empty() && nativeview_image::sniff_image_mime(bytes).is_none() {
                                ctx.events.push_custom(
                                    nativeview_store::SurfaceId::ROOT,
                                    node,
                                    nativeview_store::TimestampUs(0),
                                    "error",
                                    &[],
                                );
                            }
                        }
                    }
                    #[cfg(target_arch = "wasm32")]
                    {
                        let _ = bytes;
                        // Invalidate the plugin attribute mirror so returning to a previous URL A
                        // (`URL A -> EncodedBytes -> URL A`) writes `src="URL A"` before Blob revoke.
                        ctx.remove_attr(node, "src");
                        ctx.request_connected_sync(node);
                    }
                }
                Some(ImageSrcView::EncodedBytes(_)) => {}
                None if src_dirty => {
                    ctx.remove_attr(node, "src");
                    ctx.remove_attr(node, "srcset");
                    ctx.remove_attr(node, "sizes");
                    ctx.remove_attr(node, "loading");
                }
                None => {}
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
                ctx.set_attr_if_changed(node, "width", fmt_u16_stack(w).as_str());
                ctx.set_attr_if_changed(node, "height", fmt_u16_stack(h).as_str());
            } else {
                ctx.remove_attr(node, "width");
                ctx.remove_attr(node, "height");
            }
        }
    }
}

#[cfg(test)]
mod tests;
