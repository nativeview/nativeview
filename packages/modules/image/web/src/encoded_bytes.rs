//! Inline `ImageSrcView::EncodedBytes` rendering (zero-copy `Uint8Array::view` -> `Blob` URL on
//! `wasm32`, bounded `data:<mime>;base64,...` fallback for SSR) and live blur-up placeholder reveal
//! honoring `prefers-reduced-motion`.

use nativeview_image::sniff_image_mime;

/// Maximum inline byte payload emitted as a `data:<mime>;base64,...` URI during SSR (`64 KiB`).
pub const MAX_SSR_INLINE_IMAGE_BYTES: usize = 64 * 1024;

/// Encodes validated raster `bytes` (`<= 64 KiB`) as `data:<mime>;base64,...` in one pre-sized
/// allocation reusing [`crate::capture::encode_base64_into`]. Returns `None` when `bytes` is empty,
/// exceeds [`MAX_SSR_INLINE_IMAGE_BYTES`], or fails raster magic-byte sniffing.
#[must_use]
pub fn encode_ssr_data_uri(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > MAX_SSR_INLINE_IMAGE_BYTES {
        return None;
    }
    let mime = sniff_image_mime(bytes)?;
    let b64_len = bytes.len().div_ceil(3) * 4;
    let mut out = String::with_capacity(5 + mime.len() + 8 + b64_len);
    out.push_str("data:");
    out.push_str(mime);
    out.push_str(";base64,");
    crate::capture::encode_base64_into(bytes, &mut out);
    Some(out)
}

/// Appends a CSS `url("...")` escaped for double-quoted string safety.
pub(crate) fn write_css_url(url: &str, out: &mut String) {
    out.push_str("url(\"");
    for ch in url.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => out.push_str("\\a "),
            _ => out.push(ch),
        }
    }
    out.push_str("\")");
}

#[cfg(target_arch = "wasm32")]
pub(crate) mod wasm {
    use std::cell::RefCell;

    use nativeview_image::sniff_image_mime;
    use nativeview_store::{NodeId, ResourceId};
    use wasm_bindgen::{JsCast, JsValue};
    use web_sys::{Blob, BlobPropertyBag, Element, HtmlImageElement, Url};

    struct BlobEntry {
        system: u64,
        node: NodeId,
        /// `(ResourceId, payload_hash, payload_len)` catches same-ID ephemeral/wire rewrites.
        revision: (ResourceId, u64, usize),
        el: HtmlImageElement,
        url: String,
    }

    thread_local! {
        static BLOBS: RefCell<Vec<BlobEntry>> = const { RefCell::new(Vec::new()) };
    }

    /// Confines the `Uint8Array::view` borrow to a synchronous browser `Blob` snapshot with zero
    /// intervening Rust allocations or reentrant callbacks that could grow WASM linear memory.
    fn create_blob_from_bytes(raw: &[u8], mime: &str) -> Result<Blob, JsValue> {
        let bag = BlobPropertyBag::new();
        bag.set_type(mime);
        let parts = js_sys::Array::new();
        // SAFETY: `Uint8Array::view(raw)` borrows WASM linear memory directly; no Rust allocation
        // or reentrant callback executes before `Blob::new_with_u8_array_sequence_and_options`
        // synchronously snapshots the byte sequence into browser-owned Blob storage.
        unsafe {
            let view = js_sys::Uint8Array::view(raw);
            parts.push(&view);
            Blob::new_with_u8_array_sequence_and_options(&parts, &bag)
        }
    }

    /// Zero-copy `Uint8Array::view` -> `Blob` object URL handover for `ImageSrcView::EncodedBytes`.
    /// `has_url` says that the image now has a URL as its source, which the core has written.
    pub(crate) fn sync_encoded_bytes(
        system: u64,
        node: NodeId,
        el: &Element,
        src_id: ResourceId,
        bytes: Option<&[u8]>,
        has_url: bool,
    ) {
        let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
        let Some(raw) = bytes else {
            revoke_node(system, node, has_url);
            return;
        };
        let Some(mime) = sniff_image_mime(raw) else {
            revoke_node(system, node, false);
            if !raw.is_empty() {
                crate::error_events::emit_error_once(
                    system,
                    node,
                    (src_id, nativeview_abi::xxh64(raw, raw.len() as u64)),
                );
            }
            return;
        };
        let revision = (src_id, nativeview_abi::xxh64(raw, raw.len() as u64), raw.len());

        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            if let Some(existing) = list.iter().find(|e| e.system == system && e.node == node)
                && existing.revision == revision
                && existing.el == *img
            {
                return;
            }
            if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
                release(list.swap_remove(pos), false);
            }
            if let Ok(blob) = create_blob_from_bytes(raw, mime)
                && let Ok(url) = Url::create_object_url_with_blob(&blob)
            {
                let _ = img.set_attribute("src", &url);
                list.push(BlobEntry {
                    system,
                    node,
                    revision,
                    el: img.clone(),
                    url,
                });
            }
        });
    }

    /// Gives an image's blob back. The image shows nothing after it, unless the caller says that the
    /// attribute already names another source.
    fn release(entry: BlobEntry, src_replaced: bool) {
        if !src_replaced {
            let _ = entry.el.remove_attribute("src");
        }
        let _ = Url::revoke_object_url(&entry.url);
    }

    fn revoke_node(system: u64, node: NodeId, src_replaced: bool) {
        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
                release(list.swap_remove(pos), src_replaced);
            }
        });
    }

    /// Revokes detached/replaced `blob:` URLs after each live commit.
    pub(crate) fn after_commit(
        system: u64,
        live: &nativeview_abi::hash::HashMap<NodeId, Element>,
    ) {
        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let keep = list[i].system != system
                    || (live.get(&list[i].node).is_some_and(|el| {
                        AsRef::<JsValue>::as_ref(el) == AsRef::<JsValue>::as_ref(&list[i].el)
                    }) && list[i].el.is_connected());
                if !keep {
                    release(list.swap_remove(i), false);
                } else {
                    i += 1;
                }
            }
        });
    }

    /// Releases every Blob URL owned by `system` when its backend drops.
    pub(crate) fn dispose_system(system: u64) {
        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                if list[i].system == system {
                    release(list.swap_remove(i), false);
                } else {
                    i += 1;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImageWebSystem;
    use nativeview_backend_web::WebBackend;
    use nativeview_engine::StoreBackend;
    use nativeview_image::{Image, ImageFlags, ImageSrc};
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn responsive_srcset_encoded_bytes_blur_up_and_inset_ring() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let png = nativeview_image::encode_rgba_png(1, 1, &[255, 0, 0, 255]).expect("png");
        let (resp_node, bytes_node, big_bytes_node) = {
            let mut tx = store.tx();
            let r = tx.create();
            tx.edit::<Image>(r)
                .src(Some(&ImageSrc::Url("asset://hero-400.webp".to_owned())))
                .srcset("asset://hero-400.webp 400w, https://cdn.nv.dev/hero-800.avif 800w, javascript:evil 1200w")
                .sizes("(max-width: 600px) 100vw, 50vw")
                .placeholder_uri("data:image/png;base64,iVBORw0KGgo=")
                .image_flags(ImageFlags(
                    ImageFlags::BLUR_UP | ImageFlags::INSET_RING | ImageFlags::LAZY_LOAD,
                ))
                .intrinsic_width(Some(800))
                .intrinsic_height(Some(450));

            let b = tx.create();
            tx.edit::<Image>(b).src(Some(&ImageSrc::EncodedBytes(png.into())));

            let big = tx.create();
            let mut oversized = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            oversized.resize(MAX_SSR_INLINE_IMAGE_BYTES + 1, 0);
            tx.edit::<Image>(big).src(Some(&ImageSrc::EncodedBytes(oversized.into())));

            tx.set_children(NodeId::ROOT, &[r, b, big]);
            tx.commit_into(&mut changes);
            (r, b, big)
        };

        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem::new());
        web.commit(&store, &changes).expect("commit");

        let attrs = web.renderer().plugin_attrs(resp_node);
        let li = attrs.iter().position(|(k, v)| k == "loading" && v == "lazy").expect("lazy");
        let szi = attrs.iter().position(|(k, _)| k == "sizes").expect("sizes");
        let ssi = attrs.iter().position(|(k, _)| k == "srcset").expect("srcset");
        let si = attrs.iter().position(|(k, _)| k == "src").expect("src");
        assert!(li < szi && szi < ssi && ssi < si, "ordering violated: {attrs:?}");
        let srcset_val = &attrs[ssi].1;
        assert!(srcset_val.contains("assets/hero-400.webp 400w"), "{srcset_val}");
        assert!(srcset_val.contains("https://cdn.nv.dev/hero-800.avif 800w"), "{srcset_val}");
        assert!(!srcset_val.contains("javascript:"), "{srcset_val}");

        let bytes_src = web
            .renderer()
            .plugin_attrs(bytes_node)
            .iter()
            .find(|(k, _)| k == "src")
            .map(|(_, v)| v.as_str());
        assert!(bytes_src.is_some_and(|s| s.starts_with("data:image/png;base64,")), "{bytes_src:?}");
        let big_src = web
            .renderer()
            .plugin_attrs(big_bytes_node)
            .iter()
            .find(|(k, _)| k == "src");
        assert!(big_src.is_none(), "oversized EncodedBytes must not inline in SSR");

        let ssr = web.render_ssr(&store);
        assert!(ssr.style_css.contains("aspect-ratio:800/450;"), "{}", ssr.style_css);
        assert!(ssr.style_css.contains("outline:1px solid color-mix("), "{}", ssr.style_css);
        assert!(
            ssr.style_css
                .contains("background-image:url(\"data:image/png;base64,iVBORw0KGgo=\");"),
            "{}",
            ssr.style_css
        );

        // Oversized valid PNG must NOT emit an error event; corrupt EncodedBytes MUST emit "error".
        let mut drained = nativeview_store::EventBatchBuf::new();
        web.drain_events(&mut drained);
        assert!(
            drained.events().is_empty(),
            "valid oversized PNG must not queue error events: {:?}",
            drained.events()
        );

        let mut changes2 = ChangeSet::default();
        let corrupt = {
            let mut tx = store.tx();
            let c = tx.create();
            tx.edit::<Image>(c)
                .src(Some(&ImageSrc::EncodedBytes(std::sync::Arc::from(b"corrupt-png".as_slice()))));
            tx.set_children(NodeId::ROOT, &[resp_node, bytes_node, big_bytes_node, c]);
            tx.commit_into(&mut changes2);
            c
        };
        web.commit(&store, &changes2).expect("commit corrupt");
        drained.clear();
        web.drain_events(&mut drained);
        let saw_error = drained.as_validated().iter().any(|ev| {
            ev.node() == corrupt && ev.custom_name() == "error"
        });
        assert!(saw_error, "corrupt EncodedBytes must queue custom \"error\" event on image node");
    }
}
