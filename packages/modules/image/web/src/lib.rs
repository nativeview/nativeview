//! Web DOM & SSR [`WebTableSystem`] leaf adapter for `nve.image` ([`ImageWebSystem`]).
//!
//! Renders [`nve_image::Image`] nodes as void `<img>` elements with sanitized `src` / `alt`
//! attributes and content-addressed `object-fit` / `image-rendering` CSS declarations.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_backend_web::html::write_attr;
use nve_backend_web::{is_safe_web_url, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nve_image::{read_image_src, Image, ImageFit, ImageSampling, ImageSrcView};
use nve_store::{NodeId, NodeStore, NveTable, TableSlot};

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

/// [`WebTableSystem`] plugin for [`Image`] (`nve.image`).
///
/// - `tag_name`: `"img"` (void HTML element).
/// - `write_ssr_attrs` & `commit_node`: syncs sanitized `src` (only safe URLs from
///   [`ImageSrcView::Url`]) and non-empty `alt`.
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
            && is_safe_web_url(url)
        {
            write_attr("src", url, out);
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
        _dirty_words: u32,
    ) {
        let Some(img) = store.try_row::<Image>(node) else {
            ctx.remove_attr(node, "src");
            ctx.remove_attr(node, "alt");
            return;
        };
        if let Some(ImageSrcView::Url(url)) = read_image_src(store, img.src())
            && is_safe_web_url(url)
        {
            ctx.set_attr(node, "src", url);
        } else {
            ctx.remove_attr(node, "src");
        }
        let alt = img.alt();
        if !alt.is_empty() {
            ctx.set_attr(node, "alt", alt);
        } else {
            ctx.remove_attr(node, "alt");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_backend_web::WebBackend;
    use nve_image::ImageSrc;
    use nve_engine::StoreBackend;
    use nve_store::ChangeSet;

    #[test]
    fn image_web_system_emits_void_img_attrs_and_structural_css() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (safe_node, unsafe_node, bytes_node) = {
            let mut tx = store.tx();
            let a = tx.create();
            tx.edit::<Image>(a)
                .src(Some(ImageSrc::Url("https://cdn.nve.dev/hero.png".to_owned())))
                .alt("Hero banner")
                .fit(ImageFit::Contain)
                .sampling(ImageSampling::Nearest);

            let b = tx.create();
            tx.edit::<Image>(b)
                .src(Some(ImageSrc::Url("javascript:alert(1)".to_owned())))
                .alt("Blocked")
                .fit(ImageFit::ScaleDown)
                .sampling(ImageSampling::High);

            let c = tx.create();
            tx.edit::<Image>(c)
                .src(Some(ImageSrc::EncodedBytes(vec![1, 2, 3, 4].into())))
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
            Some("https://cdn.nve.dev/hero.png")
        );
        assert_eq!(attr(&web, safe_node, "alt").as_deref(), Some("Hero banner"));
        assert_eq!(attr(&web, unsafe_node, "src"), None);
        assert_eq!(attr(&web, unsafe_node, "alt").as_deref(), Some("Blocked"));
        assert_eq!(attr(&web, bytes_node, "src"), None);

        // SSR emits void <img> tags with sanitized attrs and structural CSS rules.
        let ssr = web.render_ssr(&store);
        assert!(ssr.html.contains("<img "), "expected <img> in SSR: {}", ssr.html);
        assert!(
            ssr.html.contains("src=\"https://cdn.nve.dev/hero.png\""),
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
    fn image_sampling_emits_pixelated_only_for_nearest_and_interops_with_legacy_table() {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<nve_tables::tables::Image>(n)
                .src(Some(nve_tables::tables::ImageSrc::Url("/logo.png".to_owned())))
                .fit(nve_tables::tables::ImageFit::Contain);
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
}
