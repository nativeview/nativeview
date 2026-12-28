use super::*;
use nativeview_backend_web::WebBackend;
use nativeview_engine::StoreBackend;
use nativeview_image::ImageSrc;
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
    web.register_table_system(ImageWebSystem::new());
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
    // Live DOM mirror attributes reflect sanitized src/alt and omit loading by default.
    assert_eq!(
        attr(&web, safe_node, "src").as_deref(),
        Some("https://cdn.nv.dev/hero.png")
    );
    assert_eq!(attr(&web, safe_node, "alt").as_deref(), Some("Hero banner"));
    assert_eq!(attr(&web, safe_node, "loading"), None);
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
    assert!(
        !ssr.html.contains("loading=\"lazy\""),
        "default eager images must not emit loading=lazy: {}",
        ssr.html
    );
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
fn lazy_loading_is_opt_in_and_emitted_before_src() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (eager_node, lazy_node, lazy_data_uri) = {
        let mut tx = store.tx();
        let eager = tx.create();
        tx.edit::<Image>(eager)
            .src(Some(&ImageSrc::Url("https://cdn.nv.dev/lcp-hero.webp".to_owned())))
            .alt("Above the fold");

        let lazy = tx.create();
        let lazy_attrs = DataAttrList::from_pairs(vec![("loading".into(), "lazy".into())]);
        tx.edit::<HtmlDataAttrs>(lazy).entries(Some(&lazy_attrs));
        tx.edit::<Image>(lazy)
            .src(Some(&ImageSrc::Url("/assets/docs/demos/camera/macos-dark.webp".to_owned())))
            .alt("Below the fold");

        let data_img = tx.create();
        tx.edit::<HtmlDataAttrs>(data_img).entries(Some(&lazy_attrs));
        tx.edit::<Image>(data_img)
            .src(Some(&ImageSrc::Url("data:image/png;base64,iVBORw0KGgo=".to_owned())));

        tx.set_children(NodeId::ROOT, &[eager, lazy, data_img]);
        tx.commit_into(&mut changes);
        (eager, lazy, data_img)
    };

    let mut web = WebBackend::new();
    web.register_table_system(ImageWebSystem::new());
    web.commit(&store, &changes).expect("commit");

    // Eager default image and data: URI do NOT get `loading="lazy"`.
    assert!(
        web.renderer()
            .plugin_attrs(eager_node)
            .iter()
            .all(|(k, _)| k != "loading")
    );
    assert!(
        web.renderer()
            .plugin_attrs(lazy_data_uri)
            .iter()
            .all(|(k, _)| k != "loading")
    );

    // Opted-in lazy image sets `loading="lazy"` BEFORE `src` in live DOM mirror order.
    let lazy_attrs = web.renderer().plugin_attrs(lazy_node);
    let loading_pos = lazy_attrs
        .iter()
        .position(|(k, v)| k == "loading" && v == "lazy")
        .expect("loading=lazy in live DOM mirror");
    let src_pos = lazy_attrs
        .iter()
        .position(|(k, _)| k == "src")
        .expect("src in live DOM mirror");
    assert!(
        loading_pos < src_pos,
        "loading must be set before src in live DOM (got {lazy_attrs:?})"
    );

    // SSR emits `loading="lazy"` before `src` on the lazy image only.
    let ssr = web.render_ssr(&store);
    let lazy_needle = "loading=\"lazy\" src=\"/assets/docs/demos/camera/macos-dark.webp\"";
    assert!(
        ssr.html.contains(lazy_needle),
        "expected loading=\"lazy\" immediately before src in SSR: {}",
        ssr.html
    );
    assert_eq!(
        ssr.html.matches("loading=\"lazy\"").count(),
        1,
        "only the opted-in non-data: image should emit loading=\"lazy\": {}",
        ssr.html
    );
}

#[test]
fn intrinsic_dimensions_emit_html_width_and_height_in_ssr_and_dom() {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (sized, zero_dim, no_dims) = {
        let mut tx = store.tx();
        let a = tx.create();
        tx.edit::<Image>(a)
            .src(Some(&ImageSrc::Url("/shot.webp".to_owned())))
            .intrinsic_width(Some(1440))
            .intrinsic_height(Some(900));

        let b = tx.create();
        tx.edit::<Image>(b)
            .src(Some(&ImageSrc::Url("/partial.webp".to_owned())))
            .intrinsic_width(Some(640))
            .intrinsic_height(Some(0));

        let c = tx.create();
        tx.edit::<Image>(c)
            .src(Some(&ImageSrc::Url("/unsized.webp".to_owned())));

        tx.set_children(NodeId::ROOT, &[a, b, c]);
        tx.commit_into(&mut changes);
        (a, b, c)
    };

    let mut web = WebBackend::new();
    web.register_table_system(ImageWebSystem::new());
    web.commit(&store, &changes).expect("commit");

    let attr = |web: &WebBackend, id: NodeId, name: &str| -> Option<String> {
        web.renderer()
            .plugin_attrs(id)
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(attr(&web, sized, "width").as_deref(), Some("1440"));
    assert_eq!(attr(&web, sized, "height").as_deref(), Some("900"));
    assert_eq!(attr(&web, zero_dim, "width"), None);
    assert_eq!(attr(&web, zero_dim, "height"), None);
    assert_eq!(attr(&web, no_dims, "width"), None);
    assert_eq!(attr(&web, no_dims, "height"), None);

    let ssr = web.render_ssr(&store);
    assert!(
        ssr.html.contains("width=\"1440\" height=\"900\""),
        "expected intrinsic width/height attrs in SSR: {}",
        ssr.html
    );
    assert_eq!(ssr.html.matches("width=\"").count(), 1);
    assert_eq!(ssr.html.matches("height=\"").count(), 1);

    // Updating dimensions dynamically refreshes live DOM attrs, and clearing removes them.
    let mut update = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Image>(sized)
            .intrinsic_width(Some(800))
            .intrinsic_height(Some(600));
        tx.commit_into(&mut update);
    }
    web.commit(&store, &update).expect("update dims");
    assert_eq!(attr(&web, sized, "width").as_deref(), Some("800"));
    assert_eq!(attr(&web, sized, "height").as_deref(), Some("600"));

    let mut clear = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Image>(sized).intrinsic_width(None);
        tx.commit_into(&mut clear);
    }
    web.commit(&store, &clear).expect("clear width");
    assert_eq!(attr(&web, sized, "width"), None);
    assert_eq!(attr(&web, sized, "height"), None);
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
    web.register_table_system(ImageWebSystem::new());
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
    web.register_table_system(ImageWebSystem::new());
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
    web.register_table_system(ImageWebSystem::new());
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

#[test]
fn intrinsic_dimensions_emit_auto_cross_axis_only_for_single_axis_constraints() {
    use nativeview_store::Length;

    let css_for_node = |configure: &dyn Fn(&mut nativeview_store::Transaction<'_>, NodeId)| -> String {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<Image>(n)
                .src(Some(&ImageSrc::Url("/shot.webp".to_owned())))
                .intrinsic_width(Some(2560))
                .intrinsic_height(Some(1600));
            configure(&mut tx, n);
            tx.commit_into(&mut changes);
        }
        let mut web = WebBackend::new();
        web.register_table_system(ImageWebSystem::new());
        web.commit(&store, &changes).expect("commit");
        web.render_ssr(&store).style_css
    };

    // width: 100% + auto height -> must emit `height:auto;` so HTML `height="1600"` does not
    // stretch the rendered box to 1600 CSS px.
    let w_pct = css_for_node(&|tx, n| {
        tx.edit::<Layout>(n).width(Length::percent(100.0)).height(Length::AUTO);
    });
    assert!(w_pct.contains("width:100%;"), "expected width:100%: {w_pct}");
    assert!(w_pct.contains("height:auto;"), "expected height:auto: {w_pct}");
    assert!(!w_pct.contains("width:auto;"), "must not emit width:auto: {w_pct}");

    // max-width: 100% + auto width/height -> must also emit `height:auto;`.
    let max_w = css_for_node(&|tx, n| {
        tx.edit::<Layout>(n).max_width(Length::percent(100.0));
    });
    assert!(max_w.contains("height:auto;"), "expected height:auto for max-width: {max_w}");
    assert!(!max_w.contains("width:auto;"), "must not emit width:auto for max-width: {max_w}");

    // height: 200px + auto width -> must emit `width:auto;` (not `height:auto;`).
    let h_px = css_for_node(&|tx, n| {
        tx.edit::<Layout>(n).height(Length::points(200.0)).width(Length::AUTO);
    });
    assert!(h_px.contains("height:200px;"), "expected height:200px: {h_px}");
    assert!(h_px.contains("width:auto;"), "expected width:auto: {h_px}");
    assert!(!h_px.contains("height:auto;"), "must not override explicit height: {h_px}");

    // Both axes explicit -> emit neither `width:auto;` nor `height:auto;`.
    let both = css_for_node(&|tx, n| {
        tx.edit::<Layout>(n)
            .width(Length::points(300.0))
            .height(Length::points(200.0));
    });
    assert!(!both.contains("height:auto;"), "explicit height must stay intact: {both}");
    assert!(!both.contains("width:auto;"), "explicit width must stay intact: {both}");

    // Unconstrained intrinsic image -> emit neither so HTML width/height size the box directly.
    let free = css_for_node(&|_tx, _n| {});
    assert!(!free.contains("height:auto;"), "unconstrained img must not emit height:auto: {free}");
    assert!(!free.contains("width:auto;"), "unconstrained img must not emit width:auto: {free}");
    assert!(free.contains("aspect-ratio:2560/1600;"), "must reserve aspect-ratio box: {free}");
}
