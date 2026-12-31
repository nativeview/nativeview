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

    use nativeview_image::{sniff_image_mime, ImageRevealPhase, ImageRevealState};
    use nativeview_store::{NodeId, ResourceId};
    use wasm_bindgen::closure::Closure;
    use wasm_bindgen::{JsCast, JsValue};
    use web_sys::{Blob, BlobPropertyBag, Element, Event, HtmlImageElement, Url};

    struct BlobEntry {
        system: u64,
        node: NodeId,
        /// `(ResourceId, payload_hash, payload_len)` catches same-ID ephemeral/wire rewrites.
        revision: (ResourceId, u64, usize),
        el: HtmlImageElement,
        url: String,
    }

    struct RevealEntry {
        system: u64,
        node: NodeId,
        el: HtmlImageElement,
        source_sig: (ResourceId, u64, u64),
        state: ImageRevealState,
        emulation_owns_bg: bool,
        touched_style: bool,
        prev_filter: Option<String>,
        prev_transition: Option<String>,
        prev_bg_image: Option<String>,
        on_done: Option<Closure<dyn FnMut(Event)>>,
    }

    thread_local! {
        static BLOBS: RefCell<Vec<BlobEntry>> = const { RefCell::new(Vec::new()) };
        static REVEALS: RefCell<Vec<RevealEntry>> = const { RefCell::new(Vec::new()) };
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
    pub(crate) fn sync_encoded_bytes(
        system: u64,
        node: NodeId,
        el: &Element,
        src_id: ResourceId,
        bytes: Option<&[u8]>,
    ) {
        let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
        let Some(raw) = bytes else {
            revoke_node(system, node, Some(img));
            return;
        };
        let Some(mime) = sniff_image_mime(raw) else {
            revoke_node(system, node, Some(img));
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
                if img.get_attribute("src").as_deref() != Some(existing.url.as_str()) {
                    let _ = img.set_attribute("src", &existing.url);
                }
                return;
            }
            if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
                let old = list.swap_remove(pos);
                remove_if_managed_blob(&old.el, &old.url);
                let _ = Url::revoke_object_url(&old.url);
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

    fn remove_if_managed_blob(img: &HtmlImageElement, blob_url: &str) {
        if img.get_attribute("src").as_deref() == Some(blob_url) {
            let _ = img.remove_attribute("src");
        }
    }

    fn revoke_node(system: u64, node: NodeId, img: Option<&HtmlImageElement>) {
        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
                let old = list.swap_remove(pos);
                if let Some(target) = img {
                    remove_if_managed_blob(target, &old.url);
                } else {
                    remove_if_managed_blob(&old.el, &old.url);
                }
                let _ = Url::revoke_object_url(&old.url);
            }
        });
    }

    /// Drives live blur-up reveal via shared [`ImageRevealState`] with monotonic generation fencing,
    /// full selected-source revision identity, saved prior author-style restoration, and
    /// `object-view-box` emulation cooperation.
    pub(crate) fn sync_blur_up(
        system: u64,
        node: NodeId,
        el: &Element,
        source_sig: (ResourceId, u64, u64),
        enabled: bool,
        emulation_owns_bg: bool,
    ) {
        let Some(img) = el.dyn_ref::<HtmlImageElement>() else { return };
        if !enabled {
            clear_reveal(system, node);
            return;
        }
        let reduced =
            nativeview_backend_web::table::reduce_animations::prefers_reduce_animations();
        let already_loaded = img.complete() && img.natural_width() > 0;
        REVEALS.with(|cell| {
            let mut list = cell.borrow_mut();
            if let Some(entry) = list.iter_mut().find(|e| e.system == system && e.node == node) {
                let same_el = entry.el == *img;
                entry.emulation_owns_bg = emulation_owns_bg;
                if same_el && entry.source_sig == source_sig {
                    entry.state.set_reduced_motion(reduced);
                    if already_loaded && entry.state.phase() == ImageRevealPhase::Placeholder {
                        let g = entry.state.generation();
                        entry.state.on_load_complete(g);
                    }
                    apply_reveal_style(entry);
                    return;
                }
                detach_listeners(&entry.el, entry.on_done.as_ref());
                if !same_el && entry.touched_style {
                    restore_reveal_style(entry);
                }
                entry.el = img.clone();
                entry.source_sig = source_sig;
                if !same_el {
                    entry.touched_style = false;
                    entry.prev_filter = None;
                    entry.prev_transition = None;
                    entry.prev_bg_image = None;
                }
                let generation = entry.state.on_source_changed(true, reduced, already_loaded);
                apply_reveal_style(entry);
                entry.on_done = (!already_loaded).then(|| attach_reveal_listeners(system, node, img, generation));
                return;
            }
            let mut state = ImageRevealState::new(true, reduced);
            let generation = state.on_source_changed(true, reduced, already_loaded);
            let mut entry = RevealEntry {
                system,
                node,
                el: img.clone(),
                source_sig,
                state,
                emulation_owns_bg,
                touched_style: false,
                prev_filter: None,
                prev_transition: None,
                prev_bg_image: None,
                on_done: None,
            };
            apply_reveal_style(&mut entry);
            entry.on_done = (!already_loaded).then(|| attach_reveal_listeners(system, node, img, generation));
            list.push(entry);
        });
    }

    fn attach_reveal_listeners(
        system: u64,
        node: NodeId,
        img: &HtmlImageElement,
        generation: u64,
    ) -> Closure<dyn FnMut(Event)> {
        let img_cb = img.clone();
        let on_done = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
            let kind = ev.type_();
            REVEALS.with(|c| {
                let mut l = c.borrow_mut();
                if let Some(e) = l.iter_mut().find(|e| e.system == system && e.node == node && e.el == img_cb) {
                    match kind.as_str() {
                        "error" => {
                            e.state.on_load_error(generation);
                        }
                        "transitionend" => {
                            e.state.on_reveal_settled(generation);
                        }
                        _ => {
                            e.state.on_load_complete(generation);
                        }
                    }
                    apply_reveal_style(e);
                    if matches!(e.state.phase(), ImageRevealPhase::Loaded | ImageRevealPhase::Error) {
                        detach_listeners(&e.el, e.on_done.as_ref());
                        e.on_done = None;
                    }
                }
            });
        });
        let _ = img.add_event_listener_with_callback("load", on_done.as_ref().unchecked_ref());
        let _ = img.add_event_listener_with_callback("error", on_done.as_ref().unchecked_ref());
        let _ = img.add_event_listener_with_callback("transitionend", on_done.as_ref().unchecked_ref());
        on_done
    }

    fn set_or_restore(style: &web_sys::CssStyleDeclaration, prop: &str, saved: Option<&str>) {
        if let Some(v) = saved && !v.is_empty() {
            let _ = style.set_property(prop, v);
        } else {
            let _ = style.remove_property(prop);
        }
    }

    fn capture_prior_styles(entry: &mut RevealEntry) {
        if entry.touched_style {
            return;
        }
        let style = entry.el.style();
        entry.prev_filter = style.get_property_value("filter").ok().filter(|s| !s.is_empty());
        entry.prev_transition = style.get_property_value("transition").ok().filter(|s| !s.is_empty());
        if !entry.emulation_owns_bg {
            entry.prev_bg_image = style.get_property_value("background-image").ok().filter(|s| !s.is_empty());
        }
        entry.touched_style = true;
    }

    fn apply_reveal_style(entry: &mut RevealEntry) {
        capture_prior_styles(entry);
        let style = entry.el.style();
        match entry.state.phase() {
            ImageRevealPhase::Placeholder => {
                if !entry.emulation_owns_bg {
                    set_or_restore(&style, "background-image", entry.prev_bg_image.as_deref());
                }
                if entry.state.is_blurred() {
                    let next_filter = match entry.prev_filter.as_deref() {
                        Some(prev) => format!("{prev} blur(12px)"),
                        None => "blur(12px)".to_owned(),
                    };
                    let next_trans = match entry.prev_transition.as_deref() {
                        Some(prev) => format!("{prev}, filter 220ms ease-out"),
                        None => "filter 220ms ease-out".to_owned(),
                    };
                    let _ = style.set_property("filter", &next_filter);
                    let _ = style.set_property("transition", &next_trans);
                } else {
                    set_or_restore(&style, "filter", entry.prev_filter.as_deref());
                    set_or_restore(&style, "transition", entry.prev_transition.as_deref());
                }
            }
            ImageRevealPhase::Revealing => {
                set_or_restore(&style, "filter", entry.prev_filter.as_deref());
                let next_trans = match entry.prev_transition.as_deref() {
                    Some(prev) => format!("{prev}, filter 220ms ease-out"),
                    None => "filter 220ms ease-out".to_owned(),
                };
                let _ = style.set_property("transition", &next_trans);
                if !entry.emulation_owns_bg && entry.prev_bg_image.is_none() {
                    let _ = style.set_property("background-image", "none");
                }
            }
            ImageRevealPhase::Loaded | ImageRevealPhase::Error | ImageRevealPhase::Idle => {
                set_or_restore(&style, "filter", entry.prev_filter.as_deref());
                set_or_restore(&style, "transition", entry.prev_transition.as_deref());
                if !entry.emulation_owns_bg && entry.prev_bg_image.is_none() {
                    let _ = style.set_property("background-image", "none");
                }
            }
        }
    }

    fn restore_reveal_style(entry: &RevealEntry) {
        let style = entry.el.style();
        set_or_restore(&style, "filter", entry.prev_filter.as_deref());
        set_or_restore(&style, "transition", entry.prev_transition.as_deref());
        if !entry.emulation_owns_bg {
            set_or_restore(&style, "background-image", entry.prev_bg_image.as_deref());
        }
    }

    fn detach_listeners(img: &HtmlImageElement, cb: Option<&Closure<dyn FnMut(Event)>>) {
        if let Some(cb) = cb {
            let _ = img.remove_event_listener_with_callback("load", cb.as_ref().unchecked_ref());
            let _ = img.remove_event_listener_with_callback("error", cb.as_ref().unchecked_ref());
            let _ = img.remove_event_listener_with_callback("transitionend", cb.as_ref().unchecked_ref());
        }
    }

    fn clear_reveal(system: u64, node: NodeId) {
        REVEALS.with(|cell| {
            let mut list = cell.borrow_mut();
            if let Some(pos) = list.iter().position(|e| e.system == system && e.node == node) {
                let old = list.swap_remove(pos);
                detach_listeners(&old.el, old.on_done.as_ref());
                if old.touched_style {
                    restore_reveal_style(&old);
                }
            }
        });
    }

    /// Revokes detached/replaced `blob:` URLs and detaches reveal listeners after each live commit.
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
                    let old = list.swap_remove(i);
                    remove_if_managed_blob(&old.el, &old.url);
                    let _ = Url::revoke_object_url(&old.url);
                } else {
                    i += 1;
                }
            }
        });
        REVEALS.with(|cell| {
            let mut list = cell.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                let keep = list[i].system != system
                    || (live.get(&list[i].node).is_some_and(|el| {
                        AsRef::<JsValue>::as_ref(el) == AsRef::<JsValue>::as_ref(&list[i].el)
                    }) && list[i].el.is_connected());
                if !keep {
                    let old = list.swap_remove(i);
                    detach_listeners(&old.el, old.on_done.as_ref());
                    if old.touched_style {
                        restore_reveal_style(&old);
                    }
                } else {
                    i += 1;
                }
            }
        });
        crate::error_events::after_commit(system, live);
    }

    /// Releases every Blob URL and reveal listener owned by `system` when its backend drops.
    pub(crate) fn dispose_system(system: u64) {
        crate::error_events::dispose_system(system);
        BLOBS.with(|cell| {
            let mut list = cell.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                if list[i].system == system {
                    let old = list.swap_remove(i);
                    remove_if_managed_blob(&old.el, &old.url);
                    let _ = Url::revoke_object_url(&old.url);
                } else {
                    i += 1;
                }
            }
        });
        REVEALS.with(|cell| {
            let mut list = cell.borrow_mut();
            let mut i = 0;
            while i < list.len() {
                if list[i].system == system {
                    let old = list.swap_remove(i);
                    detach_listeners(&old.el, old.on_done.as_ref());
                    if old.touched_style {
                        restore_reveal_style(&old);
                    }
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
