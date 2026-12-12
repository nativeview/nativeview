//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nv.image` ([`ImageWebSystem`]).
//!
//! Renders [`nativeview_image::Image`] nodes as void `<img>` elements with sanitized `src` / `alt`
//! attributes and content-addressed `object-fit` / `image-rendering` CSS declarations. Bundled
//! `asset://<rel>` sources map to document-base-relative `assets/<rel>` URLs
//! ([`nativeview_assets::asset_web_url`]) under the same path policy as every native leaf.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use std::borrow::Cow;

use nativeview_backend_web::html::write_attr;
use nativeview_backend_web::{is_safe_web_url, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_image::{read_image_src, Image, ImageFit, ImageSampling, ImageSrcView};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

const SRC_WORD_MASK: u32 = 1u32 << Image::SRC.word();
const ALT_WORD_MASK: u32 = 1u32 << Image::ALT.word();

const _: () = {
    assert!(Image::FIT.word() != Image::SRC.word());
    assert!(Image::SAMPLING.word() != Image::SRC.word());
    assert!(Image::ALT.word() != Image::SRC.word());
    assert!(Image::FIT.word() != Image::ALT.word());
    assert!(Image::SAMPLING.word() != Image::ALT.word());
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
const fn image_fit_css(fit: ImageFit) -> &'static str {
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
/// - `write_ssr_attrs` & `commit_node`: syncs sanitized `src` (only safe URLs from
///   [`ImageSrcView::Url`], `asset://` mapped to `assets/<rel>`) and non-empty `alt`.
/// - `write_structural_css`: emits `object-fit:<fit>;` and (only for [`ImageSampling::Nearest`])
///   `image-rendering:pixelated;` directly into the node's shared stylesheet rule.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImageWebSystem;

impl ImageWebSystem {
    #[must_use]
    #[inline]
    pub const fn new() -> Self {
        Self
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
        WebTableCaps::TAG | WebTableCaps::SSR_ATTRS | WebTableCaps::STRUCTURAL_CSS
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
            write_attr("src", &src, out);
            write_attr("loading", "lazy", out);
        }
        let alt = img.alt();
        if !alt.is_empty() {
            write_attr("alt", alt, out);
        }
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
        out.push_str("object-fit:");
        out.push_str(image_fit_css(img.fit()));
        out.push(';');
        if img.sampling() == ImageSampling::Nearest {
            out.push_str("image-rendering:pixelated;");
        }
    }

    fn commit_node(
        &self,
        ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        dirty_words: u32,
    ) {
        let Some(img) = store.try_row::<Image>(node) else {
            ctx.remove_attr(node, "src");
            ctx.remove_attr(node, "alt");
            ctx.remove_attr(node, "loading");
            return;
        };
        let sync_all = dirty_words == 0 || dirty_words == u32::MAX;
        if sync_all || (dirty_words & SRC_WORD_MASK) != 0 {
            if let Some(ImageSrcView::Url(url)) = read_image_src(store, img.src())
                && let Some(src) = web_image_src(url)
            {
                ctx.set_attr(node, "src", &src);
                ctx.set_attr(node, "loading", "lazy");
            } else {
                ctx.remove_attr(node, "src");
                ctx.remove_attr(node, "loading");
            }
        }
        if sync_all || (dirty_words & ALT_WORD_MASK) != 0 {
            let alt = img.alt();
            if !alt.is_empty() {
                ctx.set_attr(node, "alt", alt);
            } else {
                ctx.remove_attr(node, "alt");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_backend_web::WebBackend;
    use nativeview_image::ImageSrc;
    use nativeview_engine::StoreBackend;
    use nativeview_store::ChangeSet;

    #[test]
    fn image_web_system_emits_void_img_attrs_and_structural_css() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (safe_node, unsafe_node, bytes_node) = {
            let mut tx = store.tx();
            let a = tx.create();
            tx.edit::<Image>(a)
                .src(Some(&ImageSrc::Url("https://cdn.nv.dev/hero.png".to_owned())))
                .alt("Hero banner")
                .fit(ImageFit::Contain)
                .sampling(ImageSampling::Nearest);

            let b = tx.create();
            tx.edit::<Image>(b)
                .src(Some(&ImageSrc::Url("javascript:alert(1)".to_owned())))
                .alt("Blocked")
                .fit(ImageFit::ScaleDown)
                .sampling(ImageSampling::High);

            let c = tx.create();
            tx.edit::<Image>(c)
                .src(Some(&ImageSrc::EncodedBytes(vec![1, 2, 3, 4].into())))
                .fit(ImageFit::Fill)
                .sampling(ImageSampling::Auto);

            tx.set_children(NodeId::ROOT, &[a, b, c]);
            tx.commit_into(&mut changes);
            (a, b, c)
        };

        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem);
        web.commit(&store, &changes).expect("commit");

        assert_eq!(web.table_registry().resolve_tag(&store, safe_node), ("img", None));
        assert_eq!(web.table_registry().resolve_tag(&store, unsafe_node), ("img", None));
        assert_eq!(web.table_registry().resolve_tag(&store, bytes_node), ("img", None));

        let attr = |web: &WebBackend, id: NodeId, name: &str| -> Option<String> {
            web.renderer()
                .plugin_attrs(id)
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        };
        // Live DOM mirror attributes reflect sanitized src/alt.
        assert_eq!(
            attr(&web, safe_node, "src").as_deref(),
            Some("https://cdn.nv.dev/hero.png")
        );
        assert_eq!(attr(&web, safe_node, "alt").as_deref(), Some("Hero banner"));
        assert_eq!(attr(&web, unsafe_node, "src"), None);
        assert_eq!(attr(&web, unsafe_node, "alt").as_deref(), Some("Blocked"));
        assert_eq!(attr(&web, bytes_node, "src"), None);

        // SSR emits void <img> tags with sanitized attrs and structural CSS rules.
        let ssr = web.render_ssr(&store);
        assert!(ssr.html.contains("<img "), "expected <img> in SSR: {}", ssr.html);
        assert!(
            ssr.html.contains("src=\"https://cdn.nv.dev/hero.png\""),
            "expected safe src in SSR: {}",
            ssr.html
        );
        assert!(ssr.html.contains("alt=\"Hero banner\""), "expected alt in SSR: {}", ssr.html);
        assert!(!ssr.html.contains("javascript:"), "unsafe URL leaked into SSR: {}", ssr.html);
        assert!(!ssr.html.contains("</img>"), "img must stay void: {}", ssr.html);
        assert!(ssr.style_css.contains("object-fit:contain;"), "missing contain CSS: {}", ssr.style_css);
        assert!(ssr.style_css.contains("object-fit:scale-down;"), "missing scale-down CSS: {}", ssr.style_css);
        assert!(ssr.style_css.contains("object-fit:fill;"), "missing fill CSS: {}", ssr.style_css);
        assert!(
            ssr.style_css.contains("image-rendering:pixelated;"),
            "Nearest sampling must emit image-rendering:pixelated: {}",
            ssr.style_css
        );

        // Detaching Image cleans up src/alt mirror attrs.
        let mut detach = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.detach::<Image>(safe_node);
            tx.commit_into(&mut detach);
        }
        web.commit(&store, &detach).expect("detach");
        assert_eq!(attr(&web, safe_node, "src"), None);
        assert_eq!(attr(&web, safe_node, "alt"), None);
    }

    #[test]
    fn image_sampling_emits_pixelated_only_for_nearest() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Image>(n)
                .src(Some(&ImageSrc::Url("/logo.png".to_owned())))
                .fit(ImageFit::Contain);
            tx.commit_into(&mut changes);
            n
        };

        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem);
        for (mode, want_pixelated) in [
            (ImageSampling::Auto, false),
            (ImageSampling::Nearest, true),
            (ImageSampling::Linear, false),
            (ImageSampling::High, false),
        ] {
            let mut cs = ChangeSet::default();
            {
                let mut tx = store.tx();
                tx.edit::<Image>(node).sampling(mode);
                tx.commit_into(&mut cs);
            }
            web.commit(&store, &cs).expect("commit");
            let ssr = web.render_ssr(&store);
            assert!(ssr.style_css.contains("object-fit:contain;"), "{mode:?}: {}", ssr.style_css);
            assert_eq!(
                ssr.style_css.contains("image-rendering:pixelated;"),
                want_pixelated,
                "{mode:?}: {}",
                ssr.style_css
            );
            assert!(ssr.html.contains("src=\"/logo.png\""), "{mode:?}: {}", ssr.html);
        }
    }

    #[test]
    fn commit_node_gates_on_dirty_words_and_propagates_in_place_resource_changes() {
        use nativeview_store::wire::{Op, WireDecoder, MAGIC, VERSION};
        use nativeview_store::FlatResource;

        let define_image_src_frame = |rid: nativeview_store::ResourceId, url: &str| -> Vec<u8> {
            let mut words = Vec::new();
            assert!(ImageSrc::Url(url.to_owned()).write_words(&mut words));
            let mut body = Vec::new();
            body.extend_from_slice(&rid.0.to_le_bytes());
            body.extend_from_slice(&(ImageSrc::KIND.0 as u32).to_le_bytes());
            body.extend_from_slice(&((ImageSrc::KIND.0 >> 32) as u32).to_le_bytes());
            body.extend_from_slice(&1u32.to_le_bytes()); // ephemeral = true
            body.extend_from_slice(&0u32.to_le_bytes()); // child_count = 0
            body.extend_from_slice(&((words.len() * 4) as u32).to_le_bytes());
            for w in &words {
                body.extend_from_slice(&w.to_le_bytes());
            }
            let body_words = (body.len() / 4) as u32;
            let total_words = 6 + 2 + body_words;
            let op_word = (Op::DefineResources as u32) | (1u32 << 16);
            let mut frame = Vec::new();
            frame.extend_from_slice(&MAGIC.to_le_bytes());
            frame.extend_from_slice(&VERSION.to_le_bytes());
            frame.extend_from_slice(&0u16.to_le_bytes());
            frame.extend_from_slice(&1u64.to_le_bytes());
            frame.extend_from_slice(&1u32.to_le_bytes());
            frame.extend_from_slice(&total_words.to_le_bytes());
            frame.extend_from_slice(&op_word.to_le_bytes());
            frame.extend_from_slice(&body_words.to_le_bytes());
            frame.extend_from_slice(&body);
            frame
        };

        let mut store = NodeStore::new();
        let mut init = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Image>(n)
                .src_ephemeral(&ImageSrc::Url("https://cdn.nv.dev/v1.png".to_owned()))
                .alt("Initial")
                .fit(ImageFit::Cover)
                .sampling(ImageSampling::Auto);
            tx.commit_into(&mut init);
            n
        };
        let res_id = store.row::<Image>(node).src();

        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem);
        web.commit(&store, &init).expect("init commit");

        let attr = |web: &WebBackend, name: &str| -> Option<String> {
            web.renderer()
                .plugin_attrs(node)
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(attr(&web, "src").as_deref(), Some("https://cdn.nv.dev/v1.png"));
        assert_eq!(attr(&web, "alt").as_deref(), Some("Initial"));

        // Mutate `src` in the store WITHOUT committing that changeset to `web`.
        // Subsequent `fit` / `sampling` / `alt`-only commits MUST NOT rewrite `src`.
        let mut skipped = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Image>(node)
                .src(Some(&ImageSrc::Url("https://cdn.nv.dev/uncommitted.png".to_owned())));
            tx.commit_into(&mut skipped);
        }

        let mut style_cs = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Image>(node)
                .fit(ImageFit::Contain)
                .sampling(ImageSampling::Nearest);
            tx.commit_into(&mut style_cs);
        }
        web.commit(&store, &style_cs).expect("style-only commit");
        assert_eq!(
            attr(&web, "src").as_deref(),
            Some("https://cdn.nv.dev/v1.png"),
            "fit/sampling edit must not rewrite <img src>"
        );
        assert_eq!(attr(&web, "alt").as_deref(), Some("Initial"));

        let mut alt_cs = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Image>(node).alt("Updated alt");
            tx.commit_into(&mut alt_cs);
        }
        web.commit(&store, &alt_cs).expect("alt-only commit");
        assert_eq!(
            attr(&web, "src").as_deref(),
            Some("https://cdn.nv.dev/v1.png"),
            "alt-only edit must not rewrite <img src>"
        );
        assert_eq!(attr(&web, "alt").as_deref(), Some("Updated alt"));

        // Rebind `node` to an ephemeral `ImageSrc` and commit so `web` tracks `ephem_id`.
        let mut rebind_cs = ChangeSet::default();
        {
            let mut tx = store.tx();
            tx.edit::<Image>(node)
                .src_ephemeral(&ImageSrc::Url("https://cdn.nv.dev/v1.png".to_owned()));
            tx.commit_into(&mut rebind_cs);
        }
        let ephem_id = store.row::<Image>(node).src();
        assert_ne!(ephem_id, res_id);
        web.commit(&store, &rebind_cs).expect("rebind");
        assert_eq!(attr(&web, "src").as_deref(), Some("https://cdn.nv.dev/v1.png"));

        // Rewrite `ephem_id` in-place via `Op::DefineResources` with ZERO `Image` row edits:
        // `WebBackend` MUST propagate `changes.resources_defined` to `node` so `<img src>` refreshes.
        let mut dec = WireDecoder::default();
        let mut res_update = ChangeSet::default();
        let frame_v2 = define_image_src_frame(ephem_id, "https://cdn.nv.dev/v2-in-place.png");
        {
            let mut tx = store.tx();
            dec.apply(&mut tx, &frame_v2).expect("redefine ImageSrc in place");
            tx.commit_into(&mut res_update);
        }
        assert!(res_update.table(Image::slot()).is_none(), "Image row itself was not touched");
        assert_eq!(res_update.resources_defined, vec![ephem_id]);
        web.commit(&store, &res_update).expect("resource define commit");
        assert_eq!(
            attr(&web, "src").as_deref(),
            Some("https://cdn.nv.dev/v2-in-place.png"),
            "in-place resource define must refresh referencing node's <img src>"
        );

        // Propagating `changes.resources_released` (with no table edits and empty `resources_defined`)
        // MUST also re-sync referencing plugin owners.
        let mut hidden_update = ChangeSet::default();
        let frame_v3 = define_image_src_frame(ephem_id, "https://cdn.nv.dev/v3-after-release.png");
        {
            let mut tx = store.tx();
            dec.apply(&mut tx, &frame_v3).expect("redefine v3");
            tx.commit_into(&mut hidden_update);
        }
        let mut res_release = ChangeSet::default();
        res_release.resources_released.push(ephem_id);
        web.commit(&store, &res_release).expect("resource release commit");
        assert_eq!(
            attr(&web, "src").as_deref(),
            Some("https://cdn.nv.dev/v3-after-release.png"),
            "resources_released must propagate to referencing plugin owners"
        );
    }

    #[test]
    fn url_sanitization_and_alt_html_escaping() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let cases = [
            ("javascript:alert(1)", None),
            ("data:image/svg+xml,<svg onload=alert(1)>", None),
            ("data:image/svg+xml;base64,PHN2Zy8+", None),
            ("//evil.com/steal.png", None),
            ("data:image/png;base64,iVBORw0KGgo=", Some("data:image/png;base64,iVBORw0KGgo=")),
            ("https://cdn.nv.dev/safe.png", Some("https://cdn.nv.dev/safe.png")),
            // Bundled assets: document-base-relative, re-encoded, same traversal policy as native.
            ("asset://icons/logo.png", Some("assets/icons/logo.png")),
            (" ASSET://a%20b.png", Some("assets/a%20b.png")),
            ("asset://q%3Fx%23y.png", Some("assets/q%3Fx%23y.png")),
            ("asset://../secret.png", None),
            ("asset://%2e%2e/secret.png", None),
            ("asset:///etc/passwd", None),
            ("asset://a%00.png", None),
            ("asset://a\\b.png", None),
            ("asset://%ff.png", None),
        ];
        let mut nodes = Vec::new();
        {
            let mut tx = store.tx();
            for (url, _) in &cases {
                let n = tx.create();
                tx.edit::<Image>(n)
                    .src(Some(&ImageSrc::Url((*url).to_owned())));
                nodes.push(n);
            }
            let escaped = tx.create();
            tx.edit::<Image>(escaped)
                .src(Some(&ImageSrc::Url("https://cdn.nv.dev/hero.png".to_owned())))
                .alt("A \"quoted\" & <unsafe> > label");
            nodes.push(escaped);
            tx.set_children(NodeId::ROOT, &nodes);
            tx.commit_into(&mut changes);
        }

        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem);
        web.commit(&store, &changes).expect("commit");

        for ((url, expected), &nid) in cases.iter().zip(nodes.iter()) {
            let src = web
                .renderer()
                .plugin_attrs(nid)
                .iter()
                .find(|(k, _)| k == "src")
                .map(|(_, v)| v.as_str());
            assert_eq!(src, *expected, "src for {url}");
        }

        let ssr = web.render_ssr(&store);
        assert!(
            ssr.html.contains("alt=\"A &quot;quoted&quot; &amp; &lt;unsafe&gt; &gt; label\""),
            "alt must escape HTML special characters in SSR: {}",
            ssr.html
        );
        assert!(
            ssr.html.contains("src=\"data:image/png;base64,iVBORw0KGgo=\""),
            "safe PNG data URI must be emitted in SSR: {}",
            ssr.html
        );
        assert!(
            ssr.html.contains("src=\"https://cdn.nv.dev/safe.png\""),
            "safe https URL must be emitted in SSR: {}",
            ssr.html
        );
        assert!(!ssr.html.contains("javascript:"), "javascript: leaked: {}", ssr.html);
        assert!(!ssr.html.contains("image/svg+xml"), "svg data URI leaked: {}", ssr.html);
        assert!(!ssr.html.contains("//evil.com"), "protocol-relative URL leaked: {}", ssr.html);
        assert!(ssr.html.contains("src=\"assets/icons/logo.png\""), "asset:// must map in SSR: {}", ssr.html);
        assert!(ssr.html.contains("src=\"assets/q%3Fx%23y.png\""), "asset:// must re-encode in SSR: {}", ssr.html);
        assert!(
            !ssr.html.contains("asset://") && !ssr.html.contains("ASSET://"),
            "raw asset:// leaked: {}",
            ssr.html
        );
        assert!(!ssr.html.contains("secret"), "traversing asset leaked: {}", ssr.html);
    }
}
